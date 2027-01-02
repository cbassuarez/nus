//! A remote sibling published to the disposable runner's isolated folder.
use super::App;
use crate::{notes_model as model, notes_session as session};

impl App {
    pub(super) fn shot_note_fork(&mut self) {
        assert!(crate::background_check::enabled());
        let home = session::personal_home(None).unwrap();
        let note = home.list().unwrap().pop().unwrap();
        let id = note.key.note_id;
        let mut sibling = note.doc.unwrap();
        assert!(sibling.revision() > 1);
        sibling.body = "Observatory journal\nClear skies at noon on the other device.".into();
        let raw = sibling.to_bytes();
        let hash = model::sha256(&raw);
        let key = nus_sync::new_key();
        assert!(crate::syncui::key().is_none());
        crate::syncui::write_key(&nus_sync::encode_key(&key)).unwrap();
        let root = std::env::current_dir().unwrap().join("test-carrier");
        let store = nus_sync::notes::Store::new(&root, &key);
        // The remote branch shares the earlier revisions, but not our tip.
        // A Notes-only destination must be readable without the local archive.
        let history = crate::notes_history::history(&home, &id).unwrap();
        for version in &history.versions {
            if version.hash != history.current {
                let bytes = home.archived(&id, &version.hash).unwrap();
                store.write(&id, &version.hash, &bytes).unwrap();
            }
        }
        store.write(&id, &hash, &raw).unwrap();
        let catalog = serde_json::json!({"version":1,"homes":[model::new_id().unwrap()],
            "notes":{(id):{"tips":[hash],"boundaries":[]}}});
        store
            .write_catalog(
                &model::new_id().unwrap(),
                &serde_json::to_vec(&catalog).unwrap(),
            )
            .unwrap();
        self.behavior.sync_every_min = 0;
        self.sync_destinations(Some(root.to_string_lossy().into_owned()), None).unwrap();
        self.apply_setting(crate::settings::Hit::SyncNotes(true), 0.);
    }

    pub(super) fn shot_note_rotate(&mut self, finish: bool) {
        assert!(crate::background_check::enabled());
        let root = std::env::current_dir().unwrap().join("test-carrier");
        assert_eq!(self.behavior.sync_folder, root.to_string_lossy());
        assert!(self.behavior.sync_git.is_empty());
        let empty = serde_json::json!({});
        if !finish {
            let job = self.sync_remote("rotate", &empty).unwrap().unwrap();
            assert_eq!(job["job"], "rotate");
            return;
        }
        let done = self.sync_remote("job", &empty).unwrap().unwrap();
        assert_eq!(done["done"], "rotate");
        assert!(done["result"]["unfinished"].as_array().unwrap().is_empty());
        let key = crate::syncui::key().unwrap();
        assert!(crate::syncui::notes_enabled());
        let store = nus_sync::notes::Store::new(&root, &key);
        let home = session::personal_home(None).unwrap();
        let id = home.list().unwrap().pop().unwrap().key.note_id;
        let h = crate::notes_history::history(&home, &id).unwrap();
        assert_eq!(h.versions.len(), 7);
        for v in h.versions {
            let copy = store.read(&id, &v.hash).unwrap().unwrap();
            assert_eq!(model::sha256(&copy), v.hash);
        }
    }

    pub(super) fn shot_note_verify(&self, mode: &str) {
        let home = session::personal_home(None).unwrap();
        let note = home.list().unwrap().pop().unwrap();
        let h = crate::notes_history::history(&home, &note.key.note_id).unwrap();
        let doc = note.doc.unwrap();
        assert_eq!(session::document(&note.key).unwrap().body, doc.body);
        match mode {
            "restored" => {
                assert!(
                    doc.body.contains("Cloud cover at dawn")
                        && !doc.body.contains("Cleared by noon")
                );
                assert_eq!(h.versions.len(), 5);
            }
            "fork" => {
                assert!(self.sync.rx.is_none());
                assert!(self.sync.last.as_ref().unwrap().1.errors.is_empty());
                assert_eq!(self.notes_side.conflicts, 1);
                assert_eq!(h.forks.len(), 1);
                assert_eq!(h.versions.len(), 6);
            }
            "resolved" => {
                assert!(doc.body.contains("on the other device"));
                assert_eq!(h.versions.len(), 7);
                assert_eq!(self.notes_side.conflicts, 0);
                assert!(h.forks.is_empty());
                assert_eq!(
                    doc.meta["nus"]["merged_sha256"].as_array().unwrap().len(),
                    1
                );
            }
            "rotated" => {
                assert!(self.sync.rx.is_none());
                assert!(self.sync.last.as_ref().unwrap().1.errors.is_empty());
                assert_eq!(h.versions.len(), 7);
                assert!(h.forks.is_empty());
                assert_eq!(self.notes_side.conflicts, 0);
            }
            _ => panic!("unknown history check"),
        }
    }
}
