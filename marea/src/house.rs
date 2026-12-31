//! The window's side of Swell: what the window needs whoever is signed in, and what the player,
//! which lives in a process of its own (see `service`), has to say to it.

use anyhow::Result;
use gpui::{
    App, AppContext, BorrowAppContext, Bounds, Context, Global, SharedString, Task,
    TitlebarOptions, Window, WindowBounds, WindowDecorations, WindowHandle, WindowOptions, px,
    size,
};
use std::{rc::Rc, sync::Arc, time::Duration};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::{
    api::{self, Api},
    app::{Marea, Start},
    config, covers, glue,
    i18n::tr,
    link::{Ask, Link, Seat, Told},
    lists, mem,
    player::{News, Swell},
    remote::{Desk, Remote, Voice},
    runtime,
    scene::Scene,
    search_data,
    service::{self, Service},
    settings,
    song::Song,
    tidal::pages::Target,
    update::channel,
    updates::Status,
};

const DRIVERS: &str = "It is drawn by the graphics card: on Linux it needs a Vulkan or OpenGL ES \
driver (Mesa's, or that of the card's maker).";

/// How long the window waits for the cover of the song that plays. It is nearly always on the disk.
const COVER_WAIT: Duration = Duration::from_millis(800);

/// Whether there is a session.
#[derive(Clone)]
pub enum Stay {
    Opening,
    In(Rc<Swell>),
    /// Nobody is signed in, and why if something went wrong.
    Out(Option<SharedString>),
}

pub struct House {
    voice: Voice,
    pub desk: Arc<Desk>,
    remote: Rc<Remote>,
    /// The player's side, if it is in this process.
    service: Option<Rc<Service>>,
    pub settings: Rc<settings::Store>,
    pub http: reqwest::Client,
    news: UnboundedSender<News>,
    stay: Stay,
    pub start: Start,
    /// The size asked for from outside, instead of the last one.
    across: Option<(f32, f32)>,
    window: Option<WindowHandle<Marea>>,
    opening: bool,
    /// The cover of the song that plays, for a window about to open.
    dressed: Option<(SharedString, Scene)>,
    /// Links that came before there was where to open them.
    links: Vec<Target>,
    /// Where the checks for newer versions stand.
    pub updates: Status,
}

impl Global for House {}

impl House {
    /// Opens the window at once, and the session as soon as the player tells of it.
    pub fn open(
        link: Link,
        service: Option<Rc<Service>>,
        start: Start,
        across: Option<(f32, f32)>,
        mut handed: UnboundedReceiver<Vec<String>>,
        cx: &mut App,
    ) {
        let Link { asks, told } = link;
        let settings = settings::Store::load_only();
        let http = api::http_client();
        api::preconnect(&http);
        let (news, heard) = unbounded_channel();
        let voice = Voice::new(asks);
        let together = service.is_some();
        cx.set_global(Self {
            desk: Desk::new(voice.clone()),
            remote: Remote::new(voice.clone(), settings.clone()),
            voice,
            service,
            settings,
            http,
            news,
            stay: Stay::Opening,
            start,
            across,
            window: None,
            opening: false,
            dressed: None,
            links: Vec::new(),
            updates: Status::default(),
        });
        cx.on_window_closed(move |cx, _| {
            if !cx.windows().is_empty() {
                return;
            }
            cx.update_global(|house: &mut Self, _| house.window = None);
            Self::ask(Ask::Closed, cx);
            // The player decides whether anything goes on; there is nothing left to do here.
            if together {
                mem::trim_soon();
                glue::poke();
            } else {
                cx.quit();
            }
        })
        .detach();
        cx.on_app_quit(|cx| {
            if let Some(service) = &cx.global::<Self>().service {
                // It hears what was last said to it, the size of the window among it.
                glue::settle();
                service.finish();
                #[cfg(target_os = "macos")]
                service::depart();
            }
            async {}
        })
        .detach();
        cx.spawn(async move |cx| Self::hear(told, cx).await)
            .detach();
        cx.spawn(async move |cx| Self::listen(heard, cx).await)
            .detach();
        cx.spawn(async move |cx| {
            while let Some(urls) = handed.recv().await {
                log::info!("the system handed over {} link(s)", urls.len());
                cx.update(|cx| {
                    Self::raise(cx);
                    Self::follow(service::targets(urls.into_iter()), cx);
                });
            }
        })
        .detach();
        // It looks at files, and the preferences tell what it finds.
        runtime::runtime().spawn_blocking(|| {
            channel::current();
        });
    }

    /// Says something to the player.
    pub fn ask(ask: Ask, cx: &App) {
        cx.global::<Self>().voice.say(ask);
    }

    /// Hears the player for as long as it is there. The first thing it tells is what plays and
    /// who is signed in, and the window waits for that: it opens as it was left.
    async fn hear(mut told: UnboundedReceiver<Told>, cx: &mut gpui::AsyncApp) {
        let mut opened = false;
        while let Some(told) = told.recv().await {
            let seated = matches!(told, Told::Seat(_));
            cx.update(|cx| match told {
                Told::Mirror(mirror) => {
                    let events = cx.global::<Self>().remote.clone().hear(*mirror);
                    for event in events {
                        Self::tell(News::Player(event), cx);
                    }
                }
                Told::Seat(Seat::Opening) => Self::settle(Stay::Opening, cx),
                Told::Seat(Seat::Out(why)) => Self::settle(Stay::Out(why.map(Into::into)), cx),
                Told::Seat(Seat::In(stored)) => {
                    let house = cx.global::<Self>();
                    let desk = house.desk.clone();
                    let renew = move |stale| {
                        let desk = desk.clone();
                        async move { desk.renew(stale).await }
                    };
                    let api = Api::borrow(stored, house.http.clone(), renew);
                    let swell = Swell::new(api, house.remote.clone(), house.news.clone());
                    Self::settle(Stay::In(swell.clone()), cx);
                    cx.spawn(async move |_| swell.load_library().await).detach();
                }
                Told::Say(words) => Self::tell(News::Problem(words), cx),
                Told::Raise => Self::raise(cx),
                Told::Links(links) => Self::follow(links, cx),
                Told::Quit => Self::quit(cx),
                Told::Renewed(id, tokens) => cx.global::<Self>().desk.renewed(id, tokens),
                Told::Cleared(id, wrong) => cx.global::<Self>().desk.cleared(id, wrong),
                Told::Updates(status) => {
                    cx.update_global(|house: &mut Self, _| house.updates = status);
                    Self::tell(News::Updates, cx);
                }
                Told::Announce => {
                    let news = cx.global::<Self>().updates.news();
                    if let Some((words, offer, _)) = news {
                        Self::tell(News::Done(words, offer), cx);
                    }
                }
            });
            if seated && !std::mem::replace(&mut opened, true) {
                cx.update(Self::raise);
            }
        }
        cx.update(|cx| cx.quit());
    }

    pub fn stay(cx: &App) -> Stay {
        cx.global::<Self>().stay.clone()
    }

    async fn listen(mut heard: UnboundedReceiver<News>, cx: &mut gpui::AsyncApp) {
        while let Some(news) = heard.recv().await {
            cx.update(|cx| match news {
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

    /// Someone has signed in: the player takes the session, and then tells of it.
    pub fn enter(api: &Api, cx: &App) {
        Self::ask(Ask::Enter(api.stored()), cx);
    }

    /// Signs out: nothing of this account stays, neither here nor on the disk.
    pub fn leave(why: Option<SharedString>, cx: &mut App) {
        let Stay::In(swell) = Self::stay(cx) else {
            return;
        };
        search_data::forget_all();
        Self::settle(Stay::Opening, cx);
        cx.spawn(async move |cx| {
            let api = swell.api.clone();
            let _ = runtime::spawn(async move {
                api.let_go().await;
                Ok(())
            })
            .await;
            cx.update(|cx| Self::ask(Ask::Leave(why.map(Into::into)), cx));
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

    /// Quits, and opens Swell again.
    pub fn restart(cx: &mut App) {
        Self::ask(Ask::Quit { again: true }, cx);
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
        Self::ask(Ask::Quit { again: false }, cx);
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
        let cover = Self::cover(cx);
        cx.spawn(async move |cx| {
            let cover = cover.await;
            let window = cx.update(|cx| {
                cx.update_global(|house: &mut Self, _| house.dressed = cover);
                Self::open_window(cx)
            });
            let opened = window.await;
            cx.update(|cx| {
                cx.update_global(|house: &mut Self, _| house.opening = false);
                match opened {
                    Ok(_) => {
                        cx.activate(true);
                        Self::ask(Ask::Open, cx);
                        Self::follow(Vec::new(), cx);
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

    /// The cover of the song that plays, unless it takes too long.
    fn cover(cx: &App) -> Task<Option<(SharedString, Scene)>> {
        let house = cx.global::<Self>();
        let song = match &house.stay {
            Stay::In(swell) => swell.playback.current().map(Song::new),
            _ => None,
        };
        let Some((song, picture)) = song.and_then(|song| Some((song.clone(), song.picture()?)))
        else {
            return Task::ready(None);
        };
        let size = covers::sun(house.settings.get().window_height as f32);
        let bytes = runtime::spawn(async move {
            tokio::time::timeout(COVER_WAIT, covers::picture(&picture, size)).await?
        });
        cx.background_spawn(async move {
            let scene = Scene::of(&bytes.await.ok()?)?;
            Some((song.cover.clone(), scene))
        })
    }

    /// What the window that is opening will wear.
    pub fn to_wear(cx: &App) -> Option<Scene> {
        (cx.global::<Self>().dressed.as_ref()).map(|(_, scene)| scene.clone())
    }

    /// The cover got ready for the window that is opening.
    pub fn dressed(cx: &mut App) -> Option<(SharedString, Scene)> {
        cx.update_global(|house: &mut Self, _| house.dressed.take())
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
