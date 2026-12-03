#![allow(unexpected_cfgs)] // objc 0.2 macros probe `cargo-clippy`.
//! Native macOS integration points.
//!
//! Everything here is intentionally small and dependency-light. These helpers
//! are the places where Palm reaches out to AppKit, the shell, or system
//! services instead of trying to reimplement them.

use std::process::Command;

pub fn install_crash_guard() -> std::io::Result<()> {
    let home = dirs::home_dir().unwrap_or_default();
    let log_dir = home.join("Library/Logs/Palm");
    let _ = std::fs::create_dir_all(&log_dir);
    Ok(())
}

/// Match the native window chrome (titlebar, traffic lights, background) to
/// Palm's current appearance. `eframe` keeps the titlebar transparent so the
/// app canvas shows through; without this the strip above the app would follow
/// the system appearance instead of the one chosen inside Palm.
#[cfg(target_os = "macos")]
pub fn set_window_appearance(dark: bool) {
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};
    use std::ffi::CString;

    unsafe {
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return;
        }
        let windows: *mut Object = msg_send![app, windows];
        if windows.is_null() {
            return;
        }
        let count: usize = msg_send![windows, count];
        if count == 0 {
            return;
        }
        let appearance_name = if dark { "NSAppearanceNameDarkAqua" } else { "NSAppearanceNameAqua" };
        let Ok(c_name) = CString::new(appearance_name) else { return };
        let name: *mut Object = msg_send![class!(NSString), stringWithUTF8String: c_name.as_ptr()];
        let appearance: *mut Object = msg_send![class!(NSAppearance), appearanceNamed: name];
        let (r, g, b) = if dark {
            (13.0_f64 / 255.0, 13.0_f64 / 255.0, 14.0_f64 / 255.0)
        } else {
            (240.0_f64 / 255.0, 239.0_f64 / 255.0, 236.0_f64 / 255.0)
        };
        let color: *mut Object = msg_send![class!(NSColor), colorWithSRGBRed: r green: g blue: b alpha: 1.0_f64];
        for index in 0..count {
            let window: *mut Object = msg_send![windows, objectAtIndex: index];
            if window.is_null() {
                continue;
            }
            let _: () = msg_send![window, setAppearance: appearance];
            let _: () = msg_send![window, setBackgroundColor: color];
            let _: () = msg_send![window, setTitlebarAppearsTransparent: true];
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn set_window_appearance(_dark: bool) {}

/// Move the traffic lights so they sit centred in Palm's taller titlebar
/// (`center_y` is measured from the top of the window). AppKit lays the
/// buttons out again on resize, so this is cheap and safe to call every frame.
#[cfg(target_os = "macos")]
pub fn position_traffic_lights(left: f64, center_y: f64) {
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSRect {
        origin: NSPoint,
        size: NSSize,
    }

    unsafe {
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return;
        }
        let windows: *mut Object = msg_send![app, windows];
        if windows.is_null() {
            return;
        }
        let count: usize = msg_send![windows, count];
        for index in 0..count {
            let window: *mut Object = msg_send![windows, objectAtIndex: index];
            if window.is_null() {
                continue;
            }
            // NSWindowCloseButton = 0, MiniaturizeButton = 1, ZoomButton = 2.
            let close: *mut Object = msg_send![window, standardWindowButton: 0usize];
            let mini: *mut Object = msg_send![window, standardWindowButton: 1usize];
            let zoom: *mut Object = msg_send![window, standardWindowButton: 2usize];
            if close.is_null() || mini.is_null() || zoom.is_null() {
                continue;
            }
            let container: *mut Object = msg_send![close, superview];
            if container.is_null() {
                continue;
            }
            let container_frame: NSRect = msg_send![container, frame];
            let close_frame: NSRect = msg_send![close, frame];
            let mini_frame: NSRect = msg_send![mini, frame];
            let spacing = (mini_frame.origin.x - close_frame.origin.x).max(16.0);
            let height = close_frame.size.height;
            let top = center_y - height / 2.0;
            let flipped: bool = msg_send![container, isFlipped];
            let y = if flipped { top } else { (container_frame.size.height - top - height).max(0.0) };
            for (i, button) in [close, mini, zoom].into_iter().enumerate() {
                let origin = NSPoint { x: left + spacing * i as f64, y };
                let current: NSRect = msg_send![button, frame];
                if (current.origin.x - origin.x).abs() > 0.25 || (current.origin.y - origin.y).abs() > 0.25 {
                    let _: () = msg_send![button, setFrameOrigin: origin];
                }
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn position_traffic_lights(_left: f64, _center_y: f64) {}

/// Reveal a path in Finder.
/// Show Palm's Clear (glass) icon or its default one, in the Dock now and on
/// the app bundle in Finder, so it sticks after Palm quits. The bundle is only
/// touched when its custom icon actually needs to change.
#[cfg(target_os = "macos")]
pub fn set_app_icon(clear: bool) {
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};
    use std::ffi::{CStr, CString};

    static CLEAR_ICNS: &[u8] = include_bytes!("../assets/brand/PalmClear.icns");
    unsafe {
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return;
        }
        let image: *mut Object = if clear {
            let data: *mut Object = msg_send![class!(NSData), dataWithBytes: CLEAR_ICNS.as_ptr() length: CLEAR_ICNS.len()];
            let img: *mut Object = msg_send![class!(NSImage), alloc];
            let img: *mut Object = msg_send![img, initWithData: data];
            if img.is_null() {
                return;
            }
            img
        } else {
            std::ptr::null_mut()
        };
        // nil restores the bundle's own icon.
        let _: () = msg_send![app, setApplicationIconImage: image];

        let bundle: *mut Object = msg_send![class!(NSBundle), mainBundle];
        if bundle.is_null() {
            return;
        }
        let path: *mut Object = msg_send![bundle, bundlePath];
        if path.is_null() {
            return;
        }
        let utf8: *const std::os::raw::c_char = msg_send![path, UTF8String];
        if utf8.is_null() {
            return;
        }
        let bundle_path = CStr::from_ptr(utf8).to_string_lossy().into_owned();
        if !bundle_path.ends_with(".app") {
            return; // running from `cargo run`: nothing to decorate
        }
        let has_custom = std::path::Path::new(&bundle_path).join("Icon\r").exists();
        if has_custom == clear {
            return;
        }
        let Ok(c_path) = CString::new(bundle_path) else { return };
        let ns_path: *mut Object = msg_send![class!(NSString), stringWithUTF8String: c_path.as_ptr()];
        let workspace: *mut Object = msg_send![class!(NSWorkspace), sharedWorkspace];
        let _: bool = msg_send![workspace, setIcon: image forFile: ns_path options: 0usize];
    }
}

#[cfg(not(target_os = "macos"))]
pub fn set_app_icon(_clear: bool) {}

pub fn reveal_in_finder(path: &std::path::Path) {
    let _ = Command::new("/usr/bin/open").arg("-R").arg(path).spawn();
}

/// Open a path with the default (or a chosen) application.
pub fn open_external(path: &std::path::Path) {
    let _ = Command::new("/usr/bin/open").arg(path).spawn();
}

/// Editors Palm can hand a project to, in the order they are offered.
const EDITORS: &[&str] = &["Cursor", "Visual Studio Code", "Zed", "Windsurf", "Antigravity", "Sublime Text", "Nova", "Xcode"];

/// The editors installed on this Mac (looked up once).
pub fn installed_editors() -> &'static [&'static str] {
    static FOUND: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    FOUND.get_or_init(|| {
        let home = dirs::home_dir().unwrap_or_default();
        EDITORS
            .iter()
            .copied()
            .filter(|name| {
                let bundle = format!("{name}.app");
                std::path::Path::new("/Applications").join(&bundle).exists() || home.join("Applications").join(&bundle).exists()
            })
            .collect()
    })
}

/// Open `path` in the named application (`open -a`).
pub fn open_in_app(app: &str, path: &std::path::Path) -> Result<(), String> {
    let status = Command::new("/usr/bin/open")
        .arg("-a")
        .arg(app)
        .arg(path)
        .status()
        .map_err(|e| format!("Couldn't run open: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{app} didn't open {}.", path.display()))
    }
}

pub fn open_url(url: &str) {
    let _ = Command::new("/usr/bin/open").arg(url).spawn();
}

/// Quick Look preview.
pub fn quick_look(path: &std::path::Path) {
    let _ = Command::new("/usr/bin/qlmanage").arg("-p").arg(path).spawn();
}

/// Native notification via osascript. Used sparingly: only for long-running
/// tasks finishing while Palm is in the background.
pub fn notify(title: &str, body: &str) {
    let escaped_title = title.replace('"', "\\\"");
    let escaped_body = body.replace('"', "\\\"");
    let script = format!(
        "display notification \"{}\" with title \"{}\"",
        escaped_body, escaped_title
    );
    let _ = Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .spawn();
}

/// Whether the user has asked macOS to reduce motion. Checked once and cached:
/// this is a user preference, not something that needs to hit the shell per frame.
pub fn reduced_motion() -> bool {
    use std::sync::OnceLock;
    static REDUCED: OnceLock<bool> = OnceLock::new();
    *REDUCED.get_or_init(|| {
        std::env::var("PALM_REDUCE_MOTION").ok().as_deref() == Some("1")
            || Command::new("/usr/bin/defaults")
                .args(["read", "com.apple.universalaccess", "reduceMotion"])
                .output()
                .map(|out| String::from_utf8_lossy(&out.stdout).trim() == "1")
                .unwrap_or(false)
    })
}

/// Accent color hint from the system (best effort).
pub fn system_accent_is_multicolor() -> bool {
    true
}

/// Check whether a command exists on PATH.
/// Whether `name` is on PATH. Cached: settings pages ask every frame.
pub fn command_exists(name: &str) -> bool {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: once_cell::sync::Lazy<Mutex<HashMap<String, bool>>> = once_cell::sync::Lazy::new(|| Mutex::new(HashMap::new()));
    if let Some(hit) = CACHE.lock().ok().and_then(|c| c.get(name).copied()) {
        return hit;
    }
    let found = which::which(name).is_ok();
    if let Ok(mut c) = CACHE.lock() {
        c.insert(name.to_string(), found);
    }
    found
}

/// The user's login shell, falling back to zsh on macOS.
pub fn login_shell() -> String {
    std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string())
}

/// The signed-in user's full name (falls back to the account name). Read
/// once from the local directory service and cached.
pub fn user_display_name() -> String {
    use std::sync::OnceLock;
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        let full = Command::new("/usr/bin/id")
            .arg("-F")
            .output()
            .ok()
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
            .filter(|s| !s.is_empty());
        full.or_else(|| std::env::var("USER").ok().filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "You".to_string())
    })
    .clone()
}
