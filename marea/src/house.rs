//! What outlives the window: the session, the settings and whoever listens to the player. With
//! the window closed the music goes on and nothing of what was drawn is left in memory.

use anyhow::Result;
use gpui::{
    App, AppContext, BorrowAppContext, Bounds, Context, Global, SharedString, Task,
    TitlebarOptions, Window, WindowBounds, WindowDecorations, WindowHandle, WindowOptions, px,
    size,
};
use gtk::{gio, prelude::*};
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::{
    api::{self, Api},
    app::{Marea, Start},
    config, glue,
    i18n::tr,
    launch, lists, mem,
    player::{News, Swell},
    runtime, search_data, session, settings,
    tidal::pages::Target,
    update,
    updates::Updates,
};

const DRIVERS: &str = "It is drawn by the graphics card: on Linux it needs a Vulkan or OpenGL ES \
driver (Mesa's, or that of the card's maker).";

/// Whether there is a session.
#[derive(Clone)]
pub enum Stay {
    Opening,
    In(Rc<Swell>),
    /// Nobody is signed in, and why if something went wrong.
    Out(Option<SharedString>),
}

pub struct House {
    app: gio::Application,
    pub settings: Rc<settings::Store>,
    pub http: reqwest::Client,
    news: UnboundedSender<News>,
    stay: Stay,
    pub start: Start,
    /// The size asked for from outside, instead of the last one.
    across: Option<(f32, f32)>,
    window: Option<WindowHandle<Marea>>,
    opening: bool,
    /// Links that came before there was where to open them.
    links: Vec<Target>,
    pub updates: Updates,
}

impl Global for House {}

/// Whether Swell opens again once it has quit.
static AGAIN: AtomicBool = AtomicBool::new(false);

/// The links to TIDAL among what Swell was asked to open.
pub fn links(files: &[gio::File]) -> Vec<Target> {
    let uris = files.iter().map(|file| file.uri().into());
    targets(uris)
}

fn targets(uris: impl Iterator<Item = String>) -> Vec<Target> {
    uris.filter_map(|uri| {
        let target = Target::from_url(&uri);
        if target.is_none() {
            log::warn!("not a TIDAL link: {uri}");
        }
        target
    })
    .collect()
}

/// The last thing Swell does, with everything saved: puts in place the version that was
/// downloaded, and opens again if that was asked for.
pub fn depart() {
    let again = AGAIN.load(Ordering::SeqCst);
    if !update::install::install_staged(again) && again {
        give_name_back();
        launch::relaunch();
    }
}

/// The next Swell must not find this one on the bus and hand over to it.
fn give_name_back() {
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return;
    };
    let released = bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ReleaseName",
        Some(&(config::APP_ID,).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        1000,
        gio::Cancellable::NONE,
    );
    if let Err(err) = released {
        log::debug!("could not give the name back: {err}");
    }
}

impl House {
    /// Opens the window at once, and the session that Swell saved as soon as it is read.
    pub fn open(
        app: gio::Application,
        start: Start,
        across: Option<(f32, f32)>,
        mut handed: UnboundedReceiver<Vec<String>>,
        cx: &mut App,
    ) {
        let settings = settings::Store::load();
        let http = api::http_client();
        api::preconnect(&http);
        let (news, heard) = unbounded_channel();
        let raise = news.clone();
        gtk::on_present(move || drop(raise.send(News::Raise)));
        app.connect_activate(|_| gtk::Window.present());
        let to = news.clone();
        app.connect_open(move |_, files, _| {
            let _ = to.send(News::Raise);
            let _ = to.send(News::Links(links(files)));
        });
        #[cfg(unix)]
        for signal in launch::QUIT_SIGNALS {
            let to = news.clone();
            glib_unix::unix_signal_add_local(signal, move || {
                let _ = to.send(News::Quit);
                gtk::glib::ControlFlow::Break
            });
        }
        cx.set_global(Self {
            app,
            settings,
            http: http.clone(),
            news,
            stay: Stay::Opening,
            start,
            across,
            window: None,
            opening: false,
            links: Vec::new(),
            updates: Updates::default(),
        });
        cx.on_window_closed(|cx, _| {
            if !cx.windows().is_empty() {
                return;
            }
            gtk::set_focused(false);
            let stays = cx.update_global(|house: &mut Self, _| {
                house.window = None;
                matches!(house.stay, Stay::In(_)) && house.settings.get().background
            });
            if stays {
                mem::trim_soon();
                glue::poke();
            } else {
                cx.quit();
            }
        })
        .detach();
        cx.on_app_quit(|cx| {
            let house = cx.global::<Self>();
            if let Stay::In(swell) = &house.stay {
                swell.close();
            }
            house.settings.save_now();
            #[cfg(target_os = "macos")]
            depart();
            async {}
        })
        .detach();
        Self::raise(cx);
        cx.spawn(async move |cx| Self::listen(heard, cx).await)
            .detach();
        cx.spawn(async move |cx| {
            while let Some(urls) = handed.recv().await {
                log::info!("the system handed over {} link(s)", urls.len());
                cx.update(|cx| {
                    Self::raise(cx);
                    Self::follow(targets(urls.into_iter()), cx);
                });
            }
        })
        .detach();
        Updates::start(cx);
        cx.spawn(async move |cx| {
            let stay = match runtime::spawn(session::load()).await {
                Ok(Some(stored)) => Ok(Api::restore(stored, http)),
                Ok(None) => Err(None),
                Err(err) => {
                    log::warn!("could not open the session: {err:#}");
                    Err(Some(session::open_error().into()))
                }
            };
            cx.update(|cx| match stay {
                Ok(api) => Self::enter(api, cx),
                Err(why) => Self::settle(Stay::Out(why), cx),
            });
        })
        .detach();
    }

    pub fn stay(cx: &App) -> Stay {
        cx.global::<Self>().stay.clone()
    }

    async fn listen(mut heard: UnboundedReceiver<News>, cx: &mut gpui::AsyncApp) {
        while let Some(news) = heard.recv().await {
            cx.update(|cx| match news {
                News::Quit => Self::quit(cx),
                News::Raise => Self::raise(cx),
                News::Links(links) => Self::follow(links, cx),
                News::Expired => Self::leave(
                    Some(tr("Your TIDAL session has expired. Please sign in again.").into()),
                    cx,
                ),
                news => {
                    let window = cx.global::<Self>().window;
                    if let Some(window) = window {
                        let _ = window.update(cx, |marea, window, cx| marea.hear(news, window, cx));
                    }
                }
            });
        }
    }

    /// Someone has signed in.
    pub fn enter(api: Arc<Api>, cx: &mut App) {
        let house = cx.global::<Self>();
        let swell = Swell::new(
            api,
            house.settings.clone(),
            house.app.clone(),
            house.news.clone(),
        );
        Self::settle(Stay::In(swell.clone()), cx);
        Updates::announce(cx);
        if let Some(missing) = crate::playback::plugins::missing_message() {
            swell.say(&missing);
        }
        cx.spawn(async move |_| swell.load_library().await).detach();
    }

    /// Signs out: nothing of this account stays, neither here nor on the disk.
    pub fn leave(why: Option<SharedString>, cx: &mut App) {
        let Stay::In(swell) = Self::stay(cx) else {
            return;
        };
        swell.ask(|p| {
            p.forget_session();
            p.stop();
        });
        search_data::forget_all();
        Self::settle(Stay::Opening, cx);
        let api = swell.api.clone();
        cx.spawn(async move |cx| {
            let why = match runtime::spawn(async move { api.sign_out().await }).await {
                Ok(()) => why,
                Err(err) => {
                    log::warn!("could not remove the session from the keyring: {err:#}");
                    Some(tr("Couldn't remove your session from the keyring.").into())
                }
            };
            cx.update(|cx| {
                Self::settle(Stay::Out(why), cx);
                // It may have ended with the window closed.
                Self::raise(cx);
            });
        })
        .detach();
    }

    /// Opens links to TIDAL, once there is a session and a window for them.
    pub fn follow(links: Vec<Target>, cx: &mut App) {
        let (stay, window, links) = cx.update_global(|house: &mut Self, _| {
            house.links.extend(links);
            let ready = matches!(house.stay, Stay::In(_)) && house.window.is_some();
            let links = ready.then(|| std::mem::take(&mut house.links));
            (house.stay.clone(), house.window, links)
        });
        let (Stay::In(swell), Some(window), Some(links)) = (stay, window, links) else {
            return;
        };
        for target in links {
            if let Target::Track(id) = target {
                let swell = swell.clone();
                cx.spawn(async move |_| swell.play_link(id).await).detach();
            } else if let Some(door) = lists::door(target) {
                let _ = window.update(cx, |marea, window, cx| marea.open(door, window, cx));
            }
        }
    }

    /// Tells the window, or whoever looks at it later.
    pub fn tell(news: News, cx: &App) {
        let _ = cx.global::<Self>().news.send(news);
    }

    /// Whether there is a window, with someone signed in, to say things in.
    pub fn listens(cx: &App) -> bool {
        let house = cx.global::<Self>();
        house.window.is_some() && matches!(house.stay, Stay::In(_))
    }

    /// Quits, and opens Swell again.
    pub fn restart(cx: &mut App) {
        AGAIN.store(true, Ordering::SeqCst);
        Self::quit_soon(cx);
    }

    fn settle(stay: Stay, cx: &mut App) {
        let window = cx.update_global(|house: &mut Self, _| {
            house.stay = stay;
            house.window
        });
        if let Some(window) = window {
            let _ = window.update(cx, |marea, window, cx| marea.settle(window, cx));
        }
        Self::follow(Vec::new(), cx);
    }

    pub fn quit(cx: &mut App) {
        let window = cx.global::<Self>().window;
        if let Some(window) = window {
            let _ = window.update(cx, |_, window, cx| Self::measure(window, cx));
        }
        cx.quit();
    }

    /// The same, from inside the window.
    pub fn quit_soon(cx: &mut App) {
        cx.defer(Self::quit);
    }

    /// Closes the window, as its own button would.
    pub fn close(window: &mut Window, cx: &App) {
        Self::measure(window, cx);
        window.remove_window();
    }

    /// Remembers how large the window was left.
    fn measure(window: &Window, cx: &App) {
        let bounds = window.window_bounds();
        let size = bounds.get_bounds().size;
        cx.global::<Self>().settings.update(|s| {
            s.window_maximized = !matches!(bounds, WindowBounds::Windowed(_));
            s.window_width = size.width.as_f32().round() as i32;
            s.window_height = size.height.as_f32().round() as i32;
        });
        glue::poke();
    }

    /// Brings the window to the front, or opens one.
    pub fn raise(cx: &mut App) {
        let window = cx.global::<Self>().window;
        if let Some(window) = window
            && window
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return;
        }
        if cx.update_global(|house: &mut Self, _| std::mem::replace(&mut house.opening, true)) {
            return;
        }
        let window = Self::open_window(cx);
        cx.spawn(async move |cx| {
            let opened = window.await;
            cx.update(|cx| {
                cx.update_global(|house: &mut Self, _| house.opening = false);
                match opened {
                    Ok(_) => {
                        cx.activate(true);
                        Self::follow(Vec::new(), cx);
                        Updates::announce(cx);
                    }
                    Err(err) => {
                        eprintln!("Swell could not open its window: {err:#}");
                        eprintln!("{DRIVERS}");
                        cx.quit();
                    }
                }
            });
        })
        .detach();
    }

    fn open_window(cx: &mut App) -> Task<Result<WindowHandle<Marea>>> {
        let house = cx.global::<Self>();
        let last = house.settings.get();
        let across = house
            .across
            .unwrap_or((last.window_width as f32, last.window_height as f32));
        let across = size(px(across.0.max(560.0)), px(across.1.max(560.0)));
        let bounds = Bounds::centered(None, across, cx);
        let icon = image::load_from_memory(include_bytes!("../data/swell.png"));
        cx.open_window(
            WindowOptions {
                window_bounds: Some(if last.window_maximized {
                    WindowBounds::Maximized(bounds)
                } else {
                    WindowBounds::Windowed(bounds)
                }),
                window_min_size: Some(size(px(560.0), px(560.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some(config::APP_NAME.into()),
                    // Swell draws its own bar: see `frame`.
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_decorations: Some(WindowDecorations::Client),
                // On Wayland the icon is that of the desktop entry with this name.
                app_id: Some(config::APP_ID.into()),
                icon: icon.ok().map(|icon| Arc::new(icon.into_rgba8())),
                ..Default::default()
            },
            |window, cx| {
                window.on_window_should_close(cx, |window, cx| {
                    Self::measure(window, cx);
                    true
                });
                let handle = window.window_handle().downcast();
                cx.update_global(|house: &mut Self, _| house.window = handle);
                cx.new(|cx: &mut Context<Marea>| Marea::new(window, cx))
            },
        )
    }
}
