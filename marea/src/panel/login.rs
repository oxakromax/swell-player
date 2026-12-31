//! Signing in: with a browser, which allows Hi-Res, or with a code typed on any other device.

use gpui::{Context, SharedString, Window};
use std::sync::Arc;

use super::{Known, Line, Panel, Topic, act, button};
use crate::{api::Api, house::House, i18n::tr, runtime, session, tidal};

impl Panel {
    pub(super) fn sign_in(&self, why: Option<SharedString>) -> Vec<Line> {
        let mut lines = vec![Line::Words(tr("Sign in with your TIDAL account.").into())];
        lines.extend(why.map(Line::Bad));
        lines.extend([
            button(tr("Sign In with Browser"), true, Self::go(Topic::Browser)),
            Line::Words(tr("Hi-Res Lossless, up to 24-bit/192 kHz").into()),
            button(tr("Use a Device Code"), false, Self::go(Topic::Device)),
            Line::Words(tr("Lossless, up to 16-bit/44.1 kHz").into()),
        ]);
        lines
    }

    // ---- With the browser -------------------------------------------------------------

    pub(super) fn browser(&self, cx: &gpui::App) -> Vec<Line> {
        let steps = tr(
            "1. Sign in on the TIDAL page that opened in your browser.\n2. TIDAL then shows a page that says “Oops”.\n3. Copy that page’s address and paste it here.",
        );
        let mut lines = vec![Line::Words(
            tr("Your browser opens TIDAL’s sign-in page.").into(),
        )];
        lines.extend(
            steps
                .split('\n')
                .map(|step| Line::Words(step.to_owned().into())),
        );
        lines.push(Line::Field(self.redirect.clone()));
        lines.extend(self.wrong.clone().map(Line::Bad));
        let ready = self.redirect.read(cx).text().contains("code=");
        if ready {
            let go = act(|this, _, cx| this.finish_browser(cx));
            lines.push(button(tr("Continue"), true, go));
        }
        let again = act(|this, window, cx| this.open_browser(window, cx));
        lines.push(button(tr("Open Browser Again"), false, again));
        lines
    }

    /// What proves that the answer is ours belongs to the address it was made with, so opening
    /// the browser again opens the same one.
    pub(super) fn open_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pkce.is_none() {
            match Api::start_pkce() {
                Ok(pkce) => self.pkce = Some(Arc::new(pkce)),
                Err(err) => {
                    log::warn!("could not start the browser sign-in: {err:#}");
                    self.wrong = Some(tr("Couldn't start the sign-in. Please try again.").into());
                }
            }
        }
        if let Some(pkce) = &self.pkce {
            cx.open_url(&pkce.url);
        }
        window.focus(&self.redirect.read(cx).focus.clone(), cx);
        cx.notify();
    }

    pub(super) fn finish_browser(&mut self, cx: &mut Context<Self>) {
        let redirect = self.redirect.read(cx).text().trim().to_owned();
        let Some(pkce) = self.pkce.clone().filter(|_| !self.busy) else {
            return;
        };
        if !redirect.contains("code=") {
            return;
        }
        self.busy = true;
        self.wrong = None;
        cx.notify();
        let http = cx.global::<House>().http.clone();
        cx.spawn(async move |this, cx| {
            let entered =
                runtime::spawn(async move { Api::finish_pkce(http, &pkce, &redirect).await });
            let entered = entered.await.map_err(|err| {
                log::warn!("browser sign-in failed: {err:#}");
                tr("Sign-in failed. {error}").replace("{error}", describe(&err))
            });
            Self::enter_with(this, entered, cx).await;
        })
        .detach();
    }

    // ---- With a code ------------------------------------------------------------------

    pub(super) fn device(&self) -> Vec<Line> {
        let mut lines = vec![Line::Words(
            tr("Open link.tidal.com on any device and enter this code.").into(),
        )];
        match &self.level().known {
            Known::Code(code, url) if self.wrong.is_none() => {
                let (copied, opened) = (code.to_string(), url.to_string());
                lines.extend([
                    Line::Big(code.clone()),
                    Line::Words(tr("Waiting for approval…").into()),
                    button(
                        "link.tidal.com",
                        true,
                        act(move |_, _, cx| cx.open_url(&opened)),
                    ),
                    button(
                        tr("Copy Code"),
                        false,
                        act(move |_, _, cx| {
                            let code = gpui::ClipboardItem::new_string(copied.clone());
                            cx.write_to_clipboard(code);
                        }),
                    ),
                ]);
            }
            _ if self.wrong.is_none() => lines.push(Line::Big("…".into())),
            _ => {
                lines.extend(self.wrong.clone().map(Line::Bad));
                let again = act(|this, _, cx| this.ask_for_code(cx));
                lines.push(button(tr("Get a New Code"), true, again));
            }
        }
        lines
    }

    /// Going back drops the level, and with it the wait for the approval.
    pub(super) fn ask_for_code(&mut self, cx: &mut Context<Self>) {
        self.wrong = None;
        let http = cx.global::<House>().http.clone();
        let task = cx.spawn(async move |this, cx| {
            let asking = http.clone();
            let device =
                runtime::spawn(async move { Api::start_device_login(&asking).await }).await;
            let device = match device {
                Ok(device) => device,
                Err(err) => {
                    log::warn!("could not get a device code: {err:#}");
                    let why = tr("Couldn't get a code. {error}").replace("{error}", describe(&err));
                    let _ = this.update(cx, |this, cx| this.fail(why, cx));
                    return;
                }
            };
            // TIDAL leaves out what kind of address it is.
            let url = match device.url.starts_with("http") {
                true => device.url.clone(),
                false => format!("https://{}", device.url),
            };
            let code = Known::Code(device.user_code.clone().into(), url.into());
            let _ = this.update(cx, |this, cx| {
                if let Some(level) = this.levels.last_mut() {
                    level.known = code;
                }
                cx.notify();
            });
            let entered =
                runtime::spawn(async move { Api::finish_device_login(http, &device).await });
            let entered = entered.await.map_err(|err| {
                log::warn!("device sign-in failed: {err:#}");
                tr("This code expired or was not approved.").to_owned()
            });
            Self::enter_with(this, entered, cx).await;
        });
        if let Some(level) = self.levels.last_mut() {
            level.known = Known::Not;
            level.asking = Some(task);
        }
        cx.notify();
    }

    // ---- In ---------------------------------------------------------------------------

    fn fail(&mut self, why: String, cx: &mut Context<Self>) {
        self.busy = false;
        self.wrong = Some(why.into());
        cx.notify();
    }

    /// Keeps the session in the system's keyring and opens the house with it.
    async fn enter_with(
        this: gpui::WeakEntity<Self>,
        entered: Result<Arc<Api>, String>,
        cx: &mut gpui::AsyncApp,
    ) {
        let kept = match entered {
            Ok(api) => {
                let keeping = api.clone();
                let kept = runtime::spawn(async move { keeping.store().await }).await;
                kept.map(|()| api).map_err(|err| {
                    log::warn!("could not save the session in the keyring: {err:#}");
                    session::save_error().to_owned()
                })
            }
            Err(why) => Err(why),
        };
        match kept {
            Ok(api) => cx.update(|cx| House::enter(&api, cx)),
            Err(why) => drop(this.update(cx, |this, cx| this.fail(why, cx))),
        }
    }
}

/// A plain sentence for what went wrong; the log has the rest.
fn describe(err: &anyhow::Error) -> &'static str {
    let offline = |cause: &(dyn std::error::Error + 'static)| {
        cause
            .downcast_ref::<reqwest::Error>()
            .is_some_and(|err| err.is_connect() || err.is_timeout())
    };
    if tidal::is_not_found(err) {
        tr("TIDAL doesn't have this, or it isn't available in your country.")
    } else if err.chain().any(offline) {
        tr("Check your internet connection and try again.")
    } else {
        tr("Something went wrong. Try again in a moment.")
    }
}
