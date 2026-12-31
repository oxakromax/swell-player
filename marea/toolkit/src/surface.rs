//! The window that Windows' media controls belong to. They need one for as long as the player
//! lives, and Marea's own goes away when it is closed to the background: this one is never seen.

use crate::Window;
use std::{cell::OnceCell, ffi::c_void, ptr};

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        style_more: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: *mut c_void,
        menu: *mut c_void,
        instance: *mut c_void,
        param: *const c_void,
    ) -> *mut c_void;
}

const WS_EX_TOOLWINDOW: u32 = 0x80;

/// A window's handle.
#[derive(Clone, Copy)]
pub struct Handle(pub *mut c_void);

pub struct Win32Surface(Handle);

impl Win32Surface {
    pub fn handle(&self) -> Handle {
        self.0
    }
}

/// What GTK calls the native side of a window.
pub struct Surface(Win32Surface);

/// There is only one kind.
pub trait Is {
    fn of(surface: &Surface) -> &Self;
}

impl Is for Win32Surface {
    fn of(surface: &Surface) -> &Self {
        &surface.0
    }
}

impl Surface {
    pub fn downcast_ref<T: Is>(&self) -> Option<&T> {
        Some(T::of(self))
    }
}

thread_local! {
    static HIDDEN: OnceCell<Handle> = const { OnceCell::new() };
}

fn hidden() -> Handle {
    HIDDEN.with(|cell| {
        *cell.get_or_init(|| {
            let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
            let (class, name) = (wide("STATIC"), wide("Swell"));
            // Safety: the strings are NUL-terminated and outlive the call, and the class is the
            // system's own. The window lives as long as this thread, the main one.
            Handle(unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    class.as_ptr(),
                    name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null(),
                )
            })
        })
    })
}

impl Window {
    pub fn surface(&self) -> Option<Surface> {
        let handle = hidden();
        (!handle.0.is_null()).then_some(Surface(Win32Surface(handle)))
    }

    /// It is there from the first time it is asked for.
    pub fn is_realized(&self) -> bool {
        true
    }

    pub fn connect_realize(&self, _: impl Fn(&Self) + 'static) {}
}
