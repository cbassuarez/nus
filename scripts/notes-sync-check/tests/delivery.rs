//! Explicit, synthetic-only delivery check. After profile_account::github
//! publishes its test data, run seed on the Mac, receive on a clean machine,
//! then verify on the Mac with a fresh checkout and the returned folder.
use nus_sync::{enrollment, exchange, Carrier, Folder, Git};
use std::{env, fs, path::PathBuf};

const FIXTURE: [u8; 32] = *b"nus-fixture-not-a-secret-0000000";

fn exercise(transport: &str, carrier: &dyn Carrier, stage: &str, repo: &str, run: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().join("profile");
    nus_vault::install_test_key(&profile).unwrap();
    let device = enrollment::device_id(&profile).unwrap();
    fs::write(profile.join("sync/device"), "Test computer").unwrap();
    let sync = || {
        let r = exchange(&profile, &device, &FIXTURE, false, &[carrier]);
        assert!(r.errors.is_empty(), "{transport}: {:?}", r.errors);
        r
    };
    let desk = format!("Synthetic desk {repo}");
    let reply = format!("Synthetic reply {repo}");
    let receipt = format!("Synthetic return {repo} {run} {transport}");
    let result = format!("themes/{run}.theme");
    let check = |name: &str, expected: &str| {
        assert_eq!(fs::read_to_string(profile.join(name)).unwrap(), expected);
    };
    if stage == "seed" {
        assert_eq!(transport, "folder");
        assert!(carrier.manifests(&FIXTURE).is_empty());
        fs::create_dir(profile.join("themes")).unwrap();
        fs::write(profile.join("themes/desk.theme"), &desk).unwrap();
        fs::write(profile.join("themes/peer.theme"), &reply).unwrap();
        sync();
        assert_eq!(carrier.manifests(&FIXTURE).len(), 1);
        return;
    }
    carrier.before().unwrap();
    carrier.check_key(&FIXTURE).unwrap();
    let prior = carrier.manifests(&FIXTURE);
    assert!(!prior.is_empty() && prior.iter().all(|m| m.device != device));
    assert!(!profile.join("themes").exists());
    nus_sync::prefer_incoming(&profile, &FIXTURE).unwrap();
    let first = sync();
    check("themes/desk.theme", &desk);
    check("themes/peer.theme", &reply);
    assert!(first
        .pulled
        .iter()
        .any(|(path, _)| path == "themes/desk.theme"));
    if stage == "receive" {
        assert!(!profile.join(&result).exists());
        fs::write(profile.join(&result), &receipt).unwrap();
        fs::write(profile.join("sync/local-only"), "DO NOT PUBLISH").unwrap();
        sync();
        let published = carrier.manifests(&FIXTURE);
        let m = published.iter().find(|m| m.device == device).unwrap();
        assert!(m.files.contains_key(&result) && !m.files.contains_key("sync/local-only"));
    } else {
        assert_eq!(stage, "verify");
        assert!(first.pulled.iter().any(|(p, from)| p == &result
            && prior
                .iter()
                .any(|m| m.device == *from && m.files.contains_key(&result))));
        check(&result, &receipt);
        assert!(!profile.join("sync/local-only").exists());
    }
    let digest = |value: &str| {
        use sha2::{Digest, Sha256};
        format!("{:x}", Sha256::digest(value.as_bytes()))
    };
    eprintln!(
        "PASS {stage} {transport} {} run {run} input {} reply {}",
        env::consts::OS,
        digest(&desk),
        digest(&receipt)
    );
}

#[test]
#[ignore = "Explicit two-machine delivery of synthetic data only"]
fn delivery() {
    let repo = env::var("NUS_TEST_FORGE_REPO").unwrap();
    let id = repo.strip_prefix("nus-sync-check-").unwrap();
    assert!(id.len() == 16 && id.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f')));
    let stage = env::var("NUS_DELIVERY_STAGE").unwrap();
    assert!(matches!(stage.as_str(), "seed" | "receive" | "verify"));
    let run = env::var("NUS_DELIVERY_RUN").unwrap_or_else(|_| "0".into());
    assert!(run.len() <= 24 && run.bytes().all(|b| b.is_ascii_digit()));
    let root = PathBuf::from(env::var_os("NUS_DELIVERY_FOLDER").unwrap());
    assert!(root.is_absolute() && root.is_dir() && !root.is_symlink());
    assert_eq!(root.file_name().unwrap().to_str(), Some(repo.as_str()));
    if stage == "seed" {
        assert!(fs::read_dir(&root).unwrap().next().is_none());
    } else {
        assert!(run.parse::<u64>().unwrap() > 0);
        let remote = format!("https://github.com/cbassuarez/{repo}.git");
        let tmp = tempfile::tempdir().unwrap();
        let git = Git::new(&remote, &tmp.path().join("clone"));
        exercise("git", &git, &stage, &repo, &run);
    }
    exercise("folder", &Folder { root }, &stage, &repo, &run);
}
