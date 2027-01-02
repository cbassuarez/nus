//! Explicit macOS live check. The GitHub App mode starts a fresh user
//! authorization. Only the two CLI modes may use an existing gh login.
//! The only supported destinations are an existing private GitHub fixture
//! and a newly created iCloud Drive test folder.
//! See the opt-in command in scripts/notes-sync-check/PROFILE_ACCOUNT.md.
#![cfg(target_os = "macos")]
#![allow(dead_code)]

#[path = "../../../spikes/composite/src/forge.rs"]
mod forge;
#[path = "../../../spikes/composite/src/protected_state.rs"]
mod protected_state;
mod private {
    pub fn enabled() -> bool {
        false
    }
}

use nus_sync::{Carrier, Git};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const USER: &str = "cbassuarez";
const OPT: &str = "NUS_PROFILE_ACCOUNT_CHECK";
const REPO_ENV: &str = "NUS_TEST_FORGE_REPO";
const STAGE: &str = "NUS_PROFILE_ACCOUNT_STAGE";
const DESK: &str = "themes/desk.theme";
const PEER: &str = "themes/peer.theme";
const DESK_AFTER: &str = "themes/desk-after-restart.theme";
const PEER_AFTER: &str = "themes/peer-after-restart.theme";
const PREFIX: &str = "nus-account-check-";
const APP_ID: &str = "NUS_GITHUB_APP_CLIENT_ID";
const ICLOUD_RUN: &str = "NUS_ICLOUD_RUN";
const ICLOUD_FOLDER: &str = "NUS_PROFILE_ACCOUNT_CLOUD_FOLDER";
const DRIVE: &str = "Library/Mobile Documents/com~apple~CloudDocs";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Read,
    Publish,
    App,
    ICloud,
    Keychain,
}

fn parse_mode(value: &str, public_id: Option<&str>) -> Result<Mode, &'static str> {
    match value {
        "github-read" => Ok(Mode::Read),
        "github-publish" => Ok(Mode::Publish),
        "keychain" => Ok(Mode::Keychain),
        "icloud" => Ok(Mode::ICloud),
        "github-app" => {
            let id = public_id.ok_or("Set NUS_GITHUB_APP_CLIENT_ID to the public client ID.")?;
            if !(8..=64).contains(&id.len())
                || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.')
            {
                return Err("Invalid GitHub App public client ID.");
            }
            Ok(Mode::App)
        }
        _ => Err("Explicit NUS_PROFILE_ACCOUNT_CHECK opt-in required"),
    }
}

fn mode() -> Mode {
    parse_mode(
        &env::var(OPT).unwrap_or_default(),
        env::var(APP_ID).ok().as_deref(),
    )
    .unwrap()
}

// GitHub's short user-facing code is the only challenge to display.
// Keep the device code, response and account credentials inside NUS.
fn approval(
    phase: &forge::Phase,
    shown: &mut bool,
    expired: bool,
    display: impl FnOnce(&str, &str),
) -> Result<bool, &'static str> {
    if expired {
        return Err("GitHub device authorization timed out.");
    }
    match phase {
        forge::Phase::Code { user_code, uri } if !*shown => {
            if uri.trim_end_matches('/') != "https://github.com/login/device"
                || !(5..=32).contains(&user_code.len())
                || !user_code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return Err("Unexpected GitHub authorization instructions.");
            }
            display(uri, user_code);
            *shown = true;
        }
        forge::Phase::Done(_) if *shown => return Ok(true),
        forge::Phase::Done(_) => return Err("Missing fresh device authorization."),
        forge::Phase::Failed(reason) => return Err(match reason.as_str() {
            "you said no on github" | "cancelled" => "GitHub device authorization declined.",
            "the code expired · try again" => "GitHub device authorization timed out.",
            "device_flow_disabled" => "Enable device flow on the GitHub App.",
            _ if !*shown => "GitHub could not start device flow. Check the public client ID and device-flow setting.",
            _ => "GitHub sign-in failed. Check the account, App installation and private repository access.",
        }),
        _ => {}
    }
    Ok(false)
}

fn fresh_flow(role: &str) -> forge::Flow {
    let id = env::var(APP_ID).unwrap();
    assert!(forge::client_id().as_deref() == Some(id.as_str()));
    let flow = forge::connect_device(&id, false);
    let mut shown = false;
    let start = Instant::now();
    loop {
        let phase = flow.phase();
        match approval(
            &phase,
            &mut shown,
            start.elapsed() >= Duration::from_secs(1020),
            |uri, code| {
                eprintln!(
                    "GitHub App approval on {role} for {USER}/{} · visit {uri} and enter {code}",
                    forge::REPO
                );
            },
        ) {
            Ok(true) => return flow,
            Ok(false) => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => {
                flow.cancel();
                panic!("{e}");
            }
        }
    }
}

#[test]
fn app_mode_requires_its_own_public_id() {
    assert!(parse_mode("github-app", None).is_err());
    assert!(parse_mode("github-app", Some("")).is_err());
    assert!(parse_mode("github-app", Some("not a client id")).is_err());
    assert!(parse_mode("github", Some("Iv1.abcdef1234567890")).is_err());
    assert_eq!(
        parse_mode("github-app", Some("Iv1.abcdef1234567890")),
        Ok(Mode::App)
    );
}

#[test]
fn fresh_approval_must_follow_a_single_challenge() {
    let mut shown = false;
    let code = forge::Phase::Code {
        user_code: "ABCD-EFGH".into(),
        uri: "https://github.com/login/device".into(),
    };
    let done = forge::Phase::Done(forge::Forge {
        kind: forge::Kind::GitHub,
        host: "https://github.com".into(),
        user: "fixture".into(),
        repo: "nus-sync-check-abcdef1234567890".into(),
        clone_url: "https://github.com/fixture/nus-sync-check-abcdef1234567890.git".into(),
    });
    let never = |_: &str, _: &str| panic!("unexpected approval prompt");
    assert!(approval(&done, &mut shown, false, never).is_err());
    assert_eq!(
        approval(&code, &mut shown, false, |uri, value| {
            assert_eq!(uri, "https://github.com/login/device");
            assert_eq!(value, "ABCD-EFGH");
        }),
        Ok(false)
    );
    assert_eq!(approval(&code, &mut shown, false, never), Ok(false));
    assert_eq!(
        approval(&forge::Phase::Verifying, &mut shown, false, never),
        Ok(false)
    );
    assert_eq!(approval(&done, &mut shown, false, never), Ok(true));
}

#[test]
fn invalid_denied_and_stalled_approvals_fail_closed() {
    let never = |_: &str, _: &str| panic!("unexpected approval prompt");
    for (reason, expected) in [
        ("device_flow_disabled", "Enable device flow"),
        ("you said no on github", "declined"),
        ("the code expired · try again", "timed out"),
    ] {
        let message = approval(
            &forge::Phase::Failed(reason.into()),
            &mut false,
            false,
            never,
        )
        .unwrap_err();
        assert!(message.contains(expected));
    }
    let code = forge::Phase::Code {
        user_code: "ABCD-EFGH".into(),
        uri: "https://other.invalid/login/device".into(),
    };
    assert!(approval(&code, &mut false, false, never).is_err());
    assert!(approval(&forge::Phase::Starting, &mut false, true, never).is_err());
}

fn valid_fixture(name: &str) -> bool {
    name.strip_prefix("nus-sync-check-").is_some_and(|id| {
        id.len() == 16 && id.bytes().all(|b| matches!(b, b'a'..=b'f' | b'0'..=b'9'))
    })
}

#[test]
fn fixture_scope() {
    assert!(valid_fixture("nus-sync-check-a061224dbef87100"));
    for bad in [
        "nus-profile",
        "nus-sync-check-",
        "nus-sync-check-a061224dbef87100/other",
        "nus-sync-check-a061224dbef8710X",
    ] {
        assert!(!valid_fixture(bad));
    }
}

// The parent owns the temporary directory and is responsible for removing
// exactly the Keychain credentials it provisioned, even if a child fails.
struct Native {
    profile: PathBuf,
    marker: String,
    live: bool,
}

impl Native {
    fn create(root: &Path, role: &str, key: &[u8; 32]) -> Self {
        let item = Self::empty(root, role);
        let path = item.profile.join("sync/key");
        protected_state::write(&path, nus_sync::encode_key(key).as_bytes()).unwrap();
        assert!(fs::read(&path).unwrap().starts_with(b"NUSENC01"));
        item
    }

    fn empty(root: &Path, role: &str) -> Self {
        let profile = root.join(role).join("profile");
        fs::create_dir(profile.parent().unwrap()).unwrap();
        fs::create_dir(&profile).unwrap();
        assert_eq!(profile.canonicalize().unwrap(), profile);
        let created = nus_vault::available(&profile);
        let marker = nus_vault::key_identifier(&profile)
            .unwrap()
            .unwrap_or_else(|| {
                panic!("Native vault did not create its marker: {created:?}");
            });
        let item = Self {
            profile,
            marker,
            live: true,
        };
        created.unwrap();
        fs::create_dir(item.profile.join("sync")).unwrap();
        fs::write(item.profile.join("sync/device"), format!("Fixture {role}")).unwrap();
        item
    }

    fn erase(&mut self) -> io::Result<()> {
        if self.live {
            if self.profile.canonicalize()? != self.profile
                || nus_vault::key_identifier(&self.profile)?.as_ref() != Some(&self.marker)
            {
                return Err(io::Error::other(
                    "Unexpected test profile, refusing deletion",
                ));
            }
            nus_vault::erase_key(&self.profile)?;
            self.live = false;
        }
        Ok(())
    }

    fn run(&self, stage: &str) {
        self.run_with_recovery(stage, None);
    }

    fn run_with_recovery(&self, stage: &str, recovery: Option<&str>) {
        let mut command = Command::new(env::current_exe().unwrap());
        let mode = mode();
        assert_eq!(
            recovery.is_some(),
            matches!(mode, Mode::App | Mode::ICloud) && stage == "join"
        );
        // The native probe has no network path. Give the actual worker an
        // empty HOME and the fixture's vault over NUS's private stdin pipe.
        let probe = matches!(stage, "reopen" | "reopen-peer" | "empty-peer");
        let isolated = matches!(mode, Mode::App | Mode::ICloud | Mode::Keychain) && !probe;
        if isolated {
            self.run(if stage == "join" {
                "empty-peer"
            } else if self.profile.ends_with("peer/profile") {
                "reopen-peer"
            } else {
                "reopen"
            });
            // No inherited gh login, credential helper, .netrc, or token.
            command
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", self.profile.parent().unwrap())
                .env("TMPDIR", env::temp_dir())
                .env(OPT, env::var(OPT).unwrap());
            if mode == Mode::App {
                command
                    .env(APP_ID, env::var(APP_ID).unwrap())
                    .env(REPO_ENV, forge::REPO);
            } else if mode == Mode::ICloud {
                // Resolve from the native parent's real home, never from the
                // worker's disposable HOME or a caller-supplied target path.
                command
                    .env(ICLOUD_RUN, env::var(ICLOUD_RUN).unwrap())
                    .env(ICLOUD_FOLDER, icloud_destination());
            }
        } else if probe {
            command.env(OPT, "keychain");
        }
        command
            .args([
                "--ignored",
                "--exact",
                if probe || mode == Mode::Keychain {
                    "app_keychain"
                } else if mode == Mode::ICloud {
                    "icloud_restart"
                } else {
                    "github"
                },
                "--nocapture",
                "--test-threads=1",
            ])
            .current_dir(self.profile.parent().unwrap())
            .env(STAGE, stage)
            .env("NUS_PROFILE_ACCOUNT_MARKER", &self.marker)
            .env("GH_PROMPT_DISABLED", "1")
            .stdin(Stdio::null())
            .stderr(Stdio::inherit());
        // The CLI modes also exclude environment credentials, trace
        // output, global helpers and prompt programs.
        for (name, _) in env::vars_os() {
            let key = name.to_string_lossy();
            if key.starts_with("GIT_")
                || key == "GH_TOKEN"
                || key == "GITHUB_TOKEN"
                || key == "GH_DEBUG"
            {
                command.env_remove(name);
            }
        }
        command
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        let mut peer = matches!(stage, "fresh-reply" | "handoff").then(|| {
            let root = self.profile.parent().unwrap().parent().unwrap();
            let text = protected_state::read_text(&self.profile.join("sync/key")).unwrap();
            let peer = Self::create(root, "peer", &nus_sync::decode_key(&text).unwrap());
            assert_ne!(peer.marker, self.marker);
            peer
        });
        let result = if isolated {
            let mut child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut pipe = child.stdin.take().unwrap();
            for fixture in std::iter::once(self).chain(peer.iter()) {
                nus_vault::key_for_child(&fixture.profile)
                    .unwrap()
                    .write_to(&mut pipe)
                    .unwrap();
            }
            if let Some(words) = recovery {
                // A one-off synthetic paper-key handoff. Never copy a forge
                // credential, include the words in a command or log the pipe.
                use std::io::Write;
                pipe.write_all(words.as_bytes()).unwrap();
            }
            drop(pipe);
            child.wait_with_output().unwrap()
        } else {
            command.output().unwrap()
        };
        if let Some(peer) = &mut peer {
            peer.erase().unwrap();
        }
        assert!(
            result.status.success()
                && String::from_utf8_lossy(&result.stdout)
                    .lines()
                    .any(|s| s == format!("verified {stage}")),
            "Failed isolated profile stage {stage}"
        );
        eprintln!("PASS {stage}");
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        if let Err(e) = self.erase() {
            eprintln!("Temporary Keychain cleanup failed: {e}");
        }
    }
}

fn child(stage: &str, mode: Mode) {
    let publish = mode != Mode::Read;
    let role = match (mode, stage) {
        (Mode::Keychain, "reopen" | "handoff")
        | (Mode::App | Mode::Read | Mode::Publish, "connect")
        | (Mode::Read, "read")
        | (Mode::Publish | Mode::App, "publish" | "return")
        | (Mode::App, "fresh-reply" | "receive" | "desk-after" | "desk-check")
        | (Mode::ICloud, "publish" | "receive" | "desk-after" | "desk-check") => "desk",
        (Mode::Publish | Mode::App | Mode::ICloud, "join" | "reply")
        | (Mode::Keychain, "empty-peer" | "reopen-peer")
        | (Mode::App | Mode::ICloud, "peer-after" | "peer-check") => "peer",
        _ => panic!("Unexpected stage"),
    };
    let dir = env::current_dir().unwrap().canonicalize().unwrap();
    let root = dir.parent().unwrap();
    assert_eq!(
        root.parent().unwrap(),
        env::temp_dir().canonicalize().unwrap()
    );
    assert!(root
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with(PREFIX));
    assert_eq!(dir, root.join(role));
    let profile = dir.join("profile");
    assert_eq!(profile.canonicalize().unwrap(), profile);
    let marker = nus_vault::key_identifier(&profile).unwrap().unwrap();
    assert!(marker == env::var("NUS_PROFILE_ACCOUNT_MARKER").unwrap());
    let isolated = matches!(mode, Mode::App | Mode::ICloud | Mode::Keychain)
        && !matches!(stage, "reopen" | "reopen-peer" | "empty-peer");
    if isolated {
        assert_eq!(PathBuf::from(env::var_os("HOME").unwrap()), dir);
        nus_vault::receive_child_key(&profile, io::stdin().lock()).unwrap();
    }
    let key_file = profile.join("sync/key");
    if stage == "empty-peer" {
        assert!(!key_file.exists() && !profile.join("sync/forge.token").exists());
        nus_vault::available(&profile).unwrap();
        println!("\nverified {stage}");
        return;
    }
    let recovering = matches!(mode, Mode::App | Mode::ICloud) && stage == "join";
    let key = if recovering {
        use std::io::Read;
        assert!(!key_file.exists());
        let mut words = String::new();
        io::stdin()
            .lock()
            .take(512)
            .read_to_string(&mut words)
            .unwrap();
        assert_eq!(words.split_whitespace().count(), 24);
        nus_sync::decode_any(&words).expect("Could not recover the fixture")
    } else {
        nus_sync::decode_key(&protected_state::read_text(&key_file).unwrap()).unwrap()
    };
    let fresh = matches!(stage, "fresh-reply" | "handoff").then(|| {
        let peer = root.join("peer/profile");
        assert_eq!(peer.canonicalize().unwrap(), peer);
        nus_vault::receive_child_key(&peer, io::stdin().lock()).unwrap();
        let text = protected_state::read_text(&peer.join("sync/key")).unwrap();
        assert!(nus_sync::decode_key(&text) == Some(key));
        peer
    });
    if mode == Mode::Keychain {
        if profile.join("sync/forge.token").exists() {
            // This local read never triggers token refresh or connects to Git.
            assert!(forge::token().is_some());
        }
        println!("\nverified {stage}");
        return;
    }
    if mode == Mode::ICloud {
        let path = PathBuf::from(env::var_os(ICLOUD_FOLDER).unwrap());
        let name = icloud_name();
        assert!(path.is_absolute() && path.ends_with(Path::new(DRIVE).join(&name)));
        assert_eq!(path.canonicalize().unwrap(), path);
        assert!(path.is_dir() && !path.is_symlink());
        let folder = nus_sync::Folder { root: path };
        assert!(!profile.join("sync/forge.token").exists());
        if recovering {
            assert_eq!(
                nus_sync::enrollment::inspect(&folder.root, &key).unwrap(),
                1
            );
            confirm_recovery(&profile, &key, &folder);
        } else {
            exercise_transfer(stage, &profile, &key, &folder, &name, true);
        }
        println!("\nverified {stage}");
        return;
    }
    let repo = forge::REPO;
    let remote = format!("https://github.com/{USER}/{repo}.git");
    let dir = profile.join("sync");
    let token = dir.join("forge.token");
    if matches!(stage, "connect" | "join") {
        assert!(forge::load().is_none() && !token.exists());
        let flow = if mode == Mode::App {
            fresh_flow(role)
        } else {
            forge::check_existing_github_account().unwrap()
        };
        let label = match flow.phase() {
            forge::Phase::Done(f) => f,
            forge::Phase::Failed(reason) => panic!("Could not verify private fixture: {reason}"),
            _ => panic!("Account did not finish connecting"),
        };
        assert_eq!(label.user, USER);
        assert_eq!(label.clone_url, remote);
        assert_eq!(label.repo, repo);
        assert!(!token.exists() && forge::load().is_none());
        assert!(flow
            .pending_auth("https://github.com/other/fixture.git")
            .is_err());
        let git = Git::with_auth(
            &remote,
            &dir.join("git"),
            Some(flow.pending_auth(&remote).unwrap()),
        );
        git.before().unwrap();
        if publish && stage == "connect" {
            let refs = Command::new("git")
                .args(["for-each-ref", "--format=%(refname)"])
                .current_dir(&git.work)
                .output()
                .unwrap();
            assert!(
                refs.status.success() && refs.stdout.is_empty(),
                "Use a completely empty fixture"
            );
        }
        if publish {
            git.check_key(&key).unwrap();
        }
        if recovering {
            confirm_recovery(&profile, &key, &git);
        }
        assert!(!token.exists() && forge::load().is_none());
        flow.commit().unwrap();
        assert!(fs::read(&token).unwrap().starts_with(b"NUSENC01"));
        assert!(forge::load().as_ref() == Some(&label));
        assert!(forge::sync_auth(&remote).unwrap().unwrap() == flow.pending_auth(&remote).unwrap());
    } else {
        assert!(forge::sync_auth("https://github.com/other/fixture.git")
            .unwrap()
            .is_none());
        if mode == Mode::App && matches!(stage, "publish" | "reply") {
            forge::check_github_app_refresh(&remote).unwrap();
            eprintln!("PASS renewed GitHub App credentials and verified sealed replacement");
        }
        let auth = forge::sync_auth(&remote)
            .unwrap()
            .expect("Expected a sealed account");
        // Only the original one-approval test uses a second checkout
        // through the desk account. github_restart always uses each
        // profile's own independent authorization.
        let profile = fresh.as_ref().unwrap_or(&profile);
        let git = Git::with_auth(&remote, &profile.join("sync/git"), Some(auth));
        if stage == "read" {
            git.before().unwrap();
        } else {
            assert!(publish);
            exercise_transfer(stage, profile, &key, &git, repo, false);
        }
        let cfg = fs::read_to_string(git.work.join(".git/config"))
            .unwrap()
            .to_lowercase();
        assert!(!cfg.contains("authorization") && !cfg.contains("extraheader"));
        if let Some(peer) = &fresh {
            assert!(!peer.join("sync/forge.token").exists());
        } else if stage != "publish"
            && !(mode == Mode::App
                && matches!(stage, "receive" | "reply" | "desk-after" | "peer-after"))
        {
            forge::forget().unwrap();
            assert!(forge::load().is_none() && !token.exists());
            assert!(forge::sync_auth(&remote).unwrap().is_none());
        }
    }
    println!("\nverified {stage}");
}

fn confirm_recovery(profile: &Path, key: &[u8; 32], carrier: &dyn Carrier) {
    let manifests = carrier.manifests(key);
    assert_eq!(manifests.len(), 1);
    assert!(manifests[0].files.contains_key(DESK));
    let key_file = profile.join("sync/key");
    assert!(!key_file.exists());
    protected_state::write(&key_file, nus_sync::encode_key(key).as_bytes()).unwrap();
    assert!(fs::read(&key_file).unwrap().starts_with(b"NUSENC01"));
    nus_sync::prefer_incoming(profile, key).unwrap();
}

fn exercise_transfer(
    stage: &str,
    profile: &Path,
    key: &[u8; 32],
    carrier: &dyn Carrier,
    repo: &str,
    with_identity: bool,
) {
    let device = nus_sync::enrollment::device_id(profile).unwrap();
    let identity = br#"{"name":"Orion Studio","face":"Initial","created":"2027-01-01"}"#;
    let verify_identity = || {
        if with_identity {
            let me = fs::read(profile.join("me.json")).unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&me).unwrap(),
                serde_json::from_slice::<serde_json::Value>(identity).unwrap()
            );
        }
    };
    let sync = || {
        let report = nus_sync::exchange(profile, &device, key, false, &[carrier]);
        assert!(
            report.errors.is_empty(),
            "Profile exchange failed: {:?}",
            report.errors
        );
        assert!(report.kept.is_empty());
        report
    };
    let first = format!("Synthetic desk {repo}");
    let reply = format!("Synthetic reply {repo}");
    let after = format!("Desk after restart {repo}");
    let answer = format!("Peer after restart {repo}");
    let verify_first_round = || {
        verify_identity();
        assert_eq!(fs::read_to_string(profile.join(DESK)).unwrap(), first);
        assert_eq!(fs::read_to_string(profile.join(PEER)).unwrap(), reply);
    };
    match stage {
        "publish" => {
            fs::create_dir(profile.join("themes")).unwrap();
            fs::write(profile.join(DESK), &first).unwrap();
            if with_identity {
                assert!(carrier.manifests(key).is_empty());
                fs::write(profile.join("me.json"), identity).unwrap();
            }
            sync();
            assert_eq!(carrier.manifests(key).len(), 1);
        }
        "reply" | "fresh-reply" => {
            assert!(!profile.join(DESK).exists());
            sync();
            verify_identity();
            assert_eq!(fs::read_to_string(profile.join(DESK)).unwrap(), first);
            fs::write(profile.join(PEER), &reply).unwrap();
            sync();
            assert_eq!(carrier.manifests(key).len(), 2);
        }
        "return" | "receive" => {
            assert!(!profile.join(PEER).exists());
            sync();
            verify_first_round();
            assert_eq!(carrier.manifests(key).len(), 2);
        }
        "desk-after" => {
            verify_first_round();
            fs::write(profile.join(DESK_AFTER), &after).unwrap();
            assert!(sync().pushed.iter().any(|p| p == DESK_AFTER));
        }
        "peer-after" => {
            verify_first_round();
            assert!(!profile.join(DESK_AFTER).exists());
            assert!(sync().pulled.iter().any(|(p, _)| p == DESK_AFTER));
            assert_eq!(fs::read_to_string(profile.join(DESK_AFTER)).unwrap(), after);
            fs::write(profile.join(PEER_AFTER), &answer).unwrap();
            assert!(sync().pushed.iter().any(|p| p == PEER_AFTER));
        }
        "desk-check" | "peer-check" => {
            verify_first_round();
            if stage == "desk-check" {
                assert!(!profile.join(PEER_AFTER).exists());
                assert!(sync().pulled.iter().any(|(p, _)| p == PEER_AFTER));
            }
            assert_eq!(fs::read_to_string(profile.join(DESK_AFTER)).unwrap(), after);
            assert_eq!(
                fs::read_to_string(profile.join(PEER_AFTER)).unwrap(),
                answer
            );
            let idle = sync();
            assert!(idle.pulled.is_empty() && idle.pushed.is_empty());
            let manifests = carrier.manifests(key);
            assert_eq!(manifests.len(), 2);
            for m in &manifests {
                if with_identity {
                    assert!(m.files.contains_key("me.json"));
                }
                for path in [DESK, PEER, DESK_AFTER, PEER_AFTER] {
                    assert!(m.files.contains_key(path));
                }
            }
        }
        _ => unreachable!(),
    }
}

#[test]
#[ignore = "Synthetic Keychain-only test. Requires NUS_PROFILE_ACCOUNT_CHECK=keychain"]
fn app_keychain() {
    assert_eq!(mode(), Mode::Keychain);
    if let Ok(stage) = env::var(STAGE) {
        return child(&stage, Mode::Keychain);
    }
    let tmp = tempfile::Builder::new().prefix(PREFIX).tempdir().unwrap();
    let mut desk = Native::create(
        &tmp.path().canonicalize().unwrap(),
        "desk",
        &nus_sync::new_key(),
    );
    desk.run("handoff");
    desk.erase().unwrap();
    assert!(protected_state::read(&desk.profile.join("sync/key")).is_err());
}

fn icloud_name() -> String {
    let run = env::var(ICLOUD_RUN).expect("Set NUS_ICLOUD_RUN to 16 lowercase hex digits");
    let name = format!("nus-sync-check-{run}");
    assert!(valid_fixture(&name), "Expected 16 lowercase hex digits");
    name
}

fn icloud_destination() -> PathBuf {
    let drive = PathBuf::from(env::var_os("HOME").unwrap()).join(DRIVE);
    assert!(drive.is_absolute() && drive.is_dir() && !drive.is_symlink());
    drive.canonicalize().unwrap().join(icloud_name())
}

// The final ciphertext can be independently downloaded and hash-checked
// after deleting the two ephemeral OS credentials. Never emit key material.
fn cloud_inventory(desk: &Native) {
    use sha2::{Digest, Sha256};
    let folder = nus_sync::Folder {
        root: icloud_destination(),
    };
    let text = protected_state::read_text(&desk.profile.join("sync/key")).unwrap();
    let key = nus_sync::decode_key(&text).unwrap();
    let manifests = folder.manifests(&key);
    assert_eq!(manifests.len(), 2);
    let mut paths = std::collections::BTreeSet::new();
    for manifest in manifests {
        for name in ["me.json", DESK, PEER, DESK_AFTER, PEER_AFTER] {
            assert!(manifest.files.contains_key(name));
            let path = PathBuf::from(nus_sync::carrier_path(&key, &manifest.device, name));
            paths.insert(path.with_file_name("manifest.enc"));
            paths.insert(path);
        }
    }
    assert_eq!(paths.len(), 12);
    for path in paths {
        let file = folder.root.join(&path);
        assert_eq!(file.canonicalize().unwrap(), file);
        assert!(file.is_file() && file.metadata().unwrap().len() < 1_048_576);
        let digest = Sha256::digest(fs::read(&file).unwrap());
        eprintln!("ICLOUD_SHA256 {digest:x}  {}", path.display());
    }
}

fn restart_roundtrip(cloud: bool) {
    let tmp = tempfile::Builder::new().prefix(PREFIX).tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut desk = Native::create(&root, "desk", &nus_sync::new_key());
    if !cloud {
        desk.run("connect");
    }
    desk.run("publish");
    let mut peer = Native::empty(&root, "peer");
    assert_ne!(peer.marker, desk.marker);
    {
        let text = protected_state::read_text(&desk.profile.join("sync/key")).unwrap();
        let words = nus_sync::paper_key(&nus_sync::decode_key(&text).unwrap());
        peer.run_with_recovery("join", Some(&words));
    }
    peer.run("reply");
    desk.run("receive");
    let ids = || {
        [
            nus_sync::enrollment::device_id(&desk.profile).unwrap(),
            nus_sync::enrollment::device_id(&peer.profile).unwrap(),
        ]
    };
    let first = ids();
    assert_ne!(first[0], first[1]);
    desk.run("desk-after");
    peer.run("peer-after");
    desk.run("desk-check");
    peer.run("peer-check");
    assert_eq!(ids(), first);
    if cloud {
        cloud_inventory(&desk);
    }
    for fixture in [&mut peer, &mut desk] {
        fixture.erase().unwrap();
        assert!(protected_state::read(&fixture.profile.join("sync/key")).is_err());
    }
}

#[test]
#[ignore = "Creates a new synthetic NUS folder in iCloud Drive for independent verification"]
fn icloud_restart() {
    assert_eq!(mode(), Mode::ICloud);
    if let Ok(stage) = env::var(STAGE) {
        return child(&stage, Mode::ICloud);
    }
    assert!(env::var_os(ICLOUD_FOLDER).is_none());
    let path = icloud_destination();
    fs::create_dir(&path).expect("Refusing to reuse an existing folder");
    eprintln!("iCloud Drive fixture {}", icloud_name());
    restart_roundtrip(true);
    eprintln!("PASS iCloud folder, recovery, identity, two bidirectional exchanges, fresh Keychain processes and local cleanup. Verify the retained folder via an independent client.");
}

#[test]
#[ignore = "Two independent GitHub App approvals on a new empty private fixture"]
fn github_restart() {
    assert_eq!(mode(), Mode::App);
    assert!(env::var_os(STAGE).is_none());
    assert!(valid_fixture(forge::REPO) && env::var(REPO_ENV).as_deref() == Ok(forge::REPO));
    restart_roundtrip(false);
    eprintln!("PASS two GitHub App approvals, recovery, two bidirectional exchanges, fresh Keychain processes and cleanup for {USER}/{}", forge::REPO);
}

#[test]
#[ignore = "Explicit hosted GitHub + Keychain test, requires dedicated test repository"]
fn github() {
    assert!(
        valid_fixture(forge::REPO) && env::var(REPO_ENV).as_deref() == Ok(forge::REPO),
        "Set NUS_TEST_FORGE_REPO to nus-sync-check-<16 lowercase hex>"
    );
    let mode = mode();
    assert!(!matches!(mode, Mode::Keychain | Mode::ICloud));
    if let Ok(stage) = env::var(STAGE) {
        return child(&stage, mode);
    }
    let tmp = tempfile::Builder::new().prefix(PREFIX).tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    // Public interoperability data for the optional second-machine check.
    // This seed is only for synthetic fixtures. Keychain vault keys are
    // independently provisioned by the OS, including in publish mode.
    let key = if mode == Mode::Publish {
        *b"nus-fixture-not-a-secret-0000000"
    } else {
        nus_sync::new_key()
    };
    let mut desk = Native::create(&root, "desk", &key);
    desk.run("connect");
    match mode {
        Mode::Publish => {
            desk.run("publish");
            let mut peer = Native::create(&root, "peer", &key);
            assert!(peer.marker != desk.marker);
            peer.run("join");
            peer.run("reply");
            desk.run("return");
            peer.erase().unwrap();
        }
        Mode::Read => desk.run("read"),
        Mode::Keychain | Mode::ICloud => unreachable!(),
        Mode::App => {
            desk.run("publish");
            desk.run("fresh-reply");
            desk.run("return");
        }
    }
    desk.erase().unwrap();
    assert!(protected_state::read(&desk.profile.join("sync/key")).is_err());
    eprintln!(
        "PASS native Keychain cleanup and GitHub {} for {USER}/{}",
        match mode {
            Mode::Publish => "two-profile round trip",
            Mode::Read => "read-only sign-in",
            Mode::App => "App device flow, refresh and round trip",
            Mode::Keychain | Mode::ICloud => unreachable!(),
        },
        forge::REPO
    );
}
