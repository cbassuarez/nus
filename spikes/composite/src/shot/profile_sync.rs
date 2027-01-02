//! Drives the production setup, worker, credentials and destinations in a
//! disposable background profile. The picker and remote host are fixtures.
use super::App;
use crate::{
    me::{
        sync_panel::{Page, Tool},
        CardHit, Step,
    },
    syncui,
};
use nus_sync::{Carrier, Folder};
use std::fs;

// Public test material, scoped to each disposable background case.
const SETUP_KEY: [u8; 32] = *b"nus-fixture-not-a-secret-0000000";

impl App {
    pub(super) fn shot_sync(&mut self, command: &str) {
        assert!(crate::background_check::enabled());
        let root = std::env::current_dir().unwrap();
        let drive = root.join("Library/Mobile Documents/com~apple~CloudDocs");
        let folder = if drive.is_dir() {
            assert_eq!(std::env::var_os("HOME").as_deref(), Some(root.as_os_str()));
            drive.join("NUS Profile")
        } else {
            root.join("shared")
        };
        let repo = root.join("remote.git");
        let profile = root.join("profile");
        match command {
            "waiting-icloud" => {
                assert!(self.me_card.first && self.me_card.sync_page == Page::Words);
                assert!(!folder.exists() && syncui::key().is_none());
                assert!(syncui::pending_transfer().is_none() && self.me.is_none());
            }
            "setup-folder" => {
                assert!(self.me_card.first);
                assert_eq!(self.me_card.step, Some(Step::Folder));
                fs::create_dir(&folder).unwrap();
                self.me_card.seed(folder.display().to_string());
            }
            "deliver-profile" => {
                assert!(self.me_card.first);
                assert!(self.me.is_none() && syncui::key().is_none());
                let peer = root.join("sender");
                fs::create_dir(&peer).unwrap();
                fs::write(peer.join("me.json"),
                    br#"{"name":"Orion","face":"Initial","created":"2026-01-01"}"#).unwrap();
                let report = nus_sync::exchange(&peer, "sender", &SETUP_KEY, false,
                    &[&Folder { root: folder }]);
                assert!(report.errors.is_empty(), "{:?}", report.errors);
                assert!(report.pushed.iter().any(|path| path == "me.json"));
            }
            "delay-index" | "delay-payload" | "damaged-payload" => {
                // Only operate on the sender that this disposable case published.
                assert!(self.me_card.first && root.join("sender/me.json").is_file());
                let slot = fs::read_dir(&folder).unwrap().map(Result::unwrap)
                    .find(|item| item.path().join("manifest.enc").is_file()).unwrap().path();
                let index = slot.join("manifest.enc");
                let payload = fs::read_dir(&slot).unwrap().map(|e| e.unwrap().path())
                    .find(|p| *p != index && p.extension().is_some_and(|ext| ext == "enc")).unwrap();
                assert!(slot.is_dir() && !slot.is_symlink() && !payload.is_symlink());
                let held = root.join("delivery");
                fs::create_dir(&held).unwrap();
                let backup = held.join(slot.file_name().unwrap());
                fs::create_dir(&backup).unwrap();
                let file = if command == "delay-index" { index } else { payload };
                let saved = backup.join(file.file_name().unwrap());
                fs::rename(&file, &saved).unwrap();
                if command == "damaged-payload" {
                    let mut damaged = fs::read(saved).unwrap();
                    *damaged.last_mut().unwrap() ^= 1;
                    fs::write(file, damaged).unwrap();
                }
            }
            "resume-delivery" => {
                let held = root.join("delivery");
                let device = fs::read_dir(&held).unwrap().next().unwrap().unwrap();
                let item = fs::read_dir(device.path()).unwrap().next().unwrap().unwrap();
                fs::rename(item.path(), folder.join(device.file_name()).join(item.file_name())).unwrap();
                fs::remove_dir(device.path()).unwrap();
                fs::remove_dir(held).unwrap();
            }
            "block-device-id" => {
                assert!(self.me_card.first && self.me.is_none());
                fs::create_dir_all(profile.join("sync")).unwrap();
                fs::create_dir(profile.join("sync/device-id")).unwrap();
            }
            "unblock-device-id" => {
                assert!(self.me_card.first && self.me.is_none());
                fs::remove_dir(profile.join("sync/device-id")).unwrap();
            }
            "reopen-pending" => {
                assert!(self.me_card.first && self.me.is_none());
                assert_eq!(syncui::pending_transfer(), Some(true));
                assert!(self.sync.rx.is_none() && !profile.join("sync/last-transfer").exists());
                self.apply_prefs(crate::prefs::Prefs::load());
                self.open_first_walk();
                assert_eq!(self.me_card.sync_page, Page::Transfer);
            }
            "enter-words" => {
                assert!(self.me_card.first && self.me_card.sync_page == Page::Words);
                self.me_card.seed(nus_sync::paper_key(&SETUP_KEY));
            }
            "incoming-identity" => {
                assert!(self.me_card.first && self.me.is_none());
                assert_eq!(self.me_card.sync_page, Page::Review);
                assert!(self.sync.panel.access_description().contains("Profile · Orion"));
            }
            "no-commit" => {
                assert!(self.me_card.first);
                assert!(self.sync.rx.is_none() && syncui::pending_transfer().is_none());
                assert!(syncui::key().is_none() && !profile.join("sync/key").exists());
                assert!(self.behavior.sync_folder.is_empty() && self.behavior.sync_git.is_empty());
                assert_eq!(nus_sync::enrollment::inspect(&folder, &SETUP_KEY).unwrap(), 1);
                assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
            }
            "setup-receipt" => {
                assert!(self.me_card.first && self.me_card.sync_page == Page::Receipt);
                assert!(self.sync.rx.is_none() && syncui::pending_transfer().is_none());
                assert!(profile.join("sync/last-transfer").is_file());
                let joined = self.me_card.intent == crate::me::Intent::Join;
                assert_eq!(crate::me::device(), if joined { "Laptop" } else { "Studio" });
                let key = syncui::key().unwrap();
                if joined { assert!(key == SETUP_KEY); }
                let carrier = Folder { root: folder };
                assert_eq!(carrier.manifests(&key).len(), if joined { 2 } else { 1 });
                let id = nus_sync::enrollment::device_id(&profile).unwrap();
                let bytes = carrier.read(&key, &id, "me.json").expect("published identity");
                let received: crate::me::Me = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(received.name, "Orion");
            }
            "use-both" => {
                assert_eq!(self.me_card.sync_page, Page::Review);
                let visible = |target| self.me_card.hits.iter().any(|(_, hit)| *hit == target);
                let add = CardHit::Sync(Tool::Add);
                assert!(visible(add) && visible(CardHit::Sync(Tool::Replace)));
                assert!(!visible(CardHit::Next), "require an explicit Add or Replace");
                self.me_hit(add);
            }
            "start" => {
                let me = crate::me::Me {
                    name: "Orion".into(),
                    face: Default::default(),
                    created: "2026-01-01".into(),
                };
                assert!(self.save_profile(me));
                assert!(!self.behavior.sync_personal);
                self.behavior.sync_every_min = 0;
                self.save_prefs();
                self.open_settings_at(crate::settings::SEC_SYNC, None);
            }
            "folder" => {
                fs::create_dir(&folder).unwrap();
                self.open_me_card_at(Step::Folder);
                self.me_card.seed(folder.display().to_string());
                self.me_next_pub();
            }
            "git" => {
                assert!(std::process::Command::new("git")
                    .args(["init", "--bare", "--quiet"])
                    .arg(&repo)
                    .status()
                    .unwrap()
                    .success());
                self.sync_tool(Tool::Remote);
                self.me_card.seed(repo.display().to_string());
                self.me_next_pub();
            }
            "review" => {
                assert_eq!(self.me_card.sync_page, Page::Review);
                assert!(self.sync.rx.is_none());
                if !repo.exists() {
                    assert!(syncui::key().is_none());
                    assert_eq!(fs::read_dir(folder).unwrap().count(), 0);
                } else {
                    assert!(self.behavior.sync_git.is_empty());
                }
            }
            "published" => {
                let last = self.sync.last.as_ref().expect("completed exchange");
                assert!(
                    self.sync.rx.is_none() && last.1.errors.is_empty(),
                    "{:?}",
                    last.1.errors
                );
                let k = syncui::key().unwrap();
                let f = Folder {
                    root: folder.clone(),
                };
                assert_eq!(f.manifests(&k).len(), 1);
                let id = nus_sync::enrollment::device_id(&profile).unwrap();
                assert!(f.read(&k, &id, "me.json").is_some());
                if repo.exists() {
                    let g = nus_sync::Git::new(repo.to_str().unwrap(), &root.join("verification"));
                    g.before().unwrap();
                    assert_eq!(g.read(&k, &id, "me.json"), f.read(&k, &id, "me.json"));
                }
                self.close_me_card();
            }
            "pair" => {
                self.sync_tool(Tool::Offer);
                self.check_pairing_receiver();
            }
            "allow" => {
                assert_eq!(self.me_card.sync_page, Page::Offer);
                let hit = CardHit::Sync(Tool::Allow);
                assert!(self.me_card.hits.iter().any(|(_, h)| *h == hit));
                self.me_hit(hit);
            }
            "paired" => {
                assert_eq!(self.me_card.sync_page, Page::Message);
                self.close_me_card();
            }
            "devices" => self.sync_tool(Tool::Devices),
            "listed" => {
                assert_eq!(self.me_card.sync_page, Page::Message);
                assert!(self.sync.job.is_none());
                self.close_me_card();
            }
            "export" | "open-copy" | "restore-copy" | "restored" => {
                self.check_profile_backup(command)
            }
            "snapshot" => self.sync_tool(Tool::Snapshot),
            "snapshots" => {
                self.close_me_card();
                self.sync_tool(Tool::Snapshots);
            }
            "verify-copy" => {
                let copies = nus_sync::backup::snapshots(&profile).unwrap();
                assert_eq!(copies.len(), 1);
                assert!(
                    nus_sync::backup::preview_snapshot(&profile, &copies[0])
                        .unwrap()
                        .files
                        > 0
                );
                self.close_me_card();
            }
            "disconnect" => {
                self.open_me_card_at(Step::Sync);
                self.me_hit(CardHit::Way(0));
                self.me_next_pub();
                self.close_me_card();
                self.apply_prefs(crate::prefs::Prefs::load());
                assert!(!self.sync_ready());
                assert!(self.behavior.sync_folder.is_empty() && self.behavior.sync_git.is_empty());
                assert!(self.try_sync_now().is_err());
                self.sync_at_quit(std::time::Instant::now() + std::time::Duration::from_secs(8));
                assert!(self.sync.rx.is_none());
                assert!(syncui::key().is_some());
            }
            "join" => {
                syncui::forget_key().unwrap();
                let peer = root.join("peer");
                fs::create_dir_all(peer.join("themes")).unwrap();
                fs::write(peer.join("themes/received.theme"), "from peer").unwrap();
                let incoming = root.join("second");
                let k = nus_sync::new_key();
                let result = nus_sync::exchange(
                    &peer,
                    "peer",
                    &k,
                    false,
                    &[&Folder {
                        root: incoming.clone(),
                    }],
                );
                assert!(result.errors.is_empty());
                self.open_me_card_at(Step::Folder);
                self.me_card.seed(incoming.display().to_string());
                self.me_next_pub();
                self.sync_tool(Tool::Recover);
                self.me_card.seed(nus_sync::paper_key(&k));
                self.me_next_pub();
            }
            "joined" => {
                assert!(self.sync.rx.is_none());
                assert!(
                    self.sync.last.as_ref().unwrap().1.errors.is_empty(),
                    "{:?}",
                    self.sync.last
                );
                assert_eq!(
                    fs::read_to_string(profile.join("themes/received.theme")).unwrap(),
                    "from peer"
                );
            }
            "cli-wrong" => {
                self.close_me_card();
                syncui::forget_key().unwrap();
                let args = serde_json::json!({"key": nus_sync::paper_key(&nus_sync::new_key())});
                self.sync_remote("join", &args).unwrap().unwrap();
            }
            "cli-rejected" => {
                assert!(self
                    .sync_remote("job", &serde_json::json!({}))
                    .unwrap()
                    .is_err());
                assert!(syncui::key().is_none());
                assert!(self.sync.rx.is_none());
                let key = nus_sync::new_key();
                let other = root.join("third");
                let third = root.join("third-device");
                fs::create_dir_all(third.join("themes")).unwrap();
                fs::write(third.join("themes/cli.theme"), "via CLI").unwrap();
                let report = nus_sync::exchange(
                    &third,
                    "third",
                    &key,
                    false,
                    &[&Folder {
                        root: other.clone(),
                    }],
                );
                assert!(report.errors.is_empty());
                self.sync_destinations(Some(other.display().to_string()), Some(String::new()))
                    .unwrap();
                self.sync_remote(
                    "join",
                    &serde_json::json!({"key": nus_sync::paper_key(&key)}),
                )
                .unwrap()
                .unwrap();
            }
            "cli-complete" => {
                let job = self
                    .sync_remote("job", &serde_json::json!({}))
                    .unwrap()
                    .unwrap();
                assert_eq!(job["result"]["joined"], true);
            }
            "cli-received" => {
                assert!(self.sync.rx.is_none());
                assert_eq!(
                    fs::read_to_string(profile.join("themes/cli.theme")).unwrap(),
                    "via CLI"
                );
            }
            _ => panic!("Unknown sync fixture"),
        }
    }
}
