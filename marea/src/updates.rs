//! Looks for newer versions of Swell: shortly after it starts, once a day, and when asked to in
//! the preferences.
//!
//! Where Swell replaces itself, the newer version is downloaded and put in place as it quits;
//! elsewhere it is only said that it is out. Each version is told once. Failures only show if the
//! check was asked for.

use anyhow::Result;
use gpui::{App, BorrowAppContext, Task};
use std::{fmt::Display, path::PathBuf, time::Duration};

use crate::{
    glue,
    house::House,
    i18n::tr,
    player::{News, Offer},
    runtime,
    update::{
        self, Release, Version, channel,
        install::{self, Prepared},
    },
};

/// The first check leaves the start alone.
const FIRST: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// Where the checks stand.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    /// Nothing checked yet.
    #[default]
    Idle,
    Checking,
    Downloading(Version),
    UpToDate,
    /// It is out, and this Swell does not install it by itself.
    Available(Release),
    /// It is put in place when Swell quits.
    Ready(Version),
    /// Downloaded, for whoever uses this computer to open.
    DiskImage(Version, PathBuf),
    Failed,
    DownloadFailed(Release),
}

impl Status {
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Downloading(_))
    }

    pub fn describe(&self) -> String {
        let with =
            |text: &str, version: &dyn Display| text.replace("{version}", &version.to_string());
        match self {
            Self::Idle => with(tr("Version {version}"), &update::CURRENT),
            Self::Checking => tr("Checking…").to_owned(),
            Self::Downloading(version) => with(tr("Downloading Swell {version}…"), version),
            Self::UpToDate => with(tr("Swell {version} is up to date"), &update::CURRENT),
            Self::Available(Release { version, .. }) | Self::DiskImage(version, _) => {
                with(tr("Swell {version} is available"), version)
            }
            Self::Ready(version) => with(tr("Swell {version} is ready to install"), version),
            Self::Failed => tr("Couldn’t check for updates").to_owned(),
            Self::DownloadFailed(release) => {
                with(tr("Couldn’t download Swell {version}"), &release.version)
            }
        }
    }

    /// What is told about it, what can be done, and which version it is (and whether it only
    /// needs a restart).
    fn news(&self) -> Option<(String, Offer, (Version, bool))> {
        let (offer, version) = match self {
            Self::Ready(version) => (Offer::Restart, (*version, true)),
            Self::Available(release) | Self::DownloadFailed(release) => {
                (Offer::Page(release.page.clone()), (release.version, false))
            }
            Self::DiskImage(version, path) => (Offer::File(path.clone()), (*version, false)),
            _ => return None,
        };
        // One that could not be downloaded is still at its page.
        let words = match self {
            Self::DownloadFailed(release) => Self::Available(release.clone()).describe(),
            _ => self.describe(),
        };
        Some((words, offer, version))
    }
}

/// What happens here when there is a newer version.
pub fn policy() -> &'static str {
    if channel::current().installs_updates() {
        tr("Downloads new versions and installs them when you quit Swell")
    } else {
        tr("Tells you when a new version is available")
    }
}

#[derive(Default)]
pub struct Updates {
    pub status: Status,
    /// What there was before the check under way.
    before: Status,
    task: Option<Task<()>>,
    /// Someone asked for it, and waits.
    asked: bool,
    told: Option<(Version, bool)>,
}

impl Updates {
    fn of(cx: &App) -> &Self {
        &cx.global::<House>().updates
    }

    fn change<T>(cx: &mut App, change: impl FnOnce(&mut Self) -> T) -> T {
        cx.update_global(|house: &mut House, _| change(&mut house.updates))
    }

    pub fn start(cx: &mut App) {
        if !update::enabled() {
            return;
        }
        // It looks at files, so not here.
        runtime::runtime().spawn_blocking(|| {
            channel::current();
        });
        cx.spawn(async move |cx| {
            cx.background_executor().timer(FIRST).await;
            loop {
                cx.update(|cx| {
                    if cx.global::<House>().settings.get().check_updates {
                        Self::check(false, cx);
                    }
                });
                cx.background_executor().timer(EVERY).await;
            }
        })
        .detach();
    }

    /// The preference was changed.
    pub fn allow(allowed: bool, cx: &mut App) {
        cx.global::<House>()
            .settings
            .update(|s| s.check_updates = allowed);
        glue::poke();
        if allowed {
            if Self::of(cx).status == Status::Idle {
                Self::check(false, cx);
            }
            return;
        }
        // Nothing more is downloaded, told or installed.
        install::unstage();
        Self::change(cx, |updates| {
            updates.task = None;
            updates.asked = false;
        });
        Self::set(Status::Idle, cx);
    }

    /// Checks now, unless it is being done already.
    pub fn check(asked: bool, cx: &mut App) {
        let busy = Self::change(cx, |updates| {
            updates.asked |= asked;
            if updates.task.is_none() {
                updates.before = updates.status.clone();
            }
            updates.task.is_some()
        });
        if busy {
            return;
        }
        Self::set(Status::Checking, cx);
        let task = cx.spawn(async move |cx| {
            let outcome = look(cx).await;
            cx.update(|cx| {
                let (asked, before) = Self::change(cx, |updates| {
                    // This very task, which has nothing left to wait for.
                    if let Some(task) = updates.task.take() {
                        task.detach();
                    }
                    let asked = std::mem::take(&mut updates.asked);
                    (asked, updates.before.clone())
                });
                let status = match outcome {
                    Ok(status) => status,
                    Err(err) => {
                        log::info!("could not check for updates: {err:#}");
                        if asked { Status::Failed } else { before }
                    }
                };
                Self::set(status, cx);
                Self::announce(cx);
            });
        });
        Self::change(cx, |updates| updates.task = Some(task));
    }

    fn set(status: Status, cx: &mut App) {
        Self::change(cx, |updates| updates.status = status);
        House::tell(News::Updates, cx);
    }

    /// Tells of a newer version, once, and only when there is a window to read it in.
    pub fn announce(cx: &mut App) {
        if !House::listens(cx) {
            return;
        }
        let Some((words, offer, version)) = Self::of(cx).status.news() else {
            return;
        };
        // Told already, unless it has become ready since.
        let old = |(last, ready): (Version, bool)| last == version.0 && (ready || !version.1);
        if Self::of(cx).told.is_some_and(old) {
            return;
        }
        Self::change(cx, |updates| updates.told = Some(version));
        House::tell(News::Done(words, offer), cx);
    }

    /// What can be done about the newer version, if there is one.
    pub fn offer(cx: &App) -> Option<Offer> {
        Self::of(cx).status.news().map(|(_, offer, _)| offer)
    }
}

/// Asks for the last version, and downloads it if it is newer and this Swell can use it.
async fn look(cx: &mut gpui::AsyncApp) -> Result<Status> {
    let release = runtime::spawn(update::latest()).await?;
    if !release.is_newer() {
        // One that was downloaded and later withdrawn stays out too.
        install::unstage();
        runtime::runtime().spawn(install::clean(None));
        return Ok(Status::UpToDate);
    }
    let channel = channel::current().clone();
    let version = release.version;
    log::info!("Swell {version} is out ({} install)", channel.name());
    if !channel.downloads_updates() {
        return Ok(Status::Available(release));
    }
    if install::staged_version() == Some(version) {
        return Ok(Status::Ready(version));
    }
    cx.update(|cx| Updates::set(Status::Downloading(version), cx));
    let prepared = runtime::spawn(install::prepare(release.clone(), channel)).await;
    Ok(match prepared {
        Ok(Prepared::Staged(staged)) => {
            install::stage(staged);
            Status::Ready(version)
        }
        Ok(Prepared::DiskImage(path)) => Status::DiskImage(version, path),
        Ok(Prepared::Announce) => Status::Available(release),
        Err(err) => {
            log::info!("could not download Swell {version}: {err:#}");
            Status::DownloadFailed(release)
        }
    })
}
