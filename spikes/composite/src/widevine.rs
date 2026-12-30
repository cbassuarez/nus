//! Protected content (Widevine), for streaming sites that need DRM.
//!
//! Chromium ships no CDM: its component updater installs one into the
//! profile, and on its own schedule the first check waits minutes after
//! launch, so a stream opened early finds nothing to play with. nus asks
//! for it as soon as the browser is up, and Settings · Browser shows where
//! it stands. Chromium's own settings pages do not exist in nus's
//! off-screen pages, so `chrome://settings` is answered with nus's.
//! A module being installed is not proof of provider compatibility: codecs,
//! the service's client requirements, and its DRM policy also apply. On
//! macOS our streaming-site route uses the system's WebKit instead.
//!
//! Chromium registers the Widevine component a moment after CEF starts,
//! off the UI thread. An update asked for before then fails with
//! INVALID_ARGUMENT (the updater does not know the id yet). nus asked once
//! at start, so every launch lost that race, and the module was never
//! refreshed after it was first installed. Now each refusal of that kind,
//! and each "retry later", asks again after a short, growing wait.
use cef::*;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

/// Chromium's component id for the Widevine CDM.
pub const ID: &str = "oimompecagnajdejgnnjijobebaeigek";

/// The last on-demand update's outcome, in words.
static LAST: Mutex<String> = Mutex::new(String::new());

/// Waits before asking again, in ms, by attempt: the component is
/// usually registered within a few seconds; a busy updater takes longer.
const RETRY_MS: [i64; 6] = [1_500, 4_000, 10_000, 30_000, 90_000, 300_000];

/// Attempts made this run, for the retry schedule and the log.
static ATTEMPTS: AtomicU32 = AtomicU32::new(0);

/// Whether this outcome is worth another try later in this run.
fn retryable(error: ComponentUpdateError) -> bool {
    error == ComponentUpdateError::INVALID_ARGUMENT || error == ComponentUpdateError::RETRY_LATER || error == ComponentUpdateError::UPDATE_IN_PROGRESS
}

fn words(error: ComponentUpdateError) -> &'static str {
    if error == ComponentUpdateError::NONE {
        ""
    } else if error == ComponentUpdateError::UPDATE_IN_PROGRESS {
        "already downloading"
    } else if error == ComponentUpdateError::RETRY_LATER {
        "the update service asked to retry later"
    } else if error == ComponentUpdateError::CRX_NOT_FOUND {
        "not offered for this system"
    } else if error == ComponentUpdateError::INVALID_ARGUMENT {
        "waiting for the browser to register it"
    } else {
        "could not be fetched"
    }
}

wrap_component_update_callback! {
    struct Done;

    impl ComponentUpdateCallback {
        fn on_complete(&self, _component_id: Option<&CefString>, error: ComponentUpdateError) {
            let attempt = ATTEMPTS.load(Ordering::Relaxed);
            tracing::info!("widevine: update finished ({}) after attempt {attempt}", error.get_raw());
            if let Ok(mut last) = LAST.lock() {
                *last = words(error).into();
            }
            if retryable(error) {
                if let Some(delay) = RETRY_MS.get(attempt.saturating_sub(1) as usize) {
                    let mut again = Again::new();
                    post_delayed_task(ThreadId::UI, Some(&mut again), *delay);
                }
            }
        }
    }
}

wrap_task! {
    struct Again;

    impl Task {
        fn execute(&self) {
            fetch();
        }
    }
}

/// Ask Chromium to install or refresh the CDM now. UI thread, after CEF is
/// up. A refusal because the component is not registered yet is retried.
pub fn fetch() {
    if crate::private::enabled() || !crate::browser_runtime::ready() {
        return;
    }
    ATTEMPTS.fetch_add(1, Ordering::Relaxed);
    let Some(updater) = component_updater_get() else { return };
    let mut done = Done::new();
    updater.update(Some(&ID.into()), ComponentUpdatePriority::FOREGROUND, Some(&mut done));
}

/// Where the CDM stands, for Settings · Browser.
pub fn status() -> String {
    if !crate::browser_runtime::ready() {
        return "starts with the first page".into();
    }
    let Some(updater) = component_updater_get() else { return "component updater unavailable".into() };
    let Some(cdm) = updater.component_by_id(Some(&ID.into())) else {
        // Registration lags CEF's start by a moment; after that, a build
        // that still does not know the id does not include Widevine.
        return if ATTEMPTS.load(Ordering::Relaxed) <= RETRY_MS.len() as u32 {
            "Widevine · starting".into()
        } else {
            "not part of this build of Chromium".into()
        };
    };
    let version = CefString::from(&cdm.version()).to_string();
    let state = cdm.state();
    let installed = [ComponentState::UPDATED, ComponentState::UP_TO_DATE, ComponentState::RUN].contains(&state);
    let words = if installed {
        format!("Widevine {version} · installed")
    } else if [ComponentState::DOWNLOADING, ComponentState::DECOMPRESSING, ComponentState::PATCHING, ComponentState::UPDATING].contains(&state) {
        "Widevine · downloading".into()
    } else if state == ComponentState::CHECKING {
        "Widevine · checking".into()
    } else if !version.is_empty() {
        format!("Widevine {version}")
    } else {
        "Widevine · not installed yet".into()
    };
    match LAST.lock().map(|l| l.clone()) {
        Ok(last) if !last.is_empty() && !installed => format!("{words} · {last}"),
        _ => words,
    }
}

/// `chrome://settings…` is Chromium's own UI, which nus's pages cannot show.
pub fn is_chrome_settings(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower == "chrome://settings" || lower.starts_with("chrome://settings/") || lower.starts_with("chrome://settings?")
}

#[cfg(test)]
mod tests {
    #[test]
    fn chrome_settings_pages_are_recognized() {
        assert!(super::is_chrome_settings("chrome://settings/content/protectedContent"));
        assert!(super::is_chrome_settings(" CHROME://SETTINGS "));
        assert!(!super::is_chrome_settings("chrome://version"));
        assert!(!super::is_chrome_settings("https://example.com/chrome://settings"));
    }
}
