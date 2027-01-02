use super::*;
use crate::{
    notes_capture::{self, Origin},
    notes_index::Index,
    notes_store::{faults, WriteCap},
};

fn create(d: &Device) -> String {
    let id = model::new_id().unwrap();
    let mut doc = Document::new(&id, "Research", true, 1700000000);
    doc.meta
        .insert("extension".into(), serde_json::json!({"order":[3,2,1]}));
    let draft = notes_capture::draft(
        Origin::Page {
            url: "https://example.org/book".into(),
            title: "A source".into(),
            quote: "inkproof αβγ".into(),
            container: "PERSONAL".into(),
        },
        1700000000,
    )
    .unwrap();
    doc.push_source(draft.source);
    doc.body.push_str(&draft.markdown);
    d.home.create(&WriteCap::test(), doc).unwrap();
    id
}

fn current(d: &Device, id: &str) -> Vec<u8> {
    d.home.read_file(&d.home.head_path(id, "")).unwrap()
}

fn edit(d: &Device, id: &str, text: &str) {
    let path = d.home.head_path(id, "");
    let mut snap = d.home.open(&path).unwrap();
    snap.doc.body.push_str(text);
    snap.doc.set_title(text);
    snap.doc.set_tags(&["draft".into(), "résumé".into()]);
    d.home
        .commit(&WriteCap::test(), &path, &snap.base, snap.doc)
        .unwrap();
}

fn deleted(d: &Device, id: &str, trash: bool) {
    let snap = d.home.open(&d.home.head_path(id, "")).unwrap();
    if trash {
        d.home
            .trash(&WriteCap::test(), &snap.path, &snap.base)
            .unwrap();
    } else {
        d.home
            .restore(&WriteCap::test(), &snap.path, &snap.base)
            .unwrap();
    }
}

fn assert_archived(d: &Device, id: &str, versions: &[Vec<u8>]) {
    for (i, bytes) in versions.iter().enumerate() {
        let path = d
            .home
            .root
            .join(".state/committed-v1")
            .join(id)
            .join(sha256(bytes));
        assert!(fs::read(&path).unwrap().starts_with(b"NUSENC01"));
        assert_eq!(d.home.archived(id, &sha256(bytes)).unwrap(), *bytes);
        let doc = Document::parse(bytes).unwrap();
        assert_eq!(doc.revision(), (i + 1) as u64);
        assert_eq!(doc.sources()[0].verified(), Some(true));
        assert_eq!(doc.meta["extension"]["order"][1], 2);
        if i > 0 {
            assert_eq!(doc.meta["nus"]["previous_sha256"], sha256(&versions[i - 1]));
        }
    }
}

fn assert_sealed(path: &Path) {
    if path.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            assert_sealed(&entry.unwrap().path());
        }
    } else {
        let bytes = fs::read(path).unwrap();
        assert!(!bytes.windows(b"inkproof".len()).any(|s| s == b"inkproof"));
    }
}

#[test]
fn retry_finishes_the_archive_barrier_before_advertising_a_cold_join() {
    let p = Pair::new();
    edit_pair(&p);
    let (a, b) = (&p.a, &p.b);
    let id = create(a);
    let mut saved = vec![current(a, &id)];
    for text in ["alpha", "bravo", "charlie"] {
        edit(a, &id, text);
        saved.push(current(a, &id));
    }
    sync(a, &p);
    let store = Store::new(&p.carrier, &p.key);
    let catalogs = store.catalogs().unwrap();
    let dir = b.home.root.join(".state/committed-v1").join(&id);
    // The second attempt finds all files already present. It must still
    // flush their directory and fail before writing any new reference.
    for _ in 0..2 {
        faults::at(Some(faults::Step::BeforeBatchFlush));
        let report = run(b, &p.carrier, &p.key);
        faults::at(None);
        assert!(report.errors.iter().any(|e| e.contains("BeforeBatchFlush")));
        assert_archived(b, &id, &saved);
        assert!(!dir.join("verified.json").exists());
        assert!(!b.home.root.join(".state/history-v1.json").exists());
        assert!(!b.home.head_path(&id, "").exists());
        assert_eq!(store.catalogs().unwrap(), catalogs);
    }
    let path = dir.join(sha256(&saved[2]));
    let original = fs::read(&path).unwrap();
    let mut damaged = original.clone();
    *damaged.last_mut().unwrap() ^= 1;
    fs::write(&path, &damaged).unwrap();
    assert!(!run(b, &p.carrier, &p.key).errors.is_empty());
    assert_eq!(fs::read(&path).unwrap(), damaged);
    assert!(!b.home.head_path(&id, "").exists());
    fs::write(&path, original).unwrap();
    sync(b, &p);
    assert_eq!(current(b, &id), *saved.last().unwrap());
    assert_archived(b, &id, &saved);
    // A missing delta on an already verified device must not be able
    // to revive the old membership receipt before a successful flush.
    assert!(dir.join("verified.json").exists());
    fs::remove_file(&path).unwrap();
    for _ in 0..2 {
        faults::at(Some(faults::Step::BeforeBatchFlush));
        let report = run(b, &p.carrier, &p.key);
        faults::at(None);
        assert!(report.errors.iter().any(|e| e.contains("BeforeBatchFlush")));
        assert!(!dir.join("verified.json").exists());
        assert!(path.exists());
        assert_eq!(current(b, &id), *saved.last().unwrap());
    }
    sync(b, &p);
    assert!(dir.join("verified.json").exists());
    assert_archived(b, &id, &saved);
}

#[test]
fn full_history_round_trip_restore_and_cold_rebuild() {
    use std::time::Instant;
    let p = Pair::new();
    let (a, b) = (&p.a, &p.b);
    let id = create(a);
    let mut saved = vec![current(a, &id)];
    let mut saves = Vec::new();
    for n in 1..=101 {
        let started = Instant::now();
        edit(a, &id, &format!("step {n}\n"));
        saves.push(started.elapsed());
        saved.push(current(a, &id));
    }
    assert_eq!(a.home.revisions(&id).len(), 1);
    deleted(a, &id, true);
    saved.push(current(a, &id));
    assert_eq!(revisions(a, &id).versions.len(), 103);
    // No enrollment by default, even after receiving ordinary settings.
    sync(a, &p);
    let store = Store::new(&p.carrier, &p.key);
    assert!(store.catalogs().unwrap().is_empty());
    enable(a, &p.key);
    sync(a, &p);
    assert!(Folder {
        root: p.carrier.clone()
    }
    .manifests(&p.key)
    .iter()
    .all(|m| m.files.keys().all(|k| !k.starts_with("notes/"))));
    sync(b, &p);
    assert!(b.home.list().unwrap().is_empty());
    enable(b, &p.key);
    sync(b, &p);
    let stone = b.home.root.join(".state/trash").join(format!("{id}.json"));
    assert!(stone.exists());
    fs::remove_file(&stone).unwrap();
    sync(b, &p);
    assert!(stone.exists());
    deleted(a, &id, false);
    saved.push(current(a, &id));
    sync(a, &p);
    sync(b, &p);
    assert!(!stone.exists());
    assert_archived(b, &id, &saved);
    let h = revisions(b, &id);
    choose(&b.home, &id, &h.current, &sha256(&saved[1]), &[]).unwrap();
    saved.push(current(b, &id));
    sync(b, &p);
    sync(a, &p);
    let started = Instant::now();
    let quiet = run(a, &p.carrier, &p.key);
    let repeat_time = started.elapsed();
    assert!(quiet.errors.is_empty() && quiet.pulled.is_empty() && quiet.pushed.is_empty());
    let fresh = Pair::new();
    let c = &fresh.a;
    enable(c, &p.key);
    let started = Instant::now();
    sync(c, &p);
    let cold_time = started.elapsed();
    let dir = c.home.root.join(".state/committed-v1").join(&id);
    let archived_bytes = saved
        .iter()
        .map(|raw| fs::metadata(dir.join(sha256(raw))).unwrap().len())
        .sum::<u64>();
    saves.sort_unstable();
    eprintln!("105 revisions · sealed history {archived_bytes} bytes · final plaintext {} bytes · open and save p50 {:?} p95 {:?} · cold {cold_time:?} · unchanged {repeat_time:?}", saved.last().unwrap().len(),saves[50],saves[95]);
    for d in [a, b, c] {
        assert_archived(d, &id, &saved);
        assert_eq!(current(d, &id), saved[104]);
        let h = revisions(d, &id);
        assert_eq!(h.versions.len(), 105);
        assert!(h.forks.is_empty());
        assert!(h.versions.iter().all(|v| !v.boundary));
        let snap = d.home.open(&d.home.head_path(&id, "")).unwrap();
        assert_eq!(snap.doc.body, Document::parse(&saved[1]).unwrap().body);
        let mut index = Index::open().unwrap();
        index.set_home(&d.home);
        index
            .put(&d.home, &snap.path, &snap.doc, &h.current, 0)
            .unwrap();
        assert_eq!(
            index.tagged(&[d.home.id.clone()], "résumé", 2)[0].key,
            snap.key
        );
        assert_sealed(&d.home.root);
    }
    assert_sealed(&p.carrier);
}

#[test]
fn two_writers_resolve_with_both_parents_and_old_heads_cannot_reopen_it() {
    for trash in [false, true] {
        let p = Pair::new();
        let (a, b) = (&p.a, &p.b);
        edit_pair(&p);
        let id = create(a);
        sync(a, &p);
        sync(b, &p);
        edit(a, &id, "desk");
        if trash {
            deleted(b, &id, true);
        } else {
            edit(b, &id, "laptop");
        }
        let left = sha256(&current(a, &id));
        let right = sha256(&current(b, &id));
        sync(a, &p);
        sync(b, &p);
        sync(a, &p);
        assert_eq!(sha256(&current(a, &id)), left);
        assert_eq!(sha256(&current(b, &id)), right);
        for d in [a, b] {
            assert_eq!(conflicts(&d.home).unwrap(), [id.clone()]);
        }
        let forks = revisions(a, &id).forks;
        assert_eq!(forks, [right.clone()]);
        assert!(choose(&a.home, &id, &right, &left, &forks).is_err());
        choose(&a.home, &id, &left, &right, &forks).unwrap();
        let resolution = current(a, &id);
        let merge = Document::parse(&resolution).unwrap();
        assert_eq!(merge.meta["nus"]["previous_sha256"], left);
        assert_eq!(merge.meta["nus"]["merged_sha256"][0], right);
        assert_eq!(merge.deleted_at().is_some(), trash);
        assert!(conflicts(&a.home).unwrap().is_empty());
        sync(a, &p);
        let fresh = Pair::new();
        enable(&fresh.a, &p.key);
        // B's old catalog is still on the carrier.
        sync(&fresh.a, &p);
        sync(b, &p);
        for d in [b, &fresh.a] {
            assert_eq!(current(d, &id), resolution);
            let h = revisions(d, &id);
            assert_eq!(h.versions.len(), 4);
            assert!(h.forks.is_empty());
            assert!(history::read(&d.home, &id, &left).is_ok());
            assert!(history::read(&d.home, &id, &right).is_ok());
        }
        if trash {
            deleted(b, &id, false);
        } else {
            edit(b, &id, "later");
        }
        assert!(Document::parse(&current(b, &id)).unwrap().meta["nus"]
            .get("merged_sha256")
            .is_none());
        sync(b, &p);
        sync(a, &p);
        assert_eq!(revisions(a, &id).versions.len(), 5);
        assert!(revisions(a, &id).forks.is_empty());
    }
}

#[test]
fn rotating_with_a_fork_rebuilds_from_either_carrier_even_when_the_first_key_save_fails() {
    let p = Pair::new();
    let (a, b) = (&p.a, &p.b);
    edit_pair(&p);
    let id = create(a);
    sync(a, &p);
    sync(b, &p);
    edit(a, &id, "A");
    edit(b, &id, "B");
    let hashes = [sha256(&current(a, &id)), sha256(&current(b, &id))];
    sync(b, &p);
    let second = p.carrier.with_file_name("mirror");
    let one = Folder {
        root: p.carrier.clone(),
    };
    let two = Folder {
        root: second.clone(),
    };
    let roots: [(_, &dyn Carrier); 2] = [(one.root.clone(), &one), (two.root.clone(), &two)];
    let failed_key = nus_sync::new_key();
    let (rep, rotated) = history::rotate(
        &a.profile,
        &a.home.id,
        &p.key,
        &failed_key,
        false,
        &roots,
        || Err("simulated key save failure".into()),
    );
    assert!(!rotated && rep.errors.iter().any(|e| e.contains("key save failure")));
    assert!(enabled(&a.profile, &p.key) && !enabled(&a.profile, &failed_key));
    for (root, _) in &roots {
        assert!(!Store::new(root, &p.key).catalogs().unwrap().is_empty());
    }
    let next = nus_sync::new_key();
    let (rep, rotated) =
        history::rotate(&a.profile, &a.home.id, &p.key, &next, false, &roots, || {
            for (root, _) in &roots {
                let new = Store::new(root, &next);
                assert!(!new.catalogs().unwrap().is_empty());
                for hash in &hashes {
                    assert!(new.read(&id, hash).unwrap().is_some());
                }
            }
            nus_vault::write_at(
                &a.profile,
                &a.profile.join("sync/key"),
                nus_sync::encode_key(&next).as_bytes(),
            )
            .map_err(|e| e.to_string())
        });
    assert!(rotated && rep.errors.is_empty(), "{rep:?}");
    assert!(enabled(&a.profile, &next) && !enabled(&a.profile, &p.key));
    for (root, _) in &roots {
        let old = Store::new(root, &p.key);
        assert!(old.catalogs().unwrap().is_empty());
        assert!(old.read(&id, &hashes[0]).unwrap().is_none());
        let cold = Pair::new();
        enable(&cold.a, &next);
        let rep = run(&cold.a, root, &next);
        assert!(rep.errors.is_empty(), "{rep:?}");
        let h = revisions(&cold.a, &id);
        assert_eq!(h.forks.len(), 1);
        assert_eq!(h.versions.len(), 3);
        for hash in &hashes {
            assert!(history::read(&cold.a.home, &id, hash).is_ok());
        }
    }
}

#[test]
fn publishing_during_key_save_preserves_the_late_copy_until_that_device_rejoins() {
    let p = Pair::new();
    edit_pair(&p);
    let (a, b) = (&p.a, &p.b);
    let id = create(a);
    sync(a, &p);
    sync(b, &p);
    let next = nus_sync::new_key();
    let f = Folder {
        root: p.carrier.clone(),
    };
    let (report, changed) = history::rotate(
        &a.profile,
        &a.home.id,
        &p.key,
        &next,
        false,
        &[(f.root.clone(), &f)],
        || {
            edit(b, &id, "published during rotation");
            sync(b, &p);
            Ok(())
        },
    );
    assert!(changed);
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("Old Notes retained")),
        "{report:?}"
    );
    let late = current(b, &id);
    let old = Store::new(&p.carrier, &p.key);
    assert!(!old.catalogs().unwrap().is_empty());
    assert_eq!(old.read(&id, &sha256(&late)).unwrap().unwrap(), late);
    enable(b, &next);
    for device in [b, a] {
        assert!(run(device, &p.carrier, &next).errors.is_empty());
        assert_eq!(current(device, &id), late);
        assert!(revisions(device, &id).forks.is_empty());
    }
}

#[test]
fn rotation_from_an_opted_out_device_preserves_peers_without_importing_or_publishing_local_notes() {
    let p = Pair::new();
    let (a, b) = (&p.a, &p.b);
    enable(a, &p.key);
    let id = create(a);
    edit(a, &id, "only shared");
    let personal = create(b);
    sync(a, &p);
    let next = nus_sync::new_key();
    let f = Folder {
        root: p.carrier.clone(),
    };
    let (rep, rotated) = history::rotate(
        &b.profile,
        &b.home.id,
        &p.key,
        &next,
        false,
        &[(f.root.clone(), &f)],
        || Ok(()),
    );
    assert!(rep.errors.is_empty() && rotated, "{rep:?}");
    assert!(!b.home.head_path(&id, "").exists());
    assert!(!enabled(&b.profile, &next));
    let fresh = Pair::new();
    enable(&fresh.a, &next);
    assert!(run(&fresh.a, &f.root, &next).errors.is_empty());
    assert_eq!(current(&fresh.a, &id), current(a, &id));
    assert!(!fresh.a.home.head_path(&personal, "").exists());
}

#[test]
fn interrupted_install_and_dirty_editor_preserve_local_work_and_never_send_discarded_text() {
    let p = Pair::new();
    let (a, b) = (&p.a, &p.b);
    edit_pair(&p);
    let id = create(a);
    sync(a, &p);
    sync(b, &p);
    let original = current(b, &id);
    let (view, _) = session::attach(&b.home.head_path(&id, "")).unwrap();
    session::set_title(&view.key, "private discarded edit").unwrap();
    let draft = session::document(&view.key).unwrap().to_bytes();
    edit(a, &id, "remote");
    sync(a, &p);
    let rep = run(b, &p.carrier, &p.key);
    assert!(!rep.errors.is_empty());
    assert_eq!(current(b, &id), original);
    assert_eq!(session::document(&view.key).unwrap().to_bytes(), draft);
    assert!(choose(&b.home, &id, &sha256(&original), &sha256(&original), &[]).is_err());
    session::discard(&view.key).unwrap();
    session::detach(&view);
    sync(b, &p);
    assert_eq!(current(b, &id), current(a, &id));
    assert!(Store::new(&p.carrier, &p.key)
        .read(&id, &sha256(&draft))
        .unwrap()
        .is_none());
    let mut snap = b.home.open(&b.home.head_path(&id, "")).unwrap();
    let before = current(b, &id);
    snap.doc.body.push_str("must recover");
    faults::at(Some(faults::Step::AfterIntent));
    let write = b
        .home
        .commit(&WriteCap::test(), &snap.path, &snap.base, snap.doc);
    faults::at(None);
    assert!(write.is_err());
    edit(a, &id, "more changes");
    sync(a, &p);
    assert!(!run(b, &p.carrier, &p.key).errors.is_empty());
    assert_eq!(b.home.recover(&WriteCap::test()).unwrap().len(), 1);
    assert_eq!(current(b, &id), before);
}

#[test]
fn sparse_migration_backfills_only_proven_versions_and_marks_the_exact_boundary() {
    let p = Pair::new();
    let (a, b) = (&p.a, &p.b);
    edit_pair(&p);
    let id = create(a);
    let path = a.home.head_path(&id, "");
    let first = current(a, &id);
    // Simulate a pre-archive note with revisions 1, 3 and 4 available.
    let mut doc = Document::parse(&first).unwrap();
    let mut prev = first.clone();
    for n in 2..=4 {
        doc.set_title(&format!("pre-upgrade {n}"));
        doc.stamp_commit(Some(&sha256(&prev)), 1700000000 + n);
        prev = doc.to_bytes();
        if n == 3 {
            a.home.keep_version(&WriteCap::test(), &id, &prev).unwrap();
        }
    }
    nus_vault::write_at(&a.profile, &path, &prev).unwrap();
    a.home.keep_version(&WriteCap::test(), &id, &first).unwrap();
    let mut drafted = doc.clone();
    drafted.body.push_str("not committed");
    a.home
        .keep_version(&WriteCap::test(), &id, &drafted.to_bytes())
        .unwrap();
    sync(a, &p);
    sync(b, &p);
    let h = revisions(b, &id);
    assert_eq!(h.versions.len(), 2);
    assert_eq!(h.versions.iter().find(|v| v.boundary).unwrap().revision, 3);
    let store = Store::new(&p.carrier, &p.key);
    for excluded in [first, drafted.to_bytes()] {
        assert!(!store.has(&id, &sha256(&excluded)).unwrap());
    }
    edit(b, &id, "now committed");
    sync(b, &p);
    sync(a, &p);
    assert_eq!(revisions(a, &id).versions.len(), 3);
}

#[test]
fn new_saves_cannot_claim_a_migration_gap_even_before_the_first_sync() {
    let p = Pair::new();
    let a = &p.a;
    enable(a, &p.key);
    let id = create(a);
    edit(a, &id, "second");
    let second = current(a, &id);
    let hash = sha256(&second);
    edit(a, &id, "third");
    fs::remove_file(
        a.home
            .root
            .join(".state/committed-v1")
            .join(&id)
            .join(&hash),
    )
    .unwrap();
    assert!(history::history(&a.home, &id).is_err());
    assert!(!run(a, &p.carrier, &p.key).errors.is_empty());
    let store = Store::new(&p.carrier, &p.key);
    assert!(store.catalogs().unwrap().is_empty());
    store.write(&id, &hash, &second).unwrap();
    sync(a, &p);
    let h = revisions(a, &id);
    assert_eq!(h.versions.len(), 3);
    assert!(h.versions.iter().all(|v| !v.boundary));
}

#[test]
fn three_offline_edits_keep_local_then_review_the_late_branch_after_repairing() {
    let p = Pair::new();
    let other = Pair::new();
    let (a, b, c) = (&p.a, &p.b, &other.a);
    edit_pair(&p);
    enable(c, &p.key);
    let id = create(a);
    for d in [a, b, c] {
        sync(d, &p);
    }
    edit(a, &id, "desk");
    edit(b, &id, "laptop");
    edit(c, &id, "offline");
    let offline = current(c, &id);
    sync(a, &p);
    sync(b, &p);
    sync(a, &p);
    let h = revisions(a, &id);
    assert_eq!(h.forks.len(), 1);
    choose(&a.home, &id, &h.current, &h.current, &h.forks).unwrap();
    let chosen = current(a, &id);
    assert!(Document::parse(&chosen).unwrap().body.ends_with("desk"));
    let next = nus_sync::new_key();
    let f = Folder {
        root: p.carrier.clone(),
    };
    let (rep, changed) = history::rotate(
        &a.profile,
        &a.home.id,
        &p.key,
        &next,
        false,
        &[(f.root.clone(), &f)],
        || Ok(()),
    );
    assert!(changed && rep.errors.is_empty(), "{rep:?}");
    assert!(!enabled(&c.profile, &next));
    assert!(run(c, &p.carrier, &next).errors.is_empty());
    assert_eq!(current(c, &id), offline);
    enable(c, &next);
    assert!(run(c, &p.carrier, &next).errors.is_empty());
    assert_eq!(current(c, &id), offline);
    let h = revisions(c, &id);
    assert_eq!(h.forks, [sha256(&chosen)]);
    choose(&c.home, &id, &h.current, &h.current, &h.forks).unwrap();
    let final_bytes = current(c, &id);
    enable(b, &next);
    for d in [c, a, b] {
        assert!(run(d, &p.carrier, &next).errors.is_empty());
        let h = revisions(d, &id);
        assert_eq!(h.versions.len(), 6);
        assert!(h.forks.is_empty());
        assert_eq!(current(d, &id), final_bytes);
        assert_eq!(d.home.archived(&id, &sha256(&chosen)).unwrap(), chosen);
    }
}

#[test]
fn missing_parent_or_damaged_delivery_cannot_advance_or_rotate_then_retry_completes() {
    let p = Pair::new();
    let (a, b) = (&p.a, &p.b);
    edit_pair(&p);
    let id = create(a);
    sync(a, &p);
    sync(b, &p);
    let before = current(b, &id);
    edit(a, &id, "one");
    let middle = current(a, &id);
    edit(a, &id, "two");
    sync(a, &p);
    let folder = p.carrier.with_file_name("reordered");
    let original = Store::new(&p.carrier, &p.key);
    let out_of_order = Store::new(&folder, &p.key);
    for bytes in [&before, &current(a, &id)] {
        out_of_order.write(&id, &sha256(bytes), bytes).unwrap();
    }
    for (replica, catalog) in original.catalogs().unwrap() {
        out_of_order.write_catalog(&replica, &catalog).unwrap();
    }
    assert!(!run(b, &folder, &p.key).errors.is_empty());
    assert_eq!(current(b, &id), before);
    let f = Folder {
        root: folder.clone(),
    };
    let (failure, changed) = history::rotate(
        &b.profile,
        &b.home.id,
        &p.key,
        &nus_sync::new_key(),
        false,
        &[(folder.clone(), &f)],
        || panic!("incomplete history cannot authorize rotation"),
    );
    assert!(!changed && !failure.errors.is_empty());
    assert!(f.manifests(&p.key).is_empty());
    assert_eq!(current(b, &id), before);
    out_of_order.write(&id, &sha256(&middle), &middle).unwrap();
    let r = run(b, &folder, &p.key);
    assert!(r.errors.is_empty(), "{r:?}");
    assert_eq!(current(b, &id), current(a, &id));
    let corrupted = p.carrier.with_file_name("substituted");
    let store = Store::new(&corrupted, &p.key);
    for bytes in [&before, &current(a, &id)] {
        store.write(&id, &sha256(bytes), bytes).unwrap();
    }
    store.write(&id, &sha256(&middle), &before).unwrap();
    for (replica, catalog) in original.catalogs().unwrap() {
        store.write_catalog(&replica, &catalog).unwrap();
    }
    let cold = Pair::new();
    enable(&cold.a, &p.key);
    assert!(!run(&cold.a, &corrupted, &p.key).errors.is_empty());
    assert!(cold.a.home.list().unwrap().is_empty());
    assert!(Folder { root: corrupted }.manifests(&p.key).is_empty());
}

#[test]
fn standalone_notes_require_enrollment_a_complete_archive_and_a_dedicated_folder() {
    let p = Pair::new();
    let id = create(&p.a);
    let bytes = current(&p.a, &id);
    let hash = sha256(&bytes);
    let store = Store::new(&p.carrier, &p.key);
    let folder = Folder {
        root: p.carrier.clone(),
    };
    fs::write(p.b.profile.join("me.json"), b"{}").unwrap();
    let blocked = |key: &[u8; 32]| {
        let report = run(&p.b, &p.carrier, key);
        assert!(
            !report.errors.is_empty() && report.pushed.is_empty(),
            "{report:?}"
        );
        assert!(folder.manifests(key).is_empty());
        assert!(p.b.home.list().unwrap().is_empty());
    };
    store.write(&id, &hash, &bytes).unwrap();
    enable(&p.b, &p.key);
    blocked(&p.key); // A delivered revision is not a catalog.
    let catalog = serde_json::json!({"version":1,"homes":[p.a.home.id],"notes":{
        (id.clone()):{"tips":[hash],"boundaries":[]}}});
    store
        .write_catalog(
            &model::new_id().unwrap(),
            &serde_json::to_vec(&catalog).unwrap(),
        )
        .unwrap();

    // A Notes archive cannot authorize ordinary profile creation or joining.
    assert!(nus_sync::enrollment::has_profile(&p.carrier).is_err());
    assert!(nus_sync::enrollment::preview(&p.carrier, &p.key, false, false).is_err());
    assert!(folder.checked_manifests(&p.key, "one").is_err());
    let wrong = nus_sync::new_key();
    enable(&p.b, &wrong);
    blocked(&wrong);
    blocked(&p.key);
    enable(&p.b, &p.key);
    for name in ["unrelated.txt", ".incoming.icloud"] {
        let path = p.carrier.join(name);
        fs::write(&path, "keep").unwrap();
        blocked(&p.key);
        fs::remove_file(path).unwrap();
    }
    let waiting = p.carrier.join("0000000000000000");
    fs::create_dir(&waiting).unwrap();
    blocked(&p.key);
    fs::remove_dir(waiting).unwrap();

    sync(&p.b, &p);
    assert_eq!(current(&p.b, &id), bytes);
    assert_eq!(folder.manifests(&p.key).len(), 1);
}

#[test]
fn inconsistent_but_authenticated_revisions_do_not_install() {
    let p = Pair::new();
    let (a, b) = (&p.a, &p.b);
    edit_pair(&p);
    let id = create(a);
    sync(a, &p);
    sync(b, &p);
    let first = current(b, &id);
    let mut child = Document::parse(&first).unwrap();
    child.stamp_commit(Some(&sha256(&first)), 1700000001);
    let store = Store::new(&p.carrier, &p.key);
    let writer = model::new_id().unwrap();
    for (key, value) in [
        ("id", serde_json::json!(model::new_id().unwrap())),
        ("schema", serde_json::json!(model::SCHEMA + 1)),
        ("history_version", serde_json::json!(2)),
        ("revision", serde_json::json!(3)),
        ("previous_sha256", serde_json::json!("not a hash")),
        ("merged_sha256", serde_json::json!([sha256(&first)])),
        ("assets", serde_json::json!([{"id":"unsupported"}])),
        (
            "sources",
            serde_json::json!([{"quote":"substituted","captured_sha256":"incorrect"}]),
        ),
    ] {
        let mut malformed = child.clone();
        malformed.meta["nus"][key] = value;
        let raw = malformed.to_bytes();
        let hash = sha256(&raw);
        store.write(&id, &hash, &raw).unwrap();
        let catalog = serde_json::json!({"version":1,"homes":[a.home.id],"notes":{(id.clone()):{"tips":[hash],"boundaries":[]}}});
        store
            .write_catalog(&writer, &serde_json::to_vec(&catalog).unwrap())
            .unwrap();
        assert!(!run(b, &p.carrier, &p.key).errors.is_empty(), "{key}");
        assert_eq!(current(b, &id), first);
    }
}

#[test]
fn qualified_links_and_foreign_file_hints_resolve_locally_without_changing_saved_bytes() {
    let p = Pair::new();
    let (a, b) = (&p.a, &p.b);
    edit_pair(&p);
    let first = create(a);
    let id = model::new_id().unwrap();
    let mut doc = Document::new(&id, "links", true, 1700000000);
    let source = notes_capture::draft(
        Origin::File {
            path: a.profile.join("draft.txt"),
            project: None,
            start_line: 0,
            end_line: 0,
            text: "quoted".into(),
            file_sha256: None,
        },
        1700000000,
    )
    .unwrap();
    let sid = source.source.id().to_owned();
    doc.push_source(source.source);
    doc.body = format!("[target](note:{}/{first})\n{}", a.home.id, source.markdown);
    a.home.create(&WriteCap::test(), doc).unwrap();
    assert!(!history::foreign_source(&b.home, &sid));
    sync(a, &p);
    sync(b, &p);
    assert!(history::foreign_source(&b.home, &sid));
    assert!(!history::foreign_source(&a.home, &sid));
    b.select();
    assert_eq!(history::map_home(&a.home.id), b.home.id);
    assert_eq!(current(a, &id), current(b, &id));
    let snap = b.home.open(&b.home.head_path(&id, "")).unwrap();
    let mut index = Index::open().unwrap();
    index.set_home(&b.home);
    index
        .put(&b.home, &snap.path, &snap.doc, &sha256(&current(b, &id)), 0)
        .unwrap();
    assert_eq!(
        index.backlinks(&b.home.open(&b.home.head_path(&first, "")).unwrap().key)[0].key,
        snap.key
    );
}

#[test]
fn compact_a_v1_archive_in_place_and_keep_old_publications_readable() {
    use nus_sync::notes::packing;
    let p = Pair::new();
    edit_pair(&p);
    let (a, b) = (&p.a, &p.b);
    let id = create(a);
    let mut saved = vec![current(a, &id)];
    for n in 2..=9 {
        edit(a, &id, &format!("line {n} β\r\n"));
        saved.push(current(a, &id));
    }
    let dir = a.home.root.join(".state/committed-v1").join(&id);
    let store = Store::new(&p.carrier, &p.key);
    let replica = model::new_id().unwrap();
    for bytes in &saved {
        let hash = sha256(bytes);
        nus_vault::write_at(&a.profile, &dir.join(&hash), bytes).unwrap();
        store.write(&id, &hash, bytes).unwrap();
    }
    let v1 = serde_json::json!({"version":1,"homes":[a.home.id],"notes":{
        (id.clone()):{"tips":[sha256(saved.last().unwrap())],"boundaries":[]}}});
    let state = serde_json::json!({"catalog":v1,"foreign":[],"pending":[]});
    nus_vault::write_at(
        &a.profile,
        &a.home.root.join(".state/history-v1.json"),
        &serde_json::to_vec(&state).unwrap(),
    )
    .unwrap();
    store
        .write_catalog(&replica, &serde_json::to_vec(&v1).unwrap())
        .unwrap();
    let before = current(a, &id);
    faults::writes_fail(Some("committed-v1"));
    let failed = run(a, &p.carrier, &p.key);
    faults::writes_fail(None);
    assert!(!failed.errors.is_empty());
    assert_eq!(current(a, &id), before);
    assert_archived(a, &id, &saved);
    assert_eq!(store.catalogs().unwrap().len(), 1);
    sync(a, &p);
    assert_eq!(current(a, &id), before);
    let catalogs = store.catalogs().unwrap();
    for version in [1, 2] {
        assert!(catalogs
            .iter()
            .any(
                |(_, raw)| serde_json::from_slice::<serde_json::Value>(raw).unwrap()["version"]
                    == version
            ));
    }
    sync(b, &p);
    for d in [a, b] {
        assert_archived(d, &id, &saved);
        let last = d
            .home
            .packed_record(&id, &sha256(&before))
            .unwrap()
            .unwrap();
        assert!(packing::basis(&last).unwrap().is_some());
    }
    for raw in &saved {
        assert_eq!(store.read(&id, &sha256(raw)).unwrap().as_ref(), Some(raw));
    }
}

#[test]
fn lost_local_dictionary_is_recovered_only_from_a_verified_copy() {
    let p = Pair::new();
    let (a, b) = (&p.a, &p.b);
    edit_pair(&p);
    let id = create(a);
    let original = current(a, &id);
    edit(a, &id, "saved here");
    sync(a, &p);
    sync(b, &p);
    let local = current(b, &id);
    let record = b.home.packed_record(&id, &sha256(&local)).unwrap().unwrap();
    let basis = nus_sync::notes::packing::basis(&record).unwrap().unwrap();
    assert_eq!(basis, sha256(&original));
    let path = b
        .home
        .root
        .join(".state/committed-v1")
        .join(&id)
        .join(&basis);
    fs::remove_file(&path).unwrap();
    assert!(history::history(&b.home, &id).is_err());
    let offline = p.carrier.with_file_name("unavailable");
    assert!(!run(b, &offline, &p.key).errors.is_empty());
    assert_eq!(current(b, &id), local);
    assert!(!path.exists());
    sync(b, &p);
    assert_eq!(b.home.archived(&id, &basis).unwrap(), original);
    assert_eq!(revisions(b, &id).versions.len(), 2);
    let mut sealed = fs::read(&path).unwrap();
    *sealed.last_mut().unwrap() ^= 1;
    fs::write(&path, &sealed).unwrap();
    edit(a, &id, "newer");
    sync(a, &p);
    assert!(!run(b, &p.carrier, &p.key).errors.is_empty());
    assert_eq!(fs::read(&path).unwrap(), sealed);
    assert_eq!(current(b, &id), local);
}
