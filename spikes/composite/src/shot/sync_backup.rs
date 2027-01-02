//! Drive the real backup worker and simulate only the system file pickers.
//! Keep the disposable backup words off disk, out of logs and screenshots.
use super::*;
use std::sync::Mutex;

impl App {
    pub(crate) fn check_profile_backup(&mut self, command: &str) {
        assert!(crate::background_check::enabled());
        static BACKUP: Mutex<Option<Key>> = Mutex::new(None);
        let dir = std::env::current_dir().unwrap();
        let file = dir.join("test.nusbackup");
        let restored = dir.join("Recovered NUS/profile");
        match command {
            "export" => {
                self.sync_tool(Tool::Export);
                assert!(self.sync.panel.key.is_some() && self.sync.panel.key != syncui::key());
                *BACKUP.lock().unwrap() = self.sync.panel.key;
                self.picked_sync_file(Choose::Save, file).unwrap();
            }
            "open-copy" => {
                assert!(file.is_file());
                assert!(self.sync.panel.heading == "Backup verified");
                self.close_me_card();
                self.standalone(Page::Import);
                self.picked_sync_file(Choose::File, file).unwrap();
                let k = BACKUP.lock().unwrap().take().unwrap();
                self.me_card.seed(nus_sync::paper_key(&k));
                self.submit_sync().unwrap();
            }
            "restore-copy" => {
                assert_eq!(self.me_card.sync_page, Page::Restore);
                assert!(self.me_card.input.is_empty());
                assert!(!restored.exists());
                std::fs::write(dir.join("profile/after-export"), "active").unwrap();
                self.picked_sync_file(Choose::Destination, dir).unwrap();
            }
            "restored" => {
                assert!(self.sync.panel.heading == "Recovered as a copy");
                assert_eq!(
                    std::fs::read_to_string(dir.join("profile/after-export")).unwrap(),
                    "active"
                );
                assert_eq!(
                    std::fs::read(dir.join("profile/me.json")).unwrap(),
                    std::fs::read(restored.join("me.json")).unwrap()
                );
                assert!(!restored.join("sync/key").exists());
                assert!(self.sync_ready());
                self.close_me_card();
            }
            _ => panic!("unknown recovery step"),
        }
    }
}
