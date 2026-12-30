//! The little of GTK and libadwaita that Swell's modules below its interface name, without GTK.
//!
//! Those modules say `gtk::glib`, `gtk::gio` and, to talk to the desktop, `adw::Application`.
//! Marea compiles the very same files, with this crate under both names: GLib and GIO are the
//! real ones, the application is GIO's, and its window is whatever Marea says it is.

use std::cell::{Cell, RefCell};

pub use gio;
pub use glib;

pub type Application = gio::Application;

pub mod prelude {
    pub use crate::GtkApplicationExt;
    pub use gio::prelude::*;
}

thread_local! {
    static FOCUSED: Cell<bool> = const { Cell::new(false) };
    static PRESENT: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Tells the player whether its window is in front, so that it knows when to notify.
pub fn set_focused(focused: bool) {
    FOCUSED.set(focused);
}

/// Sets what bringing the window to the front means.
pub fn on_present(present: impl Fn() + 'static) {
    PRESENT.set(Some(Box::new(present)));
}

/// Marea's only window, as the player sees it.
pub struct Window;

impl Window {
    pub fn present(&self) {
        PRESENT.with_borrow(|present| {
            if let Some(present) = present {
                present();
            }
        });
    }

    pub fn is_active(&self) -> bool {
        FOCUSED.get()
    }
}

pub struct ApplicationInhibitFlags;

impl ApplicationInhibitFlags {
    pub const SUSPEND: Self = Self;
}

pub trait GtkApplicationExt {
    fn active_window(&self) -> Option<Window>;

    /// 0 means refused. The player also holds a logind lock, which does the work here.
    fn inhibit(&self, _: Option<&Window>, _: ApplicationInhibitFlags, _: Option<&str>) -> u32 {
        0
    }

    fn uninhibit(&self, _cookie: u32) {}
}

impl GtkApplicationExt for gio::Application {
    fn active_window(&self) -> Option<Window> {
        Some(Window)
    }
}

#[derive(PartialEq)]
pub enum TextDirection {
    Ltr,
    Rtl,
}

pub struct Widget;

impl Widget {
    pub fn default_direction() -> TextDirection {
        TextDirection::Ltr
    }
}

pub fn is_initialized_main_thread() -> bool {
    false
}
