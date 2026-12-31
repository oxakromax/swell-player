//! Lets GLib live inside GPUI.
//!
//! Swell's player waits for things (GStreamer, timers, answers from TIDAL) on GLib's main
//! context, which GTK would run. GPUI runs its own loop on this thread, so another thread sleeps
//! until GLib has something to do, and only then is GLib given its turn here. Nothing polls:
//! with the music paused, both sleep.

use glib::{MainContext, ffi, translate::ToGlibPtr};
use gpui::App;
use std::{future::poll_fn, sync::mpsc, task::Poll};
use tokio::sync::oneshot;

struct Wait {
    on: Vec<ffi::GPollFD>,
    timeout: i32,
    done: oneshot::Sender<()>,
}

/// Turns of GLib before GPUI gets one.
const TURNS: usize = 32;

pub fn start(cx: &App) {
    let context = MainContext::default();
    // Held for good: GLib then knows that waking this thread takes a signal, and never runs the
    // player's callbacks on some other thread.
    std::mem::forget(context.acquire().expect("nothing else runs GLib"));
    let (waits, asked) = mpsc::channel::<Wait>();
    std::thread::Builder::new()
        .name("glib-wait".into())
        .spawn(move || {
            for mut wait in asked {
                // Safety: the descriptors are a valid array of that length.
                unsafe {
                    ffi::g_poll(wait.on.as_mut_ptr(), wait.on.len() as u32, wait.timeout);
                }
                let _ = wait.done.send(());
            }
        })
        .expect("a thread can be started");
    cx.spawn(async move |_| {
        loop {
            for _ in 0..TURNS {
                if !context.iteration(false) {
                    break;
                }
            }
            let Some((on, timeout)) = until(&context) else {
                breathe().await;
                continue;
            };
            let (done, woken) = oneshot::channel();
            if waits.send(Wait { on, timeout, done }).is_err() {
                return;
            }
            let _ = woken.await;
        }
    })
    .detach();
}

/// Gives GLib its turns now, for what was asked of it before leaving.
pub fn settle() {
    for _ in 0..TURNS {
        if !MainContext::default().iteration(false) {
            return;
        }
    }
}

/// GLib does not wake a thread for what that same thread asks of it. Called after everything
/// Marea asks of the player.
pub fn poke() {
    MainContext::default().wakeup();
}

/// What GLib waits for, and for how long; nothing if something is ready now.
fn until(context: &MainContext) -> Option<(Vec<ffi::GPollFD>, i32)> {
    let context: *mut ffi::GMainContext = context.to_glib_none().0;
    let (mut priority, mut timeout) = (0, -1);
    // Safety: this thread owns the context, and `g_main_context_query` never writes more than
    // the length it is given.
    unsafe {
        if ffi::g_main_context_prepare(context, &mut priority) != 0 {
            return None;
        }
        let empty = ffi::GPollFD {
            fd: 0,
            events: 0,
            revents: 0,
        };
        let mut on = vec![empty; 8];
        loop {
            let room = on.len() as i32;
            let needed =
                ffi::g_main_context_query(context, priority, &mut timeout, on.as_mut_ptr(), room);
            on.resize(needed as usize, empty);
            if needed <= room {
                return Some((on, timeout));
            }
        }
    }
}

/// Lets everything else on this thread go first.
async fn breathe() {
    let mut waited = false;
    poll_fn(|cx| {
        if waited {
            return Poll::Ready(());
        }
        waited = true;
        cx.waker().wake_by_ref();
        Poll::Pending
    })
    .await;
}
