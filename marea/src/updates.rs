//! Looks for newer versions of Swell: shortly after it starts, once a day, and when asked to in
//! the preferences.
//!
//! Where Swell replaces itself, the newer version is downloaded and put in place as it quits;
//! elsewhere it is only said that it is out. Each version is told once. Failures only show if the
//! check was asked for.

use anyhow::Result;
use gtk::glib;
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    fmt::Display,
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use crate::{
    i18n::tr,
    player::Offer,
    runtime,
    service::Service,
    update::{
        self, Release, Version, channel,
        install::{self, Prepared},
    },
};

/// The first check leaves the start alone.
const FIRST: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// Where the checks stand.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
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
    pub fn news(&self) -> Option<(String, Offer, (Version, bool))> {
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

impl Status {
    /// What can be done about the newer version, if there is one.
    pub fn offer(&self) -> Option<Offer> {
        self.news().map(|(_, offer, _)| offer)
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

/// The checks themselves, which the player's side makes.
#[derive(Default)]
pub struct Updates {
    status: RefCell<Status>,
    /// What there was before the check under way.
    before: RefCell<Status>,
    task: RefCell<Option<glib::JoinHandle<()>>>,
    /// Someone asked for it, and waits.
    asked: Cell<bool>,
    told: Cell<Option<(Version, bool)>>,
}

impl Updates {
    pub fn status(&self) -> Status {
        self.status.borrow().clone()
    }

    pub fn start(service: &Rc<Service>) {
        if !update::enabled() {
            return;
        }
        // It looks at files, so not here.
        runtime::runtime().spawn_blocking(|| {
            channel::current();
        });
        let weak = Rc::downgrade(service);
        glib::spawn_future_local(async move {
            glib::timeout_future(FIRST).await;
            while let Some(service) = weak.upgrade() {
                if service.settings.get().check_updates {
                    Self::check(&service, false);
                }
                drop(service);
                glib::timeout_future(EVERY).await;
            }
        });
    }

    /// The preference was changed.
    pub fn allow(service: &Rc<Service>, allowed: bool) {
        let this = &service.updates;
        if allowed {
            if this.status() == Status::Idle {
                Self::check(service, false);
            }
            return;
        }
        // Nothing more is downloaded, told or installed.
        install::unstage();
        if let Some(task) = this.task.take() {
            task.abort();
        }
        this.asked.set(false);
        Self::set(service, Status::Idle);
    }

    /// Checks now, unless it is being done already.
    pub fn check(service: &Rc<Service>, asked: bool) {
        let this = &service.updates;
        this.asked.set(this.asked.get() || asked);
        if this.task.borrow().is_some() {
            return;
        }
        this.before.replace(this.status());
        Self::set(service, Status::Checking);
        let weak = Rc::downgrade(service);
        let task = glib::spawn_future_local(async move {
            let downloading = {
                let weak = weak.clone();
                move |version| {
                    if let Some(service) = weak.upgrade() {
                        Self::set(&service, Status::Downloading(version));
                    }
                }
            };
            let outcome = look(downloading).await;
            let Some(service) = weak.upgrade() else {
                return;
            };
            let this = &service.updates;
            // This very task, which has nothing left to wait for.
            this.task.take();
            let asked = this.asked.take();
            let status = match outcome {
                Ok(status) => status,
                Err(err) => {
                    log::info!("could not check for updates: {err:#}");
                    if asked {
                        Status::Failed
                    } else {
                        this.before.borrow().clone()
                    }
                }
            };
            Self::set(&service, status);
            Self::announce(&service);
        });
        this.task.replace(Some(task));
    }

    fn set(service: &Service, status: Status) {
        service.updates.status.replace(status);
        service.tell_updates();
    }

    /// Tells of a newer version, once, and only when there is a window to read it in.
    pub fn announce(service: &Service) {
        if !service.listens() {
            return;
        }
        let this = &service.updates;
        let Some((_, _, version)) = this.status.borrow().news() else {
            return;
        };
        // Told already, unless it has become ready since.
        let old = |(last, ready): (Version, bool)| last == version.0 && (ready || !version.1);
        if this.told.get().is_some_and(old) {
            return;
        }
        this.told.set(Some(version));
        service.announce_update();
    }
}

/// Asks for the last version, and downloads it if it is newer and this Swell can use it.
async fn look(downloading: impl Fn(Version)) -> Result<Status> {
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
    downloading(version);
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
