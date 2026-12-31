//! The part of Swell that stays: the session, the settings, the player with its media keys and
//! its icon in the tray, and the checks for newer versions.
//!
//! It draws nothing. The window is a process of its own that is started when it is asked for and
//! ends when it is closed, so with only the music playing nothing of an interface is in memory.
//! See `link` for what they say to each other.

use anyhow::{Context, Result};
use gtk::{
    gio,
    glib::{self, MainContext},
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    process::{Child, Command, Stdio},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    api::{self, Api},
    config, i18n, launch,
    link::{self, Act, Ask, Line, Link, Mirror, Now, Post, Refusal, Seat, Told},
    mem,
    playback::{self, Event, PlayState, Playback},
    runtime, session, settings,
    tidal::{self, pages::Target},
    update,
    updates::Updates,
};

/// How often a window hears where the song is, which it reckons by itself in between.
const TICK: Duration = Duration::from_secs(5);
/// How long a window has to end.
const PATIENCE: Duration = Duration::from_secs(3);

/// Whether Swell opens again once it has quit.
static AGAIN: AtomicBool = AtomicBool::new(false);

/// Who is signed in, and what plays for them.
struct Player {
    api: Arc<Api>,
    playback: Rc<Playback>,
}

enum Stay {
    Opening,
    In(Rc<Player>),
    Out(Option<String>),
}

/// The window, wherever it is.
struct Window {
    number: u64,
    told: UnboundedSender<Told>,
    child: Option<Child>,
    /// Its settings and acts so far.
    heard: Cell<u64>,
    /// It is on the screen.
    open: Cell<bool>,
    /// The songs of the context it was last told.
    context: RefCell<Option<Vec<u64>>>,
}

/// What the window has not been told yet.
#[derive(Default)]
struct Untold {
    settings: bool,
    queue: bool,
    events: Vec<Event>,
    /// It is about to be told.
    soon: bool,
}

pub struct Service {
    app: gio::Application,
    pub settings: Rc<settings::Store>,
    pub updates: Updates,
    http: reqwest::Client,
    stay: RefCell<Stay>,
    window: RefCell<Option<Window>>,
    windows: Cell<u64>,
    /// Windows that were closed and have not ended yet.
    leaving: RefCell<Vec<Child>>,
    untold: RefCell<Untold>,
    /// The window is in this very process, and is the one that ends it.
    together: bool,
    quitting: Cell<bool>,
    done: Cell<bool>,
    failed: Cell<bool>,
}

/// Runs until Swell quits, with its windows in processes of their own. Answers whether all
/// went well.
pub fn run(app: gio::Application, links: Vec<Target>) -> Result<bool> {
    let context = MainContext::default();
    let _owned = context.acquire().context("nothing else runs GLib")?;
    let service = Service::new(app, false);
    // First of all, so that it is on its way while the rest gets ready.
    service.raise();
    service.follow(links);
    gst::init().context("could not start GStreamer")?;
    service.start();
    #[cfg(windows)]
    messages::watch(&context);
    while !service.done.get() {
        context.iteration(true);
        #[cfg(windows)]
        messages::dispatch();
    }
    service.end_windows();
    Ok(!service.failed.get())
}

/// Puts the service in this process, which gives GLib its turns: see `glue`.
pub fn join(app: gio::Application, links: Vec<Target>) -> Result<(Rc<Service>, Link)> {
    gst::init().context("could not start GStreamer")?;
    let service = Service::new(app, true);
    let (link, post) = link::pair();
    service.take_in(post, None);
    service.follow(links);
    service.start();
    Ok((service, link))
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

/// The links to TIDAL among what Swell was asked to open.
pub fn links(files: &[gio::File]) -> Vec<Target> {
    targets(files.iter().map(|file| file.uri().into()))
}

pub fn targets(uris: impl Iterator<Item = String>) -> Vec<Target> {
    uris.filter_map(|uri| {
        let target = Target::from_url(&uri);
        if target.is_none() {
            log::warn!("not a TIDAL link: {uri}");
        }
        target
    })
    .collect()
}

/// This program again, as a window.
fn window_command() -> Result<Command> {
    #[cfg(target_os = "linux")]
    let mut command = {
        use std::os::unix::process::CommandExt;
        // This very program, even if a package has put another one in its place since.
        let mut command = Command::new("/proc/self/exe");
        command.arg0("swell-player");
        command
    };
    #[cfg(not(target_os = "linux"))]
    let mut command = Command::new(std::env::current_exe()?);
    i18n::restore_environment(&mut command);
    command
        .arg(link::WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    Ok(command)
}

impl Service {
    fn new(app: gio::Application, together: bool) -> Rc<Self> {
        let this = Rc::new(Self {
            app,
            settings: settings::Store::load(),
            updates: Updates::default(),
            http: api::http_client(),
            stay: RefCell::new(Stay::Opening),
            window: RefCell::default(),
            windows: Cell::new(0),
            leaving: RefCell::default(),
            untold: RefCell::default(),
            together,
            quitting: Cell::new(false),
            done: Cell::new(false),
            failed: Cell::new(false),
        });
        let raise = this.later(|this| this.raise());
        gtk::on_present(raise);
        this.app.connect_activate(|_| gtk::Window.present());
        let weak = Rc::downgrade(&this);
        this.app.connect_open(move |_, files, _| {
            if let Some(this) = weak.upgrade() {
                this.raise();
                this.follow(links(files));
            }
        });
        #[cfg(unix)]
        for signal in launch::QUIT_SIGNALS {
            let quit = this.later(|this| this.quit());
            glib_unix::unix_signal_add_local(signal, move || {
                quit();
                glib::ControlFlow::Break
            });
        }
        let changed = Rc::downgrade(&this);
        this.settings.connect_changed(move |_| {
            if let Some(this) = changed.upgrade() {
                this.owe(|untold| untold.settings = true);
            }
        });
        this
    }

    /// Something to do once whoever asks for it is done: it may be the player, in the middle of
    /// its own work.
    fn later(self: &Rc<Self>, what: fn(&Rc<Self>)) -> impl Fn() + 'static {
        let weak = Rc::downgrade(self);
        move || {
            let weak = weak.clone();
            glib::idle_add_local_full(glib::Priority::DEFAULT, move || {
                if let Some(this) = weak.upgrade() {
                    what(&this);
                }
                glib::ControlFlow::Break
            });
        }
    }

    /// Opens the session that Swell saved.
    fn start(self: &Rc<Self>) {
        Updates::start(self);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let loaded = runtime::spawn(session::load()).await;
            let Some(this) = weak.upgrade() else { return };
            match loaded {
                Ok(Some(stored)) => this.enter(stored),
                Ok(None) => this.settle(Stay::Out(None)),
                Err(err) => {
                    log::warn!("could not open the session: {err:#}");
                    this.settle(Stay::Out(Some(session::open_error().into())));
                }
            }
        });
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(TICK, move || {
            let Some(this) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let playing = this
                .player()
                .is_some_and(|player| player.playback.state() == PlayState::Playing);
            if playing {
                this.owe(|_| {});
            }
            glib::ControlFlow::Continue
        });
    }

    fn player(&self) -> Option<Rc<Player>> {
        match &*self.stay.borrow() {
            Stay::In(player) => Some(player.clone()),
            _ => None,
        }
    }

    // ---- The session --------------------------------------------------------------

    fn enter(self: &Rc<Self>, stored: session::StoredSession) {
        let api = Api::restore(stored, self.http.clone());
        let playback = Playback::new(api.clone(), self.settings.clone());
        playback.attach(&self.app);
        playback.set_app_hooks(
            self.later(|this| this.raise()),
            self.later(|this| this.quit()),
        );
        let weak = Rc::downgrade(self);
        playback.subscribe(move |event| {
            if let Some(this) = weak.upgrade() {
                this.owe(|untold| {
                    untold.queue |= matches!(event, Event::Queue | Event::Track(_));
                    untold.events.push(event.clone());
                });
            }
        });
        playback.restore_session();
        self.settle(Stay::In(Rc::new(Player { api, playback })));
        if let Some(missing) = playback::plugins::missing_message() {
            self.tell(Told::Say(missing));
        }
        Updates::announce(self);
    }

    /// Signs out: nothing of this account stays, neither here nor on the disk.
    fn leave(self: &Rc<Self>, why: Option<String>) {
        let Some(player) = self.player() else { return };
        player.playback.forget_session();
        player.playback.stop();
        self.settle(Stay::Opening);
        let api = player.api.clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let why = match runtime::spawn(async move { api.sign_out().await }).await {
                Ok(()) => why,
                Err(err) => {
                    log::warn!("could not remove the session from the keyring: {err:#}");
                    Some(i18n::tr("Couldn't remove your session from the keyring.").into())
                }
            };
            let Some(this) = weak.upgrade() else { return };
            this.settle(Stay::Out(why));
            // The window may have been closed meanwhile.
            this.raise();
        });
    }

    fn settle(&self, stay: Stay) {
        self.stay.replace(stay);
        if self.window.borrow().is_some() {
            self.tell_seat();
        }
    }

    // ---- The window ----------------------------------------------------------------

    /// Brings the window to the front, or opens one.
    fn raise(self: &Rc<Self>) {
        if self.quitting.get() || self.done.get() {
            return;
        }
        if let Some(window) = &*self.window.borrow() {
            #[cfg(windows)]
            if let Some(child) = &window.child {
                messages::let_forward(child.id());
            }
            let _ = window.told.send(Told::Raise);
            return;
        }
        // It reads them as it starts.
        self.settings.save_now();
        if let Err(err) = self.open_window() {
            log::error!("could not start the window: {err:#}");
            self.failed.set(true);
            self.quit();
        }
    }

    fn open_window(self: &Rc<Self>) -> Result<()> {
        let mut child = window_command()?.spawn()?;
        let from = child.stdout.take().context("it has an output")?;
        let to = child.stdin.take().context("it has an input")?;
        #[cfg(windows)]
        messages::let_forward(child.id());
        self.take_in(link::across(from, to), Some(child));
        Ok(())
    }

    fn take_in(self: &Rc<Self>, post: Post, child: Option<Child>) {
        let Post { told, mut asks } = post;
        let number = self.windows.get() + 1;
        self.windows.set(number);
        self.untold.take();
        self.window.replace(Some(Window {
            number,
            told,
            child,
            heard: Cell::new(0),
            open: Cell::new(false),
            context: RefCell::default(),
        }));
        self.tell(Told::Updates(self.updates.status()));
        self.tell_seat();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Some(ask) = asks.recv().await {
                let Some(this) = weak.upgrade() else { return };
                if !this.is_now(number) {
                    return;
                }
                this.hear(ask);
            }
            if let Some(this) = weak.upgrade().filter(|this| this.is_now(number)) {
                this.lost();
            }
        });
    }

    fn is_now(&self, number: u64) -> bool {
        (self.window.borrow().as_ref()).is_some_and(|window| window.number == number)
    }

    fn hear(self: &Rc<Self>, ask: Ask) {
        match ask {
            Ask::Open => {
                if let Some(window) = &*self.window.borrow() {
                    window.open.set(true);
                }
                Updates::announce(self);
            }
            Ask::Closed => self.closed(),
            Ask::Focused(focused) => gtk::set_focused(focused),
            Ask::Enter(stored) => self.enter(stored),
            Ask::Leave(why) => self.leave(why),
            Ask::Quit { again } => {
                if again {
                    AGAIN.store(true, Ordering::SeqCst);
                }
                self.quit();
            }
            Ask::Settings(changes) => {
                self.change(changes);
                self.count();
            }
            Ask::Act(act) => {
                if let Some(player) = self.player() {
                    perform(act, &player.playback);
                }
                self.count();
            }
            // What it says ends here, and with that the window: see `lost`.
            Ask::Bye => {}
            Ask::CheckUpdates => Updates::check(self, true),
            Ask::Renew(id, stale) => self.renew(id, stale),
            Ask::ClearAudio(id) => {
                let told = self.told();
                runtime::runtime().spawn(async move {
                    let wrong = playback::clear_audio_cache().await.err();
                    if let Some(told) = told {
                        let _ = told.send(Told::Cleared(id, wrong.map(|err| format!("{err:#}"))));
                    }
                });
            }
        }
    }

    fn change(self: &Rc<Self>, mut changes: settings::Changes) {
        // The player says these to the media controls too.
        if let Some(player) = self.player() {
            if let Some(volume) = changes.remove("volume").and_then(|v| v.as_f64()) {
                player.playback.set_volume(volume);
            }
            if let Some(muted) = changes.remove("muted").and_then(|v| v.as_bool()) {
                player.playback.set_muted(muted);
            }
        }
        let checked = self.settings.get().check_updates;
        self.settings.update(|s| s.change(changes));
        let check = self.settings.get().check_updates;
        if check != checked {
            Updates::allow(self, check);
        }
    }

    fn renew(&self, id: u64, stale: String) {
        let Some(told) = self.told() else { return };
        let api = self.player().map(|player| player.api.clone());
        runtime::runtime().spawn(async move {
            let tokens = match api {
                Some(api) => api.renewed(&stale).await.map_err(|err| {
                    match err.downcast_ref::<tidal::Error>() {
                        Some(tidal::Error::SessionExpired) => Refusal::Expired,
                        _ => Refusal::Other(format!("{err:#}")),
                    }
                }),
                None => Err(Refusal::Other("signed out".into())),
            };
            let _ = told.send(Told::Renewed(id, tokens));
        });
    }

    /// The music goes on, or there is nothing left to stay for.
    fn closed(self: &Rc<Self>) {
        gtk::set_focused(false);
        if self.together {
            if let Some(window) = &*self.window.borrow() {
                window.open.set(false);
            }
        } else {
            self.see_off();
        }
        mem::trim_soon();
        let stays = self.player().is_some() && self.settings.get().background;
        if !stays || self.quitting.get() {
            self.quit();
        }
    }

    /// The window ended without a word, or had said that it was quitting.
    fn lost(self: &Rc<Self>) {
        let opened = (self.window.borrow().as_ref()).is_some_and(|window| window.open.get());
        if !self.quitting.get() {
            log::warn!("the window ended by itself");
            // It never opened, and would not the next time either.
            if !opened {
                self.failed.set(true);
                self.see_off();
                return self.quit();
            }
        }
        self.closed();
    }

    /// Lets go of the window's process, which may take a moment to end.
    fn see_off(self: &Rc<Self>) {
        let Some(child) = self.window.take().and_then(|window| window.child) else {
            return;
        };
        self.leaving.borrow_mut().push(child);
        let since = Instant::now();
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(100), move || {
            let Some(this) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let mut leaving = this.leaving.borrow_mut();
            leaving.retain_mut(|child| matches!(child.try_wait(), Ok(None)));
            if leaving.is_empty() {
                return glib::ControlFlow::Break;
            }
            if since.elapsed() > PATIENCE {
                log::warn!("a window did not end: ending it");
                for child in leaving.iter_mut() {
                    let _ = child.kill();
                }
            }
            glib::ControlFlow::Continue
        });
    }

    /// Waits for every window to end: nothing may use the files of a version that is replaced.
    fn end_windows(&self) {
        let mut children = self.leaving.take();
        children.extend(self.window.take().and_then(|window| window.child));
        let since = Instant::now();
        while !children.is_empty() {
            children.retain_mut(|child| matches!(child.try_wait(), Ok(None)));
            if since.elapsed() > PATIENCE {
                for child in &mut children {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Quits, once the window has said how large it was left.
    fn quit(self: &Rc<Self>) {
        let again = self.quitting.replace(true);
        let window = self.told();
        if let Some(told) = &window
            && !again
        {
            let _ = told.send(Told::Quit);
        }
        if self.together {
            // The window's side ends the process, and calls `finish`.
            return;
        }
        if window.is_none() {
            return self.finish();
        }
        if !again {
            let finish = self.later(|this| this.finish());
            glib::timeout_add_local_once(PATIENCE, finish);
        }
    }

    /// What GTK does when the app ends: the player saves the queue and leaves the desktop.
    pub fn finish(&self) {
        if self.done.replace(true) {
            return;
        }
        self.app.emit_by_name::<()>("shutdown", &[]);
        self.settings.save_now();
    }

    // ---- What it is told ------------------------------------------------------------

    fn told(&self) -> Option<UnboundedSender<Told>> {
        self.window
            .borrow()
            .as_ref()
            .map(|window| window.told.clone())
    }

    fn tell(&self, what: Told) {
        if let Some(told) = self.told() {
            let _ = told.send(what);
        }
    }

    pub fn follow(&self, links: Vec<Target>) {
        if !links.is_empty() {
            self.tell(Told::Links(links));
        }
    }

    /// Whether there is a window, with someone signed in, to say things in.
    pub fn listens(&self) -> bool {
        let open = (self.window.borrow().as_ref()).is_some_and(|window| window.open.get());
        open && self.player().is_some()
    }

    pub fn tell_updates(&self) {
        self.tell(Told::Updates(self.updates.status()));
    }

    pub fn announce_update(&self) {
        self.tell(Told::Announce);
    }

    /// Everything, and then who is signed in: by then the window knows what plays.
    fn tell_seat(&self) {
        {
            let mut untold = self.untold.borrow_mut();
            untold.settings = true;
            untold.queue = true;
        }
        if let Some(window) = &*self.window.borrow() {
            window.context.take();
        }
        self.tell_mirror();
        self.tell(Told::Seat(match &*self.stay.borrow() {
            Stay::Opening => Seat::Opening,
            Stay::In(player) => Seat::In(player.api.stored()),
            Stay::Out(why) => Seat::Out(why.clone()),
        }));
    }

    fn count(self: &Rc<Self>) {
        if let Some(window) = &*self.window.borrow() {
            window.heard.set(window.heard.get() + 1);
        }
        self.owe(|_| {});
    }

    /// Something to tell the window, together with whatever else happens in the same breath.
    fn owe(self: &Rc<Self>, what: impl FnOnce(&mut Untold)) {
        if self.window.borrow().is_none() {
            return;
        }
        let mut untold = self.untold.borrow_mut();
        what(&mut untold);
        if !std::mem::replace(&mut untold.soon, true) {
            self.later(|this| this.tell_mirror())();
        }
    }

    fn tell_mirror(&self) {
        let window = self.window.borrow();
        let Some(window) = &*window else { return };
        let untold = self.untold.take();
        let player = self.player();
        let playback = player.as_ref().map(|player| &player.playback);
        let mirror = Mirror {
            heard: window.heard.get(),
            now: playback.map(|p| now(p)).unwrap_or_default(),
            settings: untold.settings.then(|| self.settings.get()),
            queue: playback
                .filter(|_| untold.queue)
                .map(|p| line(p, &mut window.context.borrow_mut())),
            events: untold.events,
        };
        let _ = window.told.send(Told::Mirror(Box::new(mirror)));
    }
}

fn perform(act: Act, playback: &Rc<Playback>) {
    match act {
        Act::Play {
            songs,
            from,
            source,
        } => playback.play_tracks(songs, from, source),
        Act::PlayNext(songs) => playback.play_next(songs),
        Act::Add(songs) => playback.add_to_queue(songs),
        Act::Toggle => playback.toggle(),
        Act::Next => playback.next(),
        Act::Previous => playback.previous(),
        Act::Seek(to) => playback.seek(to),
        Act::Shuffle(shuffle) => playback.set_shuffle(shuffle),
        Act::Repeat(repeat) => playback.set_repeat(repeat),
        Act::Sleep(timer) => playback.set_sleep_timer(timer),
        Act::Jump(index) => playback.jump_to(index),
        Act::Remove(index) => playback.remove(index),
        Act::Move(from, to) => playback.move_item(from, to),
        Act::Clear => playback.clear_upcoming(),
        Act::Restore(snapshot) => playback.restore_queue(snapshot),
    }
}

fn now(playback: &Playback) -> Now {
    Now {
        state: playback.state(),
        position: playback.position(),
        duration: playback.duration(),
        shuffle: playback.shuffle(),
        repeat: playback.repeat(),
        format: playback.format(),
        details: playback.format_details(),
        sleep: playback
            .sleep_timer()
            .map(|timer| (timer, playback.sleep_timer_remaining())),
    }
}

/// The queue, with the songs of its context only if they are not those in `told`.
fn line(playback: &Playback, told: &mut Option<Vec<u64>>) -> Line {
    playback.look_at_queue(|queue| {
        let songs = queue.context();
        let same = told.as_ref().is_some_and(|told| {
            told.len() == songs.len() && told.iter().zip(songs).all(|(id, song)| *id == song.id)
        });
        if !same {
            *told = Some(songs.iter().map(|song| song.id).collect());
        }
        Line {
            context: (!same).then(|| songs.to_vec()),
            outline: queue.outline(),
            source: queue.source().cloned(),
            history: queue.history(),
        }
    })
}

/// Windows delivers what happens to the tray's icon and the media controls as messages for the
/// thread that made them, which somebody has to hand out.
#[cfg(windows)]
mod messages {
    use gtk::glib::{MainContext, ffi, translate::ToGlibPtr};
    use std::{ffi::c_void, mem::MaybeUninit, ptr};

    #[repr(C)]
    struct Message {
        window: *mut c_void,
        kind: u32,
        first: usize,
        second: isize,
        time: u32,
        point: [i32; 2],
        private: u32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn PeekMessageW(
            message: *mut Message,
            window: *mut c_void,
            from: u32,
            to: u32,
            remove: u32,
        ) -> i32;
        fn TranslateMessage(message: *const Message) -> i32;
        fn DispatchMessageW(message: *const Message) -> isize;
        fn AllowSetForegroundWindow(process: u32) -> i32;
    }

    const PM_REMOVE: u32 = 1;
    /// What GLib calls the message queue, among the things to wait for.
    const G_WIN32_MSG_HANDLE: i64 = 19_981_206;

    /// Has GLib wake up for them too.
    pub fn watch(context: &MainContext) {
        let queue = Box::leak(Box::new(ffi::GPollFD {
            fd: G_WIN32_MSG_HANDLE as _,
            events: ffi::G_IO_IN as _,
            revents: 0,
        }));
        // Safety: GLib keeps the pointer, which is never freed.
        unsafe { ffi::g_main_context_add_poll(context.to_glib_none().0, queue, 0) };
    }

    pub fn dispatch() {
        let mut message = MaybeUninit::<Message>::uninit();
        // Safety: the message is only read once Windows says that it has written one.
        unsafe {
            while PeekMessageW(message.as_mut_ptr(), ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(message.as_ptr());
                DispatchMessageW(message.as_ptr());
            }
        }
    }

    /// Lets the window come to the front, when it was this process that was clicked.
    pub fn let_forward(process: u32) {
        // Safety: it only takes a number.
        unsafe { AllowSetForegroundWindow(process) };
    }
}
