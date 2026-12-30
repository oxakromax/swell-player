//! What outlives the window: the session, the settings and whoever listens to the player. With
//! the window closed the music goes on and nothing of what was drawn is left in memory.

use anyhow::Result;
use gpui::{
    App, AppContext, BorrowAppContext, Bounds, Context, Global, SharedString, Task,
    TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, px, size,
};
use gtk::{gio, prelude::*};
use std::{rc::Rc, sync::Arc};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::{
    api::{self, Api},
    app::{Marea, Start},
    glue,
    i18n::tr,
    mem,
    player::{News, Swell},
    runtime, search_data, session, settings,
};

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
}

impl Global for House {}

impl House {
    /// Opens the window at once, and the session that Swell saved as soon as it is read.
    pub fn open(app: gio::Application, start: Start, across: Option<(f32, f32)>, cx: &mut App) {
        let settings = settings::Store::load();
        let http = api::http_client();
        api::preconnect(&http);
        let (news, heard) = unbounded_channel();
        let raise = news.clone();
        gtk::on_present(move || drop(raise.send(News::Raise)));
        app.connect_activate(|_| gtk::Window.present());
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
            async {}
        })
        .detach();
        Self::raise(cx);
        cx.spawn(async move |cx| Self::listen(heard, cx).await)
            .detach();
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

    fn settle(stay: Stay, cx: &mut App) {
        let window = cx.update_global(|house: &mut Self, _| {
            house.stay = stay;
            house.window
        });
        if let Some(window) = window {
            let _ = window.update(cx, |marea, window, cx| marea.settle(window, cx));
        }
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
                    Ok(_) => cx.activate(true),
                    Err(err) => log::error!("no window: {err:#}"),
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
        let icon = image::load_from_memory(include_bytes!("../data/swell-marea.png"));
        cx.open_window(
            WindowOptions {
                window_bounds: Some(if last.window_maximized {
                    WindowBounds::Maximized(bounds)
                } else {
                    WindowBounds::Windowed(bounds)
                }),
                window_min_size: Some(size(px(560.0), px(560.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Swell: Marea".into()),
                    ..Default::default()
                }),
                // On Wayland the icon is that of the desktop entry with this name.
                app_id: Some("swell-marea".into()),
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
