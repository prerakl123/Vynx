//! What the system asks of every program. The answers may take a while, so nothing
//! here is called on the thread of the window.

/// Whether the system asks for less motion, or `None` if it cannot say.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn reduced_motion() -> Option<bool> {
    use std::time::Duration;
    use zbus::{blocking::connection::Builder, zvariant};

    // The portal of the desktop, which also answers sandboxed programs.
    let bus = Builder::session().ok()?.method_timeout(Duration::from_secs(2)).build().ok()?;
    let read = |namespace: &str, key: &str| -> Option<zvariant::OwnedValue> {
        let portal = Some("org.freedesktop.portal.Desktop");
        let path = "/org/freedesktop/portal/desktop";
        let interface = Some("org.freedesktop.portal.Settings");
        let reply = bus.call_method(portal, path, interface, "Read", &(namespace, key)).ok()?;
        reply.body().deserialize().ok()
    };
    // `Read` wraps the value in a second variant.
    fn plain<'a>(value: &'a zvariant::Value<'a>) -> &'a zvariant::Value<'a> {
        match value {
            zvariant::Value::Value(inner) => plain(inner),
            other => other,
        }
    }
    // The common setting, and GNOME's own for systems that do not have it yet.
    let common = read("org.freedesktop.appearance", "reduced-motion");
    let common = common.and_then(|v| match plain(&v) {
        zvariant::Value::U32(n) => Some(*n == 1),
        _ => None,
    });
    if common == Some(true) {
        return common;
    }
    let gnome = read("org.gnome.desktop.interface", "enable-animations");
    let gnome = gnome.and_then(|v| match plain(&v) {
        zvariant::Value::Bool(on) => Some(!on),
        _ => None,
    });
    gnome.or(common)
}

/// "Show animations in Windows", off.
#[cfg(windows)]
pub fn reduced_motion() -> Option<bool> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut std::ffi::c_void, flags: u32) -> i32;
    }
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut animates: i32 = 1;
    // SAFETY: this action writes one BOOL, the size of the `i32` it is given.
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animates).cast(), 0) };
    (ok != 0).then_some(animates == 0)
}

/// "Reduce motion" in the accessibility settings.
#[cfg(target_os = "macos")]
pub fn reduced_motion() -> Option<bool> {
    use objc2::{class, msg_send, rc::Retained, rc::autoreleasepool, runtime::AnyObject};

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {}
    autoreleasepool(|_| {
        // SAFETY: both are documented, take nothing, and may be used from any thread.
        unsafe {
            let workspace: Option<Retained<AnyObject>> = msg_send![class!(NSWorkspace), sharedWorkspace];
            let reduce: bool = msg_send![&*workspace?, accessibilityDisplayShouldReduceMotion];
            Some(reduce)
        }
    })
}

#[cfg(test)]
mod tests {
    /// Asks the real system and changes nothing. Run it by name with
    /// `-- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn what_this_system_says() {
        let start = std::time::Instant::now();
        let answer = super::reduced_motion();
        println!("reduced motion: {answer:?}, after {:?}", start.elapsed());
    }
}
