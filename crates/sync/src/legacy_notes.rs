//! Whole-file sync shares the Notes writer lock. A migrated personal
//! note stays local even while an older peer advertises its original.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::Path;

fn check_path(path: &Path) -> io::Result<()> {
    match path.symlink_metadata() {
        Ok(m) if m.is_symlink() => Err(io::Error::other("Linked Notes path")),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Hold only for the local note operation. A busy writer gets priority.
pub(super) fn begin(profile: &Path, rel: &str) -> io::Result<File> {
    if !crate::note_path(rel) || !crate::travels(rel, false) {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "Expected a legacy note",
        ));
    }
    let notes = profile.join("notes");
    let state = notes.join(".state");
    let path = state.join(".writer.lock");
    for p in [profile, &notes, &state, &path, &profile.join(rel)] {
        check_path(p)?;
    }
    fs::create_dir_all(&state)?;
    let mut options = File::options();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    file.try_lock().map_err(|e| match e {
        fs::TryLockError::WouldBlock => io::Error::new(ErrorKind::WouldBlock, "Notes writer busy"),
        fs::TryLockError::Error(e) => e,
    })?;
    Ok(file)
}

/// Called with the writer lock held, only for a missing local legacy
/// file. Compare the exact archived plaintext, not just a filename.
pub(super) fn already_imported(profile: &Path, rel: &str, bytes: &[u8]) -> io::Result<bool> {
    let Some(name) = rel.strip_prefix("notes/").filter(|_| crate::note_path(rel)) else {
        return Ok(false);
    };
    let notes = profile.join("notes");
    let state = notes.join(".state");
    let ledger = match nus_vault::read_at(profile, &state.join("imports.json")) {
        Ok(raw) => serde_json::from_slice::<serde_json::Value>(&raw)?,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let entries = ledger["imports"]
        .as_array()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "Unreadable Notes import ledger"))?;
    for entry in entries.iter().rev() {
        if entry["status"] != "imported" || entry["locator"] != name {
            continue;
        }
        let (Some(id), Some(kept)) = (entry["note_id"].as_str(), entry["kept"].as_str()) else {
            continue;
        };
        if id.len() != 32
            || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            || kept.contains(['/', '\\', ':'])
            || matches!(kept, "" | "." | "..")
        {
            continue;
        }
        let target = format!("{id}.md");
        if entry["target"] != target
            || !notes
                .join(target)
                .symlink_metadata()
                .is_ok_and(|m| m.is_file())
        {
            continue;
        }
        match nus_vault::read_at(profile, &state.join("imports").join(kept)) {
            Ok(original) if original == bytes => return Ok(true),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{exchange, new_key, Folder};

    #[test]
    fn migrated_original_stays_retired_and_new_edits_wait_for_the_writer() {
        let key = new_key();
        let root = std::env::temp_dir().join(format!("nus-note-sync-{}", blake3::hash(&key)));
        let (a, b) = (root.join("a"), root.join("b"));
        let carrier = Folder {
            root: root.join("carrier"),
        };
        for profile in [&a, &b] {
            fs::create_dir_all(profile.join("notes")).unwrap();
            nus_vault::install_test_key(profile).unwrap();
        }
        let rel = "notes/ideas.md";
        let old = b"original";
        nus_vault::write_at(&a, &a.join(rel), old).unwrap();
        assert_eq!(exchange(&a, "a", &key, false, &[&carrier]).pushed, [rel]);
        assert_eq!(exchange(&b, "b", &key, false, &[&carrier]).pulled.len(), 1);

        let state = b.join("notes/.state");
        let id = "a".repeat(32);
        let target = b.join("notes").join(format!("{id}.md"));
        let ledger = serde_json::json!({"schema":1,"imports":[{
            "locator":"ideas.md", "status":"imported", "note_id":id,
            "target":format!("{id}.md"), "kept":"000000000000-ideas.md"
        }]});
        nus_vault::write_at(&b, &state.join("imports/000000000000-ideas.md"), old).unwrap();
        nus_vault::write_at(
            &b,
            &state.join("imports.json"),
            ledger.to_string().as_bytes(),
        )
        .unwrap();
        nus_vault::write_at(&b, &target, b"canonical, edited locally").unwrap();
        fs::remove_file(b.join(rel)).unwrap();
        let r = exchange(&b, "b", &key, false, &[&carrier]);
        assert!(r.errors.is_empty() && r.pulled.is_empty(), "{r:?}");
        assert!(!b.join(rel).exists());

        nus_vault::write_at(&a, &a.join(rel), b"new edit").unwrap();
        assert_eq!(exchange(&a, "a", &key, false, &[&carrier]).pushed, [rel]);
        let guard = begin(&b, rel).unwrap();
        let r = exchange(&b, "b", &key, false, &[&carrier]);
        assert!(!r.errors.is_empty() && r.pulled.is_empty(), "{r:?}");
        assert!(!b.join(rel).exists());
        drop(guard);
        let r = exchange(&b, "b", &key, false, &[&carrier]);
        assert!(r.errors.is_empty() && r.pulled.len() == 1, "{r:?}");
        assert_eq!(nus_vault::read_at(&b, &b.join(rel)).unwrap(), b"new edit");
        assert_eq!(
            nus_vault::read_at(&b, &target).unwrap(),
            b"canonical, edited locally"
        );
        assert_eq!(crate::files_to_sync(&b, false), [rel]);
        fs::remove_dir_all(root).unwrap();
    }
}
