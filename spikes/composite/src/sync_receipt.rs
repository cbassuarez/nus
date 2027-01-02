//! Local, non-roaming transfer state. No paths, account IDs, key material or filenames in receipts.
use super::profile_dir;
use std::io::ErrorKind;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(crate) struct SetupRollback(Vec<(PathBuf, Option<Vec<u8>>)>);
impl SetupRollback {
    /// Capture only the on-disk representation, keeping sealed records sealed.
    pub fn capture(profile: &Path, forge: bool) -> Result<Self, String> {
        let mut files = vec!["key", "pending-join", "first-transfer", "last-transfer"];
        if forge {
            files.extend(["forge.json", "forge.token"]);
        }
        let mut saved = Vec::new();
        for file in files {
            let path = profile.join("sync").join(file);
            let before = match fs::read(&path) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                Err(e) => return Err(format!("Could not check the previous sync settings. {e}")),
            };
            saved.push((path, before));
        }
        Ok(Self(saved))
    }
    pub fn restore(self) -> Result<(), String> {
        let mut failed = false;
        for (p, bytes) in self.0 {
            let result = match bytes {
                Some(bytes) => crate::store::write_atomic(&p, &bytes),
                None => remove(&p),
            };
            failed |= result.is_err();
        }
        if failed {
            Err("Could not restore the previous sync setup. Check settings before retrying.".into())
        } else {
            Ok(())
        }
    }
}

fn remove(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        r => r,
    }
}
fn file(name: &str) -> PathBuf {
    profile_dir().join("sync").join(name)
}
pub fn begin_transfer(join: bool) -> Result<(), String> {
    crate::store::write_atomic(
        &file("first-transfer"),
        if join { b"join" } else { b"create" },
    )
    .map_err(|e| e.to_string())
}
pub fn pending_transfer() -> Option<bool> {
    match fs::read(file("first-transfer")).ok()?.as_slice() {
        b"join" => Some(true),
        b"create" => Some(false),
        _ => None,
    }
}
pub(super) fn clear() -> Result<(), String> {
    for name in ["first-transfer", "last-transfer"] {
        remove(&file(name)).map_err(|e| e.to_string())?;
    }
    Ok(())
}
pub(super) fn record(profile: &Path, rep: &nus_sync::Report) -> Result<(), String> {
    if !rep.errors.is_empty() {
        return Ok(());
    }
    let dir = profile.join("sync");
    let last = dir.join("last-transfer");
    let changed = !rep.pushed.is_empty() || !rep.pulled.is_empty() || !rep.kept.is_empty();
    if changed || !last.is_file() {
        let summary = serde_json::json!({
            "at": crate::journal::now(),
            "received": rep.pulled.len(),
            "sent": rep.pushed.len(),
            "saved": rep.kept.len()
        });
        crate::store::write_json(&last, &summary)
            .map_err(|e| format!("Could not save the transfer receipt. {e}"))?;
    }
    // Even a no-op can be the first successful retry after an interrupted
    // transfer. Preserve the last actual counts and finish setup.
    remove(&dir.join("first-transfer")).map_err(|e| format!("Could not finish setup. {e}"))
}
pub(super) fn last_success() -> Option<String> {
    let data: serde_json::Value =
        serde_json::from_slice(&fs::read(file("last-transfer")).ok()?).ok()?;
    let min = crate::journal::now().saturating_sub(data["at"].as_u64()?) / 60;
    let age = match min {
        0 => "just now".into(),
        1..=59 => format!("{min}m ago"),
        60..=1439 => format!("{}h ago", min / 60),
        _ => format!("{}d ago", min / 1440),
    };
    Some(format!(
        "last transfer {age} · {} in, {} out",
        data["received"].as_u64()?,
        data["sent"].as_u64()?
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nus_sync::Report;

    #[test]
    fn first_success_can_be_idle_but_later_polls_preserve_real_transfers() {
        let profile = tempfile::tempdir().unwrap();
        let dir = profile.path().join("sync");
        fs::create_dir(&dir).unwrap();
        let pending = dir.join("first-transfer");
        let last = dir.join("last-transfer");
        fs::write(&pending, b"join").unwrap();
        record(profile.path(), &Report::default()).unwrap();
        assert!(!pending.exists());
        let empty: serde_json::Value = serde_json::from_slice(&fs::read(&last).unwrap()).unwrap();
        assert_eq!(empty["sent"], 0);
        assert_eq!(empty["received"], 0);

        let mut transfer = Report::default();
        transfer.pushed.push("me.json".into());
        record(profile.path(), &transfer).unwrap();
        let actual = fs::read(&last).unwrap();
        let summary: serde_json::Value = serde_json::from_slice(&actual).unwrap();
        assert_eq!(summary["sent"], 1);
        fs::write(&pending, b"create").unwrap();
        record(profile.path(), &Report::default()).unwrap();
        assert!(!pending.exists());
        assert_eq!(fs::read(&last).unwrap(), actual);
    }

    #[test]
    fn failed_exchange_or_receipt_write_keeps_setup_retryable() {
        let profile = tempfile::tempdir().unwrap();
        let dir = profile.path().join("sync");
        fs::create_dir(&dir).unwrap();
        let pending = dir.join("first-transfer");
        let last = dir.join("last-transfer");
        fs::write(&pending, b"join").unwrap();
        let mut failed = Report::default();
        failed.errors.push("folder unavailable".into());
        record(profile.path(), &failed).unwrap();
        assert!(pending.is_file() && !last.exists());

        fs::create_dir(&last).unwrap();
        assert!(record(profile.path(), &Report::default()).is_err());
        assert!(pending.is_file());
    }
}
