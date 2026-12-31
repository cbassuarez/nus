//! Run the Notes writer and sync carrier together without starting CEF.
#![cfg(test)]
#![allow(dead_code)]

#[path = "../../../spikes/composite/src/notes.rs"]
mod notes;
#[path = "../../../spikes/composite/src/notes_capture.rs"]
mod notes_capture;
#[path = "../../../spikes/composite/src/notes_format.rs"]
mod notes_format;
#[path = "../../../spikes/composite/src/notes_history.rs"]
mod notes_history;
#[path = "../../../spikes/composite/src/notes_import.rs"]
mod notes_import;
#[path = "../../../spikes/composite/src/notes_index.rs"]
mod notes_index;
#[path = "../../../spikes/composite/src/notes_model.rs"]
mod notes_model;
#[path = "../../../spikes/composite/src/notes_query.rs"]
mod notes_query;
#[path = "../../../spikes/composite/src/notes_session.rs"]
mod notes_session;
#[path = "../../../spikes/composite/src/notes_store.rs"]
mod notes_store;
#[path = "../../../spikes/composite/src/protected_state.rs"]
mod protected_state;
#[path = "../../../spikes/composite/src/secrets.rs"]
mod secrets;

// The app owns these two UI helpers. Test an ordinary, writable session
// and flatten shell labels without pulling in the terminal or window.
mod private {
    pub fn enabled() -> bool {
        false
    }
}
mod cutoff {
    pub fn oneline(cmd: &str) -> String {
        cmd.replace(['\r', '\n'], "").trim().to_owned()
    }
}

mod fixtures {
    use super::notes_session;
    use super::notes_store::{Home, WriteCap};
    use std::path::PathBuf;

    pub struct Device {
        pub profile: PathBuf,
        pub home: Home,
    }

    impl Device {
        fn new(profile: PathBuf) -> Self {
            // The feature alone does not provision a key. Do this before
            // opening a home so the OS credential store is never involved.
            nus_vault::install_test_key(&profile).unwrap();
            let home = Home::personal(&profile, Some(&WriteCap::test())).unwrap();
            Self { profile, home }
        }

        /// Select this profile before calling the thread-local session APIs.
        pub fn select(&self) {
            notes_session::set_profile(&self.profile);
        }
    }

    pub struct Pair {
        pub a: Device,
        pub b: Device,
        pub carrier: PathBuf,
        pub key: [u8; nus_sync::KEY_LEN],
        _dir: tempfile::TempDir,
    }

    impl Pair {
        pub fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let a = Device::new(root.join("a/profile"));
            let b = Device::new(root.join("b/profile"));
            // Profiles deliberately keep their verbatim canonical paths.
            // Git for Windows accepts an ordinary drive or UNC path.
            #[cfg(windows)]
            let root = crate::notes_store::windows_path(&root);
            let carrier = root.join("carrier");
            std::fs::create_dir(&carrier).unwrap();
            a.select();
            Self {
                a,
                b,
                carrier,
                key: nus_sync::new_key(),
                _dir: dir,
            }
        }
    }

    impl Drop for Pair {
        fn drop(&mut self) {
            for device in [&self.a, &self.b] {
                // Only remove our process-local test key. No OS credential
                // may have been created in either profile.
                if !std::thread::panicking() {
                    assert!(!device.profile.join(".vault-id").exists());
                    assert!(!device.profile.join(".vault-lock").exists());
                    nus_vault::remove_test_key(&device.profile).unwrap();
                }
            }
        }
    }

    #[test]
    fn isolated_personal_homes_and_empty_carrier() {
        let pair = Pair::new();
        assert_ne!(pair.a.home.id, pair.b.home.id);
        assert!(pair.carrier.read_dir().unwrap().next().is_none());
        for device in [&pair.a, &pair.b] {
            device.select();
            let home = notes_session::personal_home(None).unwrap();
            assert_eq!(home.id, device.home.id);
            assert!(home.list().unwrap().is_empty());
        }
    }
}

mod crash;
mod gates;
mod git;
mod history;
#[cfg(any(target_os = "macos", windows))]
mod keychain;
mod storage;
