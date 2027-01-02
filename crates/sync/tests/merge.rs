//! Normal operations on two profiles with a shared disposable folder.
use nus_sync::{exchange, new_key, Carrier, Folder, Report, KEY_LEN};
use serde_json::{json, Value};
use std::{
    fs,
    time::{Duration, UNIX_EPOCH},
};

struct Setup {
    dir: tempfile::TempDir,
    folder: Folder,
    key: [u8; KEY_LEN],
}

impl Setup {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let folder = Folder {
            root: dir.path().join("carrier"),
        };
        Self {
            dir,
            folder,
            key: new_key(),
        }
    }
    fn path(&self, who: &str, rel: &str) -> std::path::PathBuf {
        self.dir.path().join(who).join(rel)
    }
    fn put(&self, who: &str, rel: &str, contents: &str, time: u64) {
        let p = self.path(who, rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, contents).unwrap();
        fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(1_750_000_000 + time))
            .unwrap();
    }
    fn run(&self, who: &str) -> Report {
        let r = exchange(
            &self.dir.path().join(who),
            who,
            &self.key,
            false,
            &[&self.folder],
        );
        assert!(r.errors.is_empty(), "{r:?}");
        r
    }
    fn value(&self, who: &str) -> Value {
        serde_json::from_slice(&fs::read(self.path(who, SETTINGS)).unwrap()).unwrap()
    }
}

const THEME: &str = "themes/night.theme";
const SETTINGS: &str = "settings.json";

#[test]
fn an_older_mercury_claim_beats_a_new_automatic_receipt_in_either_order() {
    let claim = r#"{"version":"0.0.3","claimed_at":1750000000}"#;
    let generated = r#"{"version":"0.0.4"}"#;
    let file = "mercury.json";
    for (first, second) in [("desk", "laptop"), ("laptop", "desk")] {
        let s = Setup::new();
        s.put("desk", file, claim, 1);
        s.put("laptop", file, generated, 50);
        for d in [first, second, first, "fresh"] {
            assert!(s.run(d).kept.is_empty());
        }
        for d in [first, second, "fresh"] {
            assert_eq!(fs::read_to_string(s.path(d, file)).unwrap(), claim);
            assert_eq!(s.run(d), Report::default());
        }
    }
}

#[test]
fn mixed_versions_keep_manual_claims_when_a_peer_publishes_an_ordinary_mtime() {
    let s = Setup::new();
    let file = "mercury.json";
    let claim = r#"{"version":"0.0.3","claimed_at":1750000000}"#;
    s.put("old", file, r#"{"version":"0.0.4"}"#, 50);
    s.run("old");
    let mut published = s.folder.manifests(&s.key).pop().unwrap();
    published.files.get_mut(file).unwrap().written = 1_750_000_050;
    s.folder.write_manifest(&s.key, &published).unwrap();

    s.put("desk", file, claim, 1);
    assert!(s.run("desk").pulled.is_empty());
    for d in ["fresh", "old", "desk"] {
        s.run(d);
        assert_eq!(fs::read_to_string(s.path(d, file)).unwrap(), claim);
        assert_eq!(s.run(d), Report::default());
    }
}

#[test]
fn deletion_beats_stale_copies_but_explicit_restore_propagates() {
    let s = Setup::new();
    s.put("desk", THEME, "night", 1);
    for d in ["desk", "laptop", "offline"] {
        s.run(d);
    }
    fs::remove_file(s.path("desk", THEME)).unwrap();
    for d in ["desk", "laptop", "new", "offline", "desk"] {
        s.run(d);
        assert!(!s.path(d, THEME).exists(), "theme resurrected on {d}");
    }
    assert_eq!(
        fs::read(s.path("laptop", "themes/night.theme.laptop.lost")).unwrap(),
        b"night"
    );
    assert_eq!(s.run("laptop"), Report::default());
    s.put("desk", THEME, "night", 1);
    for d in ["desk", "laptop", "new", "offline"] {
        s.run(d);
        assert_eq!(fs::read(s.path(d, THEME)).unwrap(), b"night");
    }
}

#[test]
fn a_missing_parent_does_not_announce_a_deletion() {
    let s = Setup::new();
    s.put("a", THEME, "night", 1);
    s.run("a");
    fs::rename(s.path("a", "themes"), s.path("a", "detached")).unwrap();
    let _ = exchange(&s.path("a", ""), "a", &s.key, false, &[&s.folder]);
    s.run("b");
    assert_eq!(fs::read(s.path("b", THEME)).unwrap(), b"night");
}

#[test]
fn an_edit_survives_a_concurrent_delete_even_with_an_older_clock() {
    let s = Setup::new();
    s.put("a", THEME, "night", 10);
    s.run("a");
    s.run("b");
    fs::remove_file(s.path("a", THEME)).unwrap();
    s.put("b", THEME, "midnight", 1);
    for d in ["a", "b", "a"] {
        s.run(d);
    }
    assert_eq!(fs::read(s.path("a", THEME)).unwrap(), b"midnight");
}

#[test]
fn nested_settings_merge_in_either_clock_order() {
    for (clock_a, clock_b) in [(3, 2), (2, 3), (2, 2)] {
        let s = Setup::new();
        s.put("a",SETTINGS,r#"{"behavior":{"theme":"paper","font":12,"remove":1,"sync_git":"mine","forge_git":true,"sync_snapshots":true}}"#,1);
        s.run("a");
        s.run("b");
        s.put("a",SETTINGS,r#"{"behavior":{"theme":"ink","font":12,"sync_git":"mine","forge_git":true,"sync_snapshots":true}}"#,clock_a);
        s.put("b",SETTINGS,r#"{"behavior":{"theme":"paper","font":15,"remove":1,"sync_git":"theirs","extra":null}}"#,clock_b);
        s.run("a");
        s.run("b");
        s.run("a");
        let shared = json!({"behavior":{"theme":"ink","font":15,"extra":null}});
        for d in ["a", "b"] {
            let bytes = s.folder.read(&s.key, d, SETTINGS).unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&bytes).unwrap(),
                shared,
                "{d}"
            );
            assert_eq!(s.run(d), Report::default());
        }
        assert_eq!(s.value("a")["behavior"]["sync_git"], "mine");
        assert_eq!(s.value("a")["behavior"]["forge_git"], true);
        assert_eq!(s.value("a")["behavior"]["sync_snapshots"], true);
        assert_eq!(s.value("b")["behavior"]["sync_git"], "theirs");
        assert!(s.value("b")["behavior"].get("forge_git").is_none());
    }
}

#[test]
fn same_field_conflict_keeps_the_losing_value() {
    let s = Setup::new();
    s.put("a", SETTINGS, r#"{"theme":"paper"}"#, 1);
    s.run("a");
    s.run("b");
    s.put("a", SETTINGS, r#"{"theme":"ink"}"#, 3);
    s.put("b", SETTINGS, r#"{"theme":"stone","size":15}"#, 2);
    for d in ["a", "b", "a"] {
        s.run(d);
    }
    assert_eq!(s.value("a"), json!({"theme":"ink","size":15}));
    assert_eq!(s.value("a"), s.value("b"));
    assert_eq!(
        fs::read(s.path("b", "settings.json.b.lost")).unwrap(),
        br#"{"theme":"stone","size":15}"#
    );
}

#[test]
fn device_only_content_switch_filters_both_directions() {
    let s = Setup::new();
    s.put(
        "a",
        SETTINGS,
        r#"{"behavior":{"sync_personal":true,"theme":"light"}}"#,
        1,
    );
    s.put("a", "rules.luau", "secret", 1);
    s.put("b", SETTINGS, r#"{"behavior":{"sync_personal":false}}"#, 0);
    s.put("b", "ports.json", "private", 1);
    s.run("a");
    s.run("b");
    s.run("a");
    assert!(!s.path("b", "rules.luau").exists());
    assert!(!s.path("a", "ports.json").exists());
    assert_eq!(s.value("b")["behavior"]["sync_personal"], false);
    assert_eq!(s.value("b")["behavior"]["theme"], "light");
    assert!(s
        .folder
        .manifests(&s.key)
        .iter()
        .all(|m| !m.files.contains_key("ports.json")));
}

#[test]
fn explicit_join_uses_verified_remote_preferences_once_and_keeps_device_settings() {
    let s = Setup::new();
    s.put(
        "a",
        SETTINGS,
        r#"{"behavior":{"theme":"night","sync_git":"a"}}"#,
        1,
    );
    s.put("a", "me.json", r#"{"name":"A"}"#, 1);
    s.put("a", "avatar.png", "face", 1);
    s.put("a", "rules.luau", "private", 1);
    s.run("a");

    s.put(
        "b",
        SETTINGS,
        r#"{"behavior":{"theme":"new","sync_git":"b","sync_personal":false}}"#,
        10,
    );
    s.put("b", "me.json", r#"{"name":"B"}"#, 10);
    s.put("b", "avatar.png", "other", 10);
    nus_sync::prefer_incoming(&s.path("b", ""), &s.key).unwrap();
    let r = s.run("b");
    assert_eq!(r.kept.len(), 3);
    assert_eq!(
        s.value("b"),
        json!({"behavior":{"theme":"night","sync_git":"b","sync_personal":false}})
    );
    assert!(!s.path("b", "rules.luau").exists());
    assert_eq!(
        fs::read(s.path("b", "me.json")).unwrap(),
        br#"{"name":"A"}"#
    );
    assert_eq!(fs::read(s.path("b", "avatar.png")).unwrap(), b"face");
    assert_eq!(
        fs::read(s.path("b", "avatar.png.b.lost")).unwrap(),
        b"other"
    );

    s.put("b", "me.json", r#"{"name":"New"}"#, 11);
    s.run("b");
    s.run("a");
    assert_eq!(
        fs::read(s.path("a", "me.json")).unwrap(),
        br#"{"name":"New"}"#
    );
}

#[test]
fn pending_join_never_publishes_to_empty_or_mismatched_profile() {
    let s = Setup::new();
    let b = s.path("b", "");
    s.put("b", SETTINGS, r#"{"theme":"local"}"#, 1);
    nus_sync::prefer_incoming(&b, &s.key).unwrap();
    let report = exchange(&b, "b", &s.key, false, &[&s.folder]);
    assert!(!report.errors.is_empty());
    assert!(s.folder.manifests(&s.key).is_empty());
    let wrong = new_key();
    let report = exchange(&b, "b", &wrong, false, &[&s.folder]);
    assert!(!report.errors.is_empty());
    assert!(s.folder.manifests(&wrong).is_empty());
    nus_sync::cancel_preference(&b).unwrap();
    assert_eq!(s.run("b").pushed, [SETTINGS]);
}

#[test]
fn partial_join_retries_only_the_missing_item() {
    let s = Setup::new();
    s.put("a", SETTINGS, r#"{"theme":"night"}"#, 1);
    s.put("a", "avatar.png", "normal", 1);
    s.run("a");
    s.put("b", SETTINGS, r#"{"theme":"morning"}"#, 10);
    s.put("b", "avatar.png", "old", 10);
    nus_sync::prefer_incoming(&s.path("b", ""), &s.key).unwrap();
    s.folder.write(&s.key, "a", "avatar.png", b"wrong").unwrap();
    let report = exchange(&s.path("b", ""), "b", &s.key, false, &[&s.folder]);
    assert!(!report.errors.is_empty());
    assert_eq!(s.value("b"), json!({"theme":"night"}));
    assert_eq!(fs::read(s.path("b", "avatar.png")).unwrap(), b"old");
    s.put("b", SETTINGS, r#"{"theme":"sun"}"#, 20);
    s.folder
        .write(&s.key, "a", "avatar.png", b"normal")
        .unwrap();
    s.run("b");
    assert_eq!(s.value("b"), json!({"theme":"sun"}));
    assert_eq!(fs::read(s.path("b", "avatar.png")).unwrap(), b"normal");
}

#[test]
fn personal_switch_excludes_sensitive_files_from_both_preview_and_exchange() {
    let s = Setup::new();
    let home = s.path("a", "");
    nus_vault::install_test_key(&home).unwrap();
    let library = "library/11111111111111111111111111111111.json";
    s.put("a", SETTINGS, r#"{"behavior":{"sync_personal":false}}"#, 1);
    for rel in [
        "ports.json",
        "rules.luau",
        "blocklist.txt",
        "sites.json",
        library,
    ] {
        s.put("a", rel, "private", 2);
    }
    for rel in ["memory.md", "notes/old.md"] {
        fs::create_dir_all(home.join(rel).parent().unwrap()).unwrap();
        nus_vault::write_at(&home, &home.join(rel), b"private").unwrap();
    }
    assert_eq!(nus_sync::files_to_sync(&home, false), [SETTINGS]);
    assert_eq!(nus_sync::local_manifest(&home, "a", false).files.len(), 1);
    assert_eq!(s.run("a").pushed, [SETTINGS]);
    assert_eq!(s.run("b").pulled.len(), 1);
    assert!(!s.path("b", library).exists());
    assert!(!s.path("b", "memory.md").exists());
    s.put(
        "a",
        SETTINGS,
        r#"{"behavior":{"sync_personal":"invalid"}}"#,
        4,
    );
    let err = exchange(&home, "a", &s.key, false, &[&s.folder]);
    assert!(!err.errors.is_empty());
    assert!(err.pushed.is_empty());
}

#[test]
fn assistant_models_travel_but_local_executables_and_permissions_stay_put() {
    let s = Setup::new();
    s.put("a",SETTINGS,r#"{"behavior":{"assistants":{"providers":[{"model":"paper","executable":"/desk/bin/tool","effort":2},{},{}]},"ask_ctx":["page"],"hands_hosts":["localhost"],"phone":true,"place":[1,2],"viewers":{"remote_images":true,"text_size":12}}}"#,1);
    s.put("b",SETTINGS,r#"{"behavior":{"assistants":{"providers":[{"model":"local","executable":"/laptop/tool"},{},{}]},"ask_ctx":[],"phone":false,"viewers":{"remote_images":false}}}"#,0);
    s.run("a");
    s.run("b");
    let shared = s.folder.read(&s.key, "a", SETTINGS).unwrap();
    let expected = json!({"behavior":{"assistants":{"providers":[{"model":"paper","effort":2},{},{}]},"viewers":{"text_size":12}}});
    assert_eq!(serde_json::from_slice::<Value>(&shared).unwrap(), expected);
    assert_eq!(s.folder.read(&s.key, "b", SETTINGS).unwrap(), shared);
    let saved = s.value("b");
    let local = &saved["behavior"];
    assert_eq!(local["ask_ctx"], json!([]));
    assert_eq!(local["phone"], false);
    assert_eq!(
        local["assistants"]["providers"][0]["executable"],
        "/laptop/tool"
    );
    assert_eq!(local["assistants"]["providers"][0]["model"], "paper");
    assert_eq!(local["assistants"]["providers"][0]["effort"], 2);
    assert_eq!(local["viewers"]["remote_images"], false);
    assert_eq!(local["viewers"]["text_size"], 12);
    assert_eq!(s.run("a"), Report::default());
}

/// Run the same ordinary desktop workflow against a folder and two independent
/// clones of a local bare Git repo. Do not consult a user's Git sign-in.
#[test]
fn two_same_name_devices_join_edit_reconnect_and_delete_over_folder_and_git() {
    use nus_sync::{enrollment::device_id, Git};
    for git in [false, true] {
        let s = Setup::new();
        let a = s.path("desk", "");
        let b = s.path("laptop", "");
        for p in [&a, &b] {
            fs::create_dir_all(p.join("sync")).unwrap();
            fs::write(p.join("sync/device"), "MacBook").unwrap();
        }
        let (desk, laptop) = (device_id(&a).unwrap(), device_id(&b).unwrap());
        assert_ne!(desk, laptop);
        let bare = s.dir.path().join("server.git");
        if git {
            assert!(std::process::Command::new("git")
                .args(["init", "--bare", "--quiet"])
                .arg(&bare)
                .status()
                .unwrap()
                .success());
        }
        let carrier = |home: &std::path::Path| -> Box<dyn Carrier> {
            if git {
                Box::new(Git::new(bare.to_str().unwrap(), &home.join("sync/git")))
            } else {
                Box::new(Folder {
                    root: s.folder.root.clone(),
                })
            }
        };
        let ca = carrier(&a);
        let cb = carrier(&b);
        let run = |home: &std::path::Path, id: &str, c: &dyn Carrier| {
            let r = exchange(home, id, &s.key, false, &[c]);
            assert!(r.errors.is_empty(), "{r:?}");
            r
        };
        s.put("desk", THEME, "midnight", 1);
        s.put(
            "desk",
            SETTINGS,
            r#"{"behavior":{"sync_personal":true,"sync_folder":"desk","theme":"ink","size":12}}"#,
            1,
        );
        let receipt = r#"{"version":"0.0.4"}"#;
        s.put("desk", "mercury.json", receipt, 1);
        s.put("desk", "rules.luau", "private", 1);
        s.put(
            "laptop",
            SETTINGS,
            r#"{"behavior":{"sync_personal":false,"sync_folder":"laptop","theme":"setup"}}"#,
            9,
        );
        s.put("laptop", "sites.json", "local", 9);
        run(&a, &desk, &*ca);
        nus_sync::prefer_incoming(&b, &s.key).unwrap();
        run(&b, &laptop, &*cb);
        assert_eq!(s.value("laptop")["behavior"]["theme"], "ink");
        assert_eq!(s.value("laptop")["behavior"]["sync_folder"], "laptop");
        assert_eq!(fs::read_to_string(b.join("mercury.json")).unwrap(), receipt);
        assert!(!b.join("rules.luau").exists());
        assert_eq!(fs::read(b.join(THEME)).unwrap(), b"midnight");

        // Both edit while disconnected. Then reconnect in either order.
        s.put(
            "desk",
            SETTINGS,
            r#"{"behavior":{"sync_personal":true,"sync_folder":"desk","theme":"dusk","size":12}}"#,
            10,
        );
        s.put("laptop",SETTINGS,r#"{"behavior":{"sync_personal":false,"sync_folder":"laptop","theme":"ink","size":16}}"#,11);
        s.put("laptop", THEME, "amended", 11);
        run(&a, &desk, &*ca);
        run(&b, &laptop, &*cb);
        run(&a, &desk, &*ca);
        assert_eq!(fs::read(a.join(THEME)).unwrap(), b"amended");
        assert!(!a.join("sites.json").exists());
        for who in ["desk", "laptop"] {
            let behavior = &s.value(who)["behavior"];
            assert_eq!(behavior["sync_folder"], who);
            assert_eq!(behavior["theme"], "dusk");
            assert_eq!(behavior["size"], 16);
        }

        // Reopen without relying on in-memory state.
        fs::remove_file(a.join(THEME)).unwrap();
        let ca = carrier(&a);
        run(&a, &device_id(&a).unwrap(), &*ca);
        let cb = carrier(&b);
        run(&b, &device_id(&b).unwrap(), &*cb);
        assert!(!b.join(THEME).exists());
        assert_eq!(
            fs::read(b.join(format!("{THEME}.{laptop}.lost"))).unwrap(),
            b"amended"
        );
        let records = cb.manifests(&s.key);
        assert_eq!(records.len(), 2);
        assert!(records.iter().all(|m| m.display_name() == "MacBook"));
        assert_eq!(run(&a, &desk, &*ca), Report::default());
        assert_eq!(run(&b, &laptop, &*cb), Report::default());
    }
}

#[test]
fn a_merge_retries_when_the_settings_blob_arrived_before_its_manifest() {
    let s = Setup::new();
    s.put("a", SETTINGS, r#"{"theme":"paper","font":12}"#, 1);
    s.run("a");
    s.run("b");
    let previous = s
        .folder
        .manifests(&s.key)
        .into_iter()
        .find(|m| m.device == "b")
        .unwrap();
    s.put("a", SETTINGS, r#"{"theme":"ink","font":12}"#, 2);
    s.put("b", SETTINGS, r#"{"theme":"paper","font":14}"#, 3);
    s.run("a");
    s.run("b");
    // Simulate delivery of the merged file before the new catalog.
    s.folder.write_manifest(&s.key, &previous).unwrap();
    s.put("b", SETTINGS, r#"{"theme":"ink","font":15}"#, 5);
    s.run("b");
    s.run("a");
    assert_eq!(s.value("a"), json!({"theme":"ink","font":15}));
    assert_eq!(s.value("b"), s.value("a"));
    assert_eq!(s.run("a"), Report::default());
}
