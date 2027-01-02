//! Chromium's page defaults. The Page domain changes Blink's generic
//! families and base sizes, leaving explicit CSS and profile prefs alone.
use crate::app::{App, Pane};
use crate::browser::{BrowserTab, SharedRef};
use cef::{
    Browser, CefString, ImplBrowser, ImplBrowserHost, ImplPreferenceManager, ImplValue, ValueType,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WebFonts {
    /// Standard, serif, sans-serif, monospace. Empty follows the browser.
    pub families: [String; 4],
    pub size: u8,
    pub fixed_size: u8,
}

impl Default for WebFonts {
    fn default() -> Self {
        Self {
            families: Default::default(),
            size: 16,
            fixed_size: 13,
        }
    }
}

impl WebFonts {
    pub fn normalize(&mut self) {
        self.size = self.size.clamp(9, 32);
        self.fixed_size = self.fixed_size.clamp(9, 32);
        for name in &mut self.families {
            if name.trim() != name.as_str() {
                *name = name.trim().into();
            }
        }
    }

    // Profile files are private to the native renderer. Resolve a local
    // copy so moving a profile to another machine keeps its saved choices.
    fn resolve(&mut self, installed: &[(String, bool)]) {
        for (role, name) in self.families.iter_mut().enumerate() {
            if name.is_empty() {
                continue;
            }
            *name = installed
                .iter()
                .find(|(family, mono)| {
                    (role != 3 || *mono)
                        && !family.starts_with(['.', '@'])
                        && family.eq_ignore_ascii_case(name)
                })
                .map(|(family, _)| family.clone())
                .unwrap_or_default();
        }
    }
}

// CEF's UI thread owns both the settings and the browser callbacks. Share
// only the choices. Sleeping tabs acquire them on wake, with no retained
// reference to a browser, request context, or page.
thread_local! {
    static CURRENT: RefCell<Option<Rc<WebFonts>>> = const { RefCell::new(None) };
}

impl App {
    pub(crate) fn apply_web_fonts(&mut self) {
        let mut next = self.behavior.typography.web.clone();
        next.normalize();
        let previous = CURRENT.with_borrow(Clone::clone);
        if next.families.iter().any(|name| !name.is_empty())
            && previous
                .as_ref()
                .is_none_or(|old| old.families != next.families)
        {
            next.resolve(&self.fonts.installed_families());
        }
        let next = (next != WebFonts::default()).then(|| Rc::new(next));
        // Sibling windows share CURRENT but each owns a different set of tabs.
        CURRENT.set(next);
        let panes = self
            .tabs
            .iter()
            .flat_map(|tab| {
                std::iter::once(&tab.left)
                    .chain(&tab.right)
                    .chain(&tab.held_right)
            })
            .chain(self.anchor.as_ref().and_then(|a| a.parked.as_ref()));
        for pane in panes {
            if let Pane::Web(page) = pane {
                attach(&page.tab);
            }
        }
        if let Some(little) = &self.little {
            attach(&little.pane.tab);
        }
    }
}

pub(crate) fn attach(tab: &BrowserTab) {
    if let Some(browser) = &tab.browser {
        sync(browser, &tab.shared, None);
    }
}

fn web_document(url: &str) -> bool {
    match url.split_once(':').map(|(scheme, _)| scheme) {
        Some("http" | "https" | "data" | "blob") => true,
        Some("file") => url::Url::parse(url)
            .ok()
            .and_then(|url| url.to_file_path().ok())
            .is_some_and(|path| crate::file_viewer::Kind::of(&path).is_none()),
        _ => false,
    }
}

/// Check the new document on main-frame commit. Blink restores Page
/// overrides on renderer swaps. Switching to a nus page gives them back.
pub(crate) fn sync(browser: &Browser, shared: &SharedRef, committed: Option<&str>) {
    let requested = CURRENT.with_borrow(Clone::clone);
    let mut page = shared.borrow_mut();
    if requested.is_none() && page.web_fonts.is_none() {
        return;
    }
    let url = committed.unwrap_or(&page.url);
    let next = requested.filter(|_| {
        page.native.is_none()
            && page.native_ask.is_none()
            && page.interstitial.is_none()
            && web_document(url)
    });
    if next == page.web_fonts {
        return;
    }
    let previous = std::mem::replace(&mut page.web_fonts, next.clone());
    drop(page);

    let defaults = WebFonts::default();
    let old = previous.as_deref().unwrap_or(&defaults);
    let new = next.as_deref().unwrap_or(&defaults);
    // InspectorPageAgent accepts setFontFamilies only once per Page
    // session. Disabling that domain restores Blink's original families
    // and sizes. Keep the CDP connection, loaded document, Runtime
    // bindings and new-document scripts, then send the full selection.
    let replace = old.families != new.families && old.families.iter().any(|s| !s.is_empty());
    if replace || next.is_none() {
        BrowserTab::devtools_on(Some(browser), shared, "Page.disable", json!({}));
        BrowserTab::devtools_on(Some(browser), shared, "Page.enable", json!({}));
        if next.is_none() {
            return;
        }
    }
    // Once the last family is cleared, leave the new session's one
    // family call available for the next edit, even with a custom size.
    let baseline = if replace && new.families.iter().all(String::is_empty) {
        &defaults
    } else {
        old
    };
    for (method, params) in changes(baseline, new, replace, |key| preference(browser, key)) {
        BrowserTab::devtools_on(Some(browser), shared, method, params);
    }
}

// Read only on clearing a field. Each container may have its own defaults.
fn preference(browser: &Browser, key: &str) -> Option<Value> {
    let context = browser.host()?.request_context()?;
    let name = CefString::from(key);
    if context.has_preference(Some(&name)) == 0 {
        return None;
    }
    let pref = context.preference(Some(&name))?;
    match pref.get_type() {
        ValueType::STRING => Some(json!(CefString::from(&pref.string()).to_string())),
        ValueType::INT => Some(json!(pref.int())),
        _ => None,
    }
}

const FAMILIES: [(&str, &str); 4] = [
    ("standard", "webkit.webprefs.fonts.standard.Zyyy"),
    ("serif", "webkit.webprefs.fonts.serif.Zyyy"),
    ("sansSerif", "webkit.webprefs.fonts.sansserif.Zyyy"),
    ("fixed", "webkit.webprefs.fonts.fixed.Zyyy"),
];

// When a context doesn't expose its common-script preferences, fall back
// to Chromium's platform defaults. An empty family isn't a CDP reset.
#[cfg(target_os = "macos")]
pub(crate) const BASE: [&str; 4] = ["Times", "Times", "Helvetica", "Menlo"];
#[cfg(target_os = "windows")]
pub(crate) const BASE: [&str; 4] = ["Times New Roman", "Times New Roman", "Arial", "Consolas"];
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) const BASE: [&str; 4] = ["Times New Roman", "Times New Roman", "Arial", "Monospace"];

fn changes(
    old: &WebFonts,
    new: &WebFonts,
    full_selection: bool,
    mut preference: impl FnMut(&str) -> Option<Value>,
) -> Vec<(&'static str, Value)> {
    let mut commands = Vec::new();
    let mut families = json!({});
    for (i, (field, key)) in FAMILIES.into_iter().enumerate() {
        if old.families[i] == new.families[i] && !full_selection {
            continue;
        }
        if !new.families[i].is_empty() {
            families[field] = json!(new.families[i]);
        } else if !old.families[i].is_empty() {
            families[field] = preference(key)
                .filter(|v| v.as_str().is_some_and(|name| !name.is_empty()))
                .unwrap_or_else(|| json!(BASE[i]));
        }
    }
    if families != json!({}) {
        commands.push(("Page.setFontFamilies", json!({ "fontFamilies": families })));
    }
    let defaults = WebFonts::default();
    let mut sizes = json!({});
    for (field, key, before, after, default) in [
        (
            "standard",
            "webkit.webprefs.default_font_size",
            old.size,
            new.size,
            defaults.size,
        ),
        (
            "fixed",
            "webkit.webprefs.default_fixed_font_size",
            old.fixed_size,
            new.fixed_size,
            defaults.fixed_size,
        ),
    ] {
        if before == after && !full_selection {
            continue;
        }
        if after != default {
            sizes[field] = json!(after);
        } else if before != default {
            sizes[field] = preference(key)
                .filter(|v| v.as_u64().is_some_and(|size| size > 0))
                .unwrap_or_else(|| json!(default));
        }
    }
    if sizes != json!({}) {
        commands.push(("Page.setFontSizes", json!({ "fontSizes": sizes })));
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configured() -> WebFonts {
        WebFonts {
            families: ["Georgia", "Palatino", "Arial", "Courier New"].map(String::from),
            size: 21,
            fixed_size: 18,
        }
    }

    #[test]
    fn defaults_never_override_chromium() {
        let default: WebFonts = serde_json::from_str("{}").unwrap();
        assert_eq!((default.size, default.fixed_size), (16, 13));
        for navigation in [true, false] {
            assert!(changes(&default, &default, navigation, |_| panic!(
                "unexpected pref read"
            ))
            .is_empty());
        }
    }

    #[test]
    fn resolve_only_installed_families_and_keep_fixed_width() {
        let mut web: WebFonts = serde_json::from_value(json!({
            "families": ["  GEORGIA ", "Profile only", ".Hidden", "Georgia"],
            "size": 0, "fixed_size": 99,
        }))
        .unwrap();
        web.normalize();
        assert_eq!((web.size, web.fixed_size), (9, 32));
        let installed = [
            ("Georgia".into(), false),
            (".Hidden".into(), false),
            ("Courier".into(), true),
        ];
        web.resolve(&installed);
        assert_eq!(web.families, ["Georgia", "", "", ""]);
        web.families[3] = "Courier".into();
        web.resolve(&installed);
        assert_eq!(web.families[3], "Courier");
    }

    #[test]
    fn new_and_renavigated_documents_receive_native_page_defaults() {
        let web = configured();
        let initial = changes(&WebFonts::default(), &web, false, |_| None);
        assert_eq!(
            initial,
            [
                (
                    "Page.setFontFamilies",
                    json!({"fontFamilies": {
                        "standard":"Georgia", "serif":"Palatino", "sansSerif":"Arial", "fixed":"Courier New"
                    }})
                ),
                (
                    "Page.setFontSizes",
                    json!({"fontSizes":{"standard":21,"fixed":18}})
                )
            ]
        );
        assert_eq!(changes(&web, &web, true, |_| None), initial);
        assert!(changes(&web, &web, false, |_| None).is_empty());
    }

    #[test]
    fn clearing_selected_fields_restores_current_container_preferences() {
        let old = configured();
        let mut next = old.clone();
        next.families[2].clear();
        next.size = 16;
        assert_eq!(
            changes(&old, &next, false, |key| match key {
                "webkit.webprefs.fonts.sansserif.Zyyy" => Some(json!("Verdana")),
                "webkit.webprefs.default_font_size" => Some(json!(17)),
                _ => panic!("unexpected preference {key}"),
            }),
            [
                (
                    "Page.setFontFamilies",
                    json!({"fontFamilies":{"sansSerif":"Verdana"}})
                ),
                ("Page.setFontSizes", json!({"fontSizes":{"standard":17}})),
            ]
        );
    }

    #[test]
    fn reset_without_context_has_a_concrete_fallback() {
        let commands = changes(&configured(), &WebFonts::default(), false, |_| None);
        assert_eq!(commands[0].1["fontFamilies"]["standard"], BASE[0]);
        assert_eq!(commands[0].1["fontFamilies"]["fixed"], BASE[3]);
        assert_eq!(
            commands[1].1,
            json!({"fontSizes":{"standard":16,"fixed":13}})
        );
    }

    #[test]
    fn skip_browser_and_nus_documents() {
        let html = url::Url::from_file_path(std::env::temp_dir().join("test.html")).unwrap();
        let markdown = url::Url::from_file_path(std::env::temp_dir().join("doc.md")).unwrap();
        for url in [
            "https://example.test",
            "data:text/html,<p>sample",
            html.as_str(),
        ] {
            assert!(web_document(url), "{url}");
        }
        for url in [
            "about:blank",
            "chrome-error://chromewebdata/",
            "devtools://devtools/",
            "nus://help",
            markdown.as_str(),
        ] {
            assert!(!web_document(url), "{url}");
        }
    }
}
