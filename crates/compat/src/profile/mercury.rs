//! Mercury is a profile souvenir for using a 0.x release. Recording
//! eligibility must never change an existing choice of app icon.
use serde::{Deserialize, Serialize};
use std::{io, path::Path};

pub fn early(version: &str) -> bool {
    semver::Version::parse(version.strip_prefix('v').unwrap_or(version)).is_ok_and(|v| v.major == 0)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Receipt {
    version: String,
    // Old releases wrote this only on a manual claim. New receipts carry
    // just a version, with no timestamp, user ID, or device ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claimed_at: Option<u64>,
}

impl Receipt {
    fn new(version: &str) -> Option<Self> {
        early(version).then(|| Self {
            version: version.into(),
            claimed_at: None,
        })
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 4096 {
            return None;
        }
        let value: Self = serde_json::from_slice(bytes).ok()?;
        early(&value.version).then_some(value)
    }

    /// Only the old manual claim window explains why Automatic used the
    /// silver icon. The date has no bearing on 0.x eligibility today.
    pub fn legacy_claimed(&self) -> bool {
        self.claimed_at.is_some_and(|at| at < 1_798_761_600)
    }
}

fn read_receipt(path: &Path) -> Option<Receipt> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 4096 {
        return None;
    }
    Receipt::decode(&std::fs::read(path).ok()?)
}

// A 0.x closure marker also proves use. Never import its timestamp as
// evidence that the user chose Mercury.
fn closed(profile: &Path) -> Option<Receipt> {
    let marker = read_receipt(&profile.join("mercury-closed.json"))?;
    Receipt::new(&marker.version)
}

fn previous_receipt(profile: &Path) -> Option<Receipt> {
    if !profile.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return None;
    }
    read_receipt(&profile.join("mercury.json"))
        .or_else(|| closed(profile))
        .or_else(|| Receipt::new(&super::read(profile).ok()??.version))
}

/// The previous profile is a completed upgrade checkpoint or an explicitly
/// imported installation. A fresh 1.x profile has neither source of evidence.
pub fn remember(
    profile: &Path,
    current: &str,
    previous: Option<&Path>,
    private: bool,
) -> io::Result<Option<Receipt>> {
    if private {
        return Ok(None);
    }
    let path = profile.join("mercury.json");
    let local = read_receipt(&path);
    let imported = previous.and_then(previous_receipt);
    if let Some(local) = local {
        if local.legacy_claimed() || !imported.as_ref().is_some_and(Receipt::legacy_claimed) {
            return Ok(Some(local));
        }
    }
    let receipt = imported
        .or_else(|| closed(profile))
        .or_else(|| Receipt::new(current));
    if let Some(value) = &receipt {
        if !profile.exists() {
            super::private_dir(profile)?;
        }
        super::json(&path, value)?;
    }
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_original_manual_claim_overrides_a_generated_receipt() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("old");
        let dest = dir.path().join("new");
        std::fs::create_dir(&source).unwrap();
        let path = source.join("mercury.json");
        let observed = remember(&dest, "0.0.5", None, false).unwrap().unwrap();
        assert!(!observed.legacy_claimed());
        for timestamp in [1_798_761_600_u64, 1_798_761_599] {
            let bytes =
                serde_json::to_vec(&serde_json::json!({"version":"0.0.3","claimed_at":timestamp}))
                    .unwrap();
            std::fs::write(&path, &bytes).unwrap();
            let receipt = remember(&dest, "0.0.5", Some(&source), false)
                .unwrap()
                .unwrap();
            if timestamp == 1_798_761_600 {
                assert_eq!(receipt, observed);
            } else {
                assert!(receipt.legacy_claimed());
                assert_eq!(receipt.claimed_at, Some(timestamp));
                assert_eq!(receipt.version, "0.0.3");
                assert_eq!(read_receipt(&dest.join("mercury.json")), Some(receipt));
            }
        }
    }

    #[test]
    fn eligibility_uses_major_version_without_a_date_or_network() {
        for v in [
            "0.0.1",
            "0.0.4-dev",
            "v0.0.4",
            "0.9.9-preview.12",
            "0.10.3+build",
        ] {
            assert!(early(v), "{v}");
        }
        for v in [
            "1.0.0",
            "1.0.0-rc.1",
            "1.2.3",
            "2.0.0",
            "0",
            "vv0.1.1",
            "bad",
        ] {
            assert!(!early(v), "{v}");
        }
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        assert!(remember(p, "0.0.5", None, true).unwrap().is_none());
        assert!(remember(p, "1.0.0", None, false).unwrap().is_none());
        assert_eq!(std::fs::read_dir(p).unwrap().count(), 0);
        assert!(remember(p, "0.0.5", None, false).unwrap().is_some());
        let bytes = std::fs::read(p.join("mercury.json")).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
            serde_json::json!({"version":"0.0.5"})
        );
        assert!(remember(p, "1.2.3", None, false).unwrap().is_some());
        assert!(remember(p, "1.2.3", None, true).unwrap().is_none());
        assert_eq!(std::fs::read(p.join("mercury.json")).unwrap(), bytes);
    }

    #[test]
    fn old_claims_and_closed_windows_survive_without_selecting_the_icon() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let path = p.join("mercury.json");
        let prefs = br#"{"behavior":{"app_icon":"Plex"}}"#;
        std::fs::write(p.join("settings.json"), prefs).unwrap();
        let claimed = br#"{"claimed_at":1700000000,"version":"0.0.3"}"#;
        std::fs::write(&path, claimed).unwrap();
        assert!(remember(p, "1.0.0", None, false)
            .unwrap()
            .unwrap()
            .legacy_claimed());
        assert_eq!(std::fs::read(&path).unwrap(), claimed);
        std::fs::remove_file(&path).unwrap();
        std::fs::write(
            p.join("mercury-closed.json"),
            br#"{"claimed_at":1800000000,"version":"0.0.4"}"#,
        )
        .unwrap();
        assert!(remember(p, "1.0.0", None, false).unwrap().is_some());
        let migrated = read_receipt(&path).unwrap();
        assert_eq!(migrated.version, "0.0.4");
        assert_eq!(migrated.claimed_at, None);
        assert_eq!(std::fs::read(p.join("settings.json")).unwrap(), prefs);
    }

    #[test]
    fn upgrading_an_unclaimed_profile_and_importing_its_receipt() {
        use crate::profile::{Contract, Guard};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let guard = Guard::acquire(root).unwrap();
        guard.open(&Contract::new("0.0.4", 158, 1)).unwrap();
        guard.healthy().unwrap();
        let generation = guard
            .open(&Contract::new("1.0.0", 158, 1))
            .unwrap()
            .unwrap();
        let old = root.join("generations").join(generation).join("profile");
        let profile = root.join("profile");
        assert!(remember(&profile, "1.0.0", Some(&old), false)
            .unwrap()
            .is_some());
        assert!(!old.join("mercury.json").exists());
        let fresh = root.join("another-profile");
        assert!(remember(&fresh, "1.1.0", Some(&profile), false)
            .unwrap()
            .is_some());
        assert_eq!(
            read_receipt(&fresh.join("mercury.json")).unwrap().version,
            "0.0.4"
        );
    }

    #[test]
    fn forged_version_strings_and_fresh_1_x_profiles_do_not_qualify() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        for value in [
            "{}",
            "invalid",
            r#"{"version":"1.0.0"}"#,
            r#"{"version":"0.x"}"#,
        ] {
            std::fs::write(p.join("mercury.json"), value).unwrap();
            assert!(remember(p, "1.0.0", None, false).unwrap().is_none());
        }
    }
}
