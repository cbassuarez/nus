//! Opt-in, isolated macOS .shot runs. Rendering and scripted input stay live.
//! Neither starting a check nor opening a secondary surface may take focus.
use std::sync::atomic::{AtomicBool, Ordering};
use winit::window::Window;

static ENABLED: AtomicBool = AtomicBool::new(false);
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn refuse(reason: &str) -> ! {
    eprintln!("NEEDS_WINDOW: {reason}");
    std::process::exit(77)
}

pub fn prepare() {
    if std::env::var_os("NUS_SHOT_BACKGROUND").is_none() {
        return;
    }
    #[cfg(not(target_os = "macos"))]
    refuse("background checks require macOS");
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy as Policy};
        let dir = std::env::var_os("NUS_SHOT_DIR").and_then(|p| std::fs::canonicalize(p).ok());
        let shot = std::env::var_os("NUS_SHOT").and_then(|p| std::fs::canonicalize(p).ok());
        if dir.is_none()
            || dir
                != std::env::current_dir()
                    .ok()
                    .and_then(|p| p.canonicalize().ok())
            || shot
                .as_ref()
                .is_none_or(|p| !p.is_file() || p.parent() != dir.as_deref())
            || std::env::var_os("NUS_SHOT_INTERACTIVE").is_some()
        {
            refuse("use scripts/run-background.py with a disposable profile");
        }
        let profile = dir.unwrap().join("profile");
        if std::env::var_os("NUS_TEST_REAL_KEYCHAIN").is_some()
            || crate::private::enabled()
            || nus_vault::begin_disposable_profile(&profile).is_err()
        {
            refuse("background checks require a fresh, disposable vault");
        }
        ENABLED.store(true, Ordering::Relaxed);
        let app = NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap());
        if app.activationPolicy() != Policy::Prohibited
            && !app.setActivationPolicy(Policy::Prohibited)
        {
            refuse("could not prohibit activation");
        }
        verify();
    }
}

pub fn verify() {
    #[cfg(target_os = "macos")]
    if enabled() {
        use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy as Policy};
        let app = NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap());
        if app.activationPolicy() != Policy::Prohibited
            || app.isActive()
            || app.keyWindow().is_some()
            || app.windows().iter().any(|w| w.isVisible())
        {
            refuse("background window invariant failed");
        }
    }
}

pub fn show(window: &Window) {
    if !enabled() {
        window.set_visible(true);
    }
}
pub fn focus(window: &Window) {
    if !enabled() {
        window.focus_window();
    }
}
pub fn restore(window: &Window) {
    if !enabled() {
        window.set_minimized(false);
    }
}

pub fn check_step(verb: &str, rest: &str) {
    if !enabled() {
        return;
    }
    if matches!(
        verb,
        "foreground"
            | "background"
            | "nativewindow"
            | "nativedevtools"
            | "assertkeywindow"
            | "trafficpress"
            | "trafficfullscreen"
            | "trafficstate"
            | "pipforeground"
            | "fullscreen"
            | "minimize"
            | "dockattention"
            | "pickavatar"
            | "newwindow"
            | "menutray"
            | "appmenu"
    ) {
        refuse(&format!("{verb} {rest}"));
    }
}
