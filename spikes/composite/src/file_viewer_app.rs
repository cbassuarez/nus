use crate::{
    app::{App, Pane},
    file_viewer::{document_style, Config, Kind},
};

#[derive(Debug, PartialEq)]
enum ViewerUpdate {
    None,
    Restyle(String),
    Reload,
}

/// Contents, line and row links move within an existing document. Reopening
/// that file from Files should focus the same pane and keep the reader's place.
fn same_document(current: &str, file_url: &str) -> bool {
    current.split_once('#').map_or(current, |(base, _)| base) == file_url
}

fn viewer_update(kind: Kind, before: &Config, after: &Config) -> ViewerUpdate {
    let (old, new) = (&before.prefs, &after.prefs);
    if old.allows(kind) != new.allows(kind) {
        return ViewerUpdate::Reload;
    }
    if !new.allows(kind) {
        return ViewerUpdate::None;
    }
    // Only content and image-policy changes require another file read.
    let content_changed = match kind {
        Kind::Markdown => {
            old.contents != new.contents
                || old.local_images != new.local_images
                || old.remote_images != new.remote_images
        }
        Kind::Csv => old.csv_header != new.csv_header,
        Kind::Text | Kind::Json => false,
    };
    if content_changed {
        return ViewerUpdate::Reload;
    }
    let css = document_style(after);
    if css == document_style(before) {
        ViewerUpdate::None
    } else {
        ViewerUpdate::Restyle(css)
    }
}

impl App {
    pub(crate) fn viewer_config(&self) -> Config {
        Config {
            prefs: self.behavior.viewers.clone(),
            paper: self.paper(),
            ink: self.theme.ink,
            accent: self.surface.signal,
        }
    }
    pub(crate) fn sync_viewer_preferences(&mut self, rescan: bool) {
        let config = self.viewer_config();
        if !rescan && self.viewer_config_seen.as_ref() == Some(&config) {
            return;
        }
        self.viewer_config_seen = Some(config.clone());
        for tab in &self.tabs {
            for pane in std::iter::once(&tab.left).chain(tab.right.as_ref()) {
                if let Pane::Web(w) = pane {
                    let s = w.tab.shared.borrow();
                    let kind = url::Url::parse(&s.url)
                        .ok()
                        .and_then(|u| u.to_file_path().ok())
                        .and_then(|p| Kind::of(&p));
                    let update = {
                        let Ok(mut current) = s.viewer.write() else { continue };
                        if *current == config {
                            continue;
                        }
                        let action = kind.map_or(ViewerUpdate::None, |k| viewer_update(k, &current, &config));
                        *current = config.clone();
                        action
                    };
                    drop(s);
                    match update {
                        ViewerUpdate::None => {}
                        ViewerUpdate::Reload => w.tab.reload(),
                        ViewerUpdate::Restyle(css) => {
                            // Preserve the scroll position and expanded JSON/Markdown sections.
                            let css = serde_json::to_string(&css).unwrap();
                            w.tab.eval(&format!("(()=>{{const s=document.getElementById('nus-document-style');if(s)s.textContent={css}}})()"));
                        }
                    }
                }
            }
        }
    }
    /// File-tree viewing is distinct from the explicit Edit command.
    pub(crate) fn open_document(&mut self, path: &std::path::Path, split: bool) -> bool {
        if crate::private::enabled() {
            return false;
        }
        if crate::protected_state::is_private_path(path){self.open_file(path,split);return true;}
        if !Kind::of(path).is_some_and(|k| self.behavior.viewers.allows(k)) {
            return false;
        }
        let Ok(path) = path.canonicalize() else {
            return false;
        };
        let Ok(url) = url::Url::from_file_path(path) else {
            return false;
        };
        let existing = self.tabs.iter().enumerate().find_map(|(i, t)| {
            [(false, Some(&t.left)), (true, t.right.as_ref())]
                .into_iter()
                .find_map(|(right, p)| {
                    matches!(p,Some(Pane::Web(w)) if same_document(&w.tab.shared.borrow().url, url.as_str()))
                        .then_some((i, right))
                })
        });
        if let Some((i, right)) = existing {
            self.tabs[i].focus_right = right;
            self.activate(i);
            return true;
        }
        if split
            && self
                .tabs
                .get(self.active)
                .is_some_and(|t| t.right.is_none())
        {
            if let Some(w) = self.new_web_pane(url.as_str()) {
                let t = &mut self.tabs[self.active];
                t.right = Some(Pane::Web(w));
                t.focus_right = true;
                self.layout();
                self.dirty = true;
                return true;
            }
        } else {
            self.open_url(url.as_str(), true);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_viewer::Setting;

    #[test]
    fn file_tree_finds_an_open_document_after_a_fragment_jump() {
        let file = "file:///tmp/price%23list.csv";
        assert!(same_document(file, file));
        assert!(same_document(&format!("{file}#R12"), file));
        assert!(!same_document("file:///tmp/price#list.csv", file));
        assert!(!same_document("file:///tmp/another.csv#R12", file));
    }

    #[test]
    fn only_affected_formats_reload() {
        let original = Config::default();
        for (setting, affected) in [
            (Setting::Format(Kind::Json, false), Kind::Json),
            (Setting::CsvHeader(false), Kind::Csv),
            (Setting::RemoteImages(true), Kind::Markdown),
            (Setting::LocalImages(false), Kind::Markdown),
            (Setting::Contents(false), Kind::Markdown),
        ] {
            let mut next = original.clone();
            next.prefs.set(setting);
            for kind in Kind::ALL {
                let expected = if kind == affected { ViewerUpdate::Reload } else { ViewerUpdate::None };
                assert_eq!(viewer_update(kind, &original, &next), expected);
                assert_eq!(viewer_update(kind, &next, &original), expected);
            }
        }
    }

    #[test]
    fn reading_changes_restyle_open_documents_and_leave_source_alone() {
        let mut before = Config::default();
        before.prefs.set(Setting::Format(Kind::Json, false));
        let mut after = before.clone();
        after.prefs.set(Setting::Size(24));
        assert_eq!(viewer_update(Kind::Json, &before, &after), ViewerUpdate::None);
        assert_eq!(viewer_update(Kind::Text, &before, &before), ViewerUpdate::None);
        assert_eq!(viewer_update(Kind::Text, &before, &after), ViewerUpdate::Restyle(document_style(&after)));
        after.prefs.set(Setting::Enabled(false));
        assert_eq!(viewer_update(Kind::Text, &before, &after), ViewerUpdate::Reload);
        assert_eq!(viewer_update(Kind::Json, &before, &after), ViewerUpdate::None);
    }
}
