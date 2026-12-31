//! In a Flatpak logind is out of reach, so the desktop's portal is asked. Elsewhere there is
//! nothing to do: the player holds a logind lock.

use gio::prelude::*;
use glib::{Variant, VariantTy};
use std::{cell::Cell, collections::HashMap, path::Path};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const SUSPEND: u32 = 4;

thread_local! {
    static LAST: Cell<u32> = const { Cell::new(0) };
}

fn call(bus: &gio::DBusConnection, path: &str, interface: &str, method: &str, args: Variant) {
    let method_name = method.to_owned();
    bus.call(
        Some(PORTAL),
        path,
        interface,
        method,
        Some(&args),
        None::<&VariantTy>,
        gio::DBusCallFlags::NONE,
        -1,
        gio::Cancellable::NONE,
        move |answer| {
            if let Err(err) = answer {
                eprintln!("desktop portal, {method_name}: {err}");
            }
        },
    );
}

pub fn hold(why: &str) -> u32 {
    let cookie = LAST.get() + 1;
    let Some(bus) = bus() else { return 0 };
    let options = HashMap::from([
        ("reason", why.to_variant()),
        ("handle_token", format!("swell{cookie}").to_variant()),
    ]);
    LAST.set(cookie);
    let args = ("", SUSPEND, options).to_variant();
    let path = "/org/freedesktop/portal/desktop";
    let interface = "org.freedesktop.portal.Inhibit";
    call(&bus, path, interface, "Inhibit", args);
    cookie
}

pub fn release(cookie: u32) {
    let Some(bus) = bus() else { return };
    let Some(name) = bus.unique_name() else {
        return;
    };
    // The portal names a request after who asked and the word it was given.
    let who = name.trim_start_matches(':').replace('.', "_");
    let path = format!("/org/freedesktop/portal/desktop/request/{who}/swell{cookie}");
    let interface = "org.freedesktop.portal.Request";
    call(&bus, &path, interface, "Close", ().to_variant());
}

fn bus() -> Option<gio::DBusConnection> {
    if !Path::new("/.flatpak-info").exists() {
        return None;
    }
    gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()
}
