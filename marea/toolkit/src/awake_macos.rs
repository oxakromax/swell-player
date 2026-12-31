//! An IOKit power assertion: the Mac does not fall asleep while there is one.

use std::ffi::{CString, c_char, c_void};

type CFString = *const c_void;

const UTF8: u32 = 0x0800_0100;
const LEVEL_ON: u32 = 255;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(
        allocator: *const c_void,
        text: *const c_char,
        encoding: u32,
    ) -> CFString;
    fn CFRelease(object: *const c_void);
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(
        kind: CFString,
        level: u32,
        name: CFString,
        assertion: *mut u32,
    ) -> i32;
    fn IOPMAssertionRelease(assertion: u32) -> i32;
}

pub fn hold(why: &str) -> u32 {
    let why = CString::new(why).unwrap_or_default();
    let mut assertion = 0;
    // Safety: both strings are NUL-terminated and copied; whatever is created is released.
    unsafe {
        let kind = c"PreventUserIdleSystemSleep".as_ptr();
        let kind = CFStringCreateWithCString(std::ptr::null(), kind, UTF8);
        let name = CFStringCreateWithCString(std::ptr::null(), why.as_ptr(), UTF8);
        if !kind.is_null() && !name.is_null() {
            let result = IOPMAssertionCreateWithName(kind, LEVEL_ON, name, &mut assertion);
            if result != 0 {
                assertion = 0;
            }
        }
        for string in [kind, name] {
            if !string.is_null() {
                CFRelease(string);
            }
        }
    }
    assertion
}

pub fn release(cookie: u32) {
    // Safety: it only takes a number, which `hold` gave.
    unsafe { IOPMAssertionRelease(cookie) };
}
