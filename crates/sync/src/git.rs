//! One private working tree per destination. The first remote keeps the
//! historical profile/sync/git path, including any unpublished commits.
use super::{Carrier, Folder, Manifest, KEY_LEN};
use anyhow::{bail, ensure, Result};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub struct Git {
    pub remote: String,
    /// Also use this path for Notes, key rotation, and history.
    pub work: PathBuf,
    pub folder: Folder,
    auth: Option<String>,
}

/// Do not let credentials become part of the clone URL, Git config, or notices.
/// HTTPS and SSH support hosted repos. Local paths also work offline.
pub fn validate_git_remote(remote: &str) -> Result<()> {
    ensure!(
        !remote.trim().is_empty()
            && remote.trim() == remote
            && !remote.starts_with('-')
            && !remote.chars().any(char::is_control),
        "Choose a Git repository"
    );
    if let Some((scheme, rest)) = remote.split_once("://") {
        let host = rest.split('/').next().unwrap_or_default();
        ensure!(
            matches!(scheme, "https" | "ssh" | "file")
                && (!host.is_empty() || scheme == "file")
                && !rest.contains(['?', '#', '\\'])
                && !rest.chars().any(char::is_whitespace)
                && host.split_once('@').is_none_or(|(user, host)| {
                    scheme == "ssh" && !user.contains(':') && !host.contains('@')
                }),
            "Choose an HTTPS or SSH clone URL without credentials"
        );
    } else {
        ensure!(
            !remote.contains("::")
                && !remote.split_once('@').is_some_and(|(user, _)|
                    user.contains(':') && !Path::new(remote).is_absolute()),
            "Choose a Git path or SSH remote without credentials"
        );
    }
    Ok(())
}

// Git for Windows writes forward slashes on clone, but a later set-url
// can preserve native separators. Only local paths use this equivalence.
fn git_path(remote: String) -> String {
    #[cfg(windows)]
    if Path::new(&remote).is_absolute() {
        return remote.replace('\\', "/");
    }
    remote
}

impl Git {
    pub fn new(remote: &str, work: &Path) -> Git {
        Self::with_auth(remote, work, None)
    }

    pub fn with_auth(remote: &str, work: &Path, auth: Option<String>) -> Git {
        // Git writes relative local paths as absolute paths during clone.
        let remote = if validate_git_remote(remote).is_ok()
            && !remote.contains(':')
            && Path::new(remote).is_relative()
        {
            std::path::absolute(remote)
                .ok()
                .and_then(|p| p.into_os_string().into_string().ok())
                .unwrap_or_else(|| remote.to_owned())
        } else {
            remote.to_owned()
        };
        let mut g = Git {
            remote: git_path(remote),
            work: work.to_path_buf(),
            folder: Folder {
                root: work.to_path_buf(),
            },
            auth,
        };
        let id = g.id();
        let mut sibling = work.as_os_str().to_owned();
        sibling.push(format!("-{}", &id[..24]));
        let sibling = PathBuf::from(sibling);
        // A marker keeps an old checkout tied to its destination even if a
        // local configuration changes. For pre-marker clones inspect origin.
        let belongs_elsewhere = if g.work.join(".git").is_dir() {
            match std::fs::read_to_string(g.binding()) {
                Ok(stored) => stored.lines().next() != Some(id.as_str()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    g.origin(false).is_ok_and(|origin| origin != g.remote)
                }
                Err(_) => false, // verification below will return the error
            }
        } else {
            false
        };
        if belongs_elsewhere || sibling.join(".git").is_dir() {
            g.work = sibling.clone();
            g.folder.root = sibling;
        }
        g
    }

    fn id(&self) -> String {
        blake3::hash(self.remote.as_bytes()).to_hex().to_string()
    }

    fn check_contents(&self, key: &[u8; KEY_LEN]) -> Result<()> {
        // Existing NUS repositories may have their own README. For a first
        // publication, require an empty repo or an existing NUS data tree.
        for entry in std::fs::read_dir(&self.work)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == ".git"
                || (entry.file_type()?.is_dir()
                    && matches!(name.len(), 16 | 32)
                    && name.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                continue;
            }
            ensure!(
                !self.folder.manifests(key).is_empty(),
                "Select an empty private repository or your existing NUS profile"
            );
            break;
        }
        Ok(())
    }

    fn binding(&self) -> PathBuf {
        self.work.join(".git/nus-destination")
    }

    fn command(&self, args: &[&str], transfer: bool) -> Result<Command> {
        let mut c = nus_compat::command("git");
        c.current_dir(&self.work)
            // Rebase and autostash also create commits. Never rely on
            // the user's Git identity, signing setup or global config for these.
            .args(["-c", "commit.gpgsign=false"])
            .env("GIT_AUTHOR_NAME", "nus")
            .env("GIT_AUTHOR_EMAIL", "nus@localhost")
            .env("GIT_COMMITTER_NAME", "nus")
            .env("GIT_COMMITTER_EMAIL", "nus@localhost")
            .stdin(Stdio::null())
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .env_remove("GIT_ASKPASS")
            .env_remove("SSH_ASKPASS")
            .env("SSH_ASKPASS_REQUIRE", "never")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_CONFIG_PARAMETERS")
            .env_remove("GIT_CONFIG_COUNT");
        if transfer {
            c.args([
                "-c",
                "credential.interactive=false",
                "-c",
                "core.askPass=",
                "-c",
                "http.followRedirects=false",
                "-c",
                "http.lowSpeedLimit=1",
                "-c",
                "http.lowSpeedTime=30",
            ]);
            if let Some(header) = &self.auth {
                ensure!(
                    self.remote.starts_with("https://") && !header.chars().any(char::is_control),
                    "A forge sign-in requires HTTPS"
                );
                // Runtime config is inherited by the HTTP transport only for
                // this command. Never place a credential on the command line.
                c.args(["-c", "credential.helper="])
                    .env("GIT_CONFIG_COUNT", "2")
                    .env("GIT_CONFIG_KEY_0", "http.extraHeader")
                    .env("GIT_CONFIG_VALUE_0", "")
                    .env(
                        "GIT_CONFIG_KEY_1",
                        format!("http.{}.extraHeader", self.remote),
                    )
                    .env("GIT_CONFIG_VALUE_1", format!("Authorization: {header}"));
            }
        }
        c.args(args);
        Ok(c)
    }

    fn git(&self, args: &[&str]) -> Result<String> {
        let action = args[0];
        let transfer = matches!(action, "fetch" | "push" | "clone" | "ls-remote")
            && !args.contains(&"--get-url");
        let out = self
            .command(args, transfer)?
            .output()
            .map_err(|e| anyhow::anyhow!("git: {e}"))?;
        if !out.status.success() {
            // Remote errors can echo credentials or arbitrary server text.
            let message = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
            let detail = if [
                "authentication",
                "permission denied",
                "could not read username",
                "403",
                "401",
            ]
            .iter()
            .any(|s| message.contains(s))
            {
                "check your sign-in and repository access"
            } else if ["could not resolve", "timed out", "unable to connect"]
                .iter()
                .any(|s| message.contains(s))
            {
                "check your connection and try again"
            } else if message.contains("non-fast-forward") || message.contains("fetch first") {
                "remote changed, try syncing again"
            } else {
                "check the repository and retry"
            };
            bail!("git {action} failed · {detail}");
        }
        Ok(String::from_utf8(out.stdout)?)
    }

    fn origin(&self, push: bool) -> Result<String> {
        let mut args = vec!["remote", "get-url", "--all"];
        if push {
            args.push("--push");
        }
        args.push("origin");
        let origin = self.git(&args)?;
        Ok(git_path(origin.trim_end_matches(['\r', '\n']).to_owned()))
    }

    fn verify(&self, push: bool) -> Result<String> {
        let id = self.id();
        ensure!(
            self.origin(push)? == self.remote,
            "Git destination changed · check the selected repository"
        );
        // Pin the branch selected at clone as well as the endpoint. A changed
        // local HEAD must not redirect pushes, even to the same repository.
        let branch = self
            .git(&["symbolic-ref", "--quiet", "HEAD"])?
            .trim()
            .to_owned();
        ensure!(
            branch.starts_with("refs/heads/"),
            "Choose the original Git branch"
        );
        let binding = format!("{id}\n{branch}");
        match std::fs::read_to_string(self.binding()) {
            Ok(stored) => ensure!(
                stored == binding,
                "The checkout belongs to a different repository or branch"
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !push => {
                use std::io::Write;
                let mut file = tempfile::NamedTempFile::new_in(self.work.join(".git"))?;
                file.write_all(binding.as_bytes())?;
                file.as_file().sync_all()?;
                file.persist_noclobber(self.binding())?;
            }
            Err(e) => return Err(e.into()),
        }
        Ok(branch)
    }
}
impl Carrier for Git {
    fn rotation_root(&self) -> Option<&Path> {
        Some(&self.work)
    }
    fn concurrent_io(&self) -> Option<&(dyn Carrier + Sync)> {
        Some(self)
    }
    fn name(&self) -> String {
        if validate_git_remote(&self.remote).is_ok() {
            format!("git {}", self.remote)
        } else {
            "git".into()
        }
    }
    fn manifests(&self, key: &[u8; KEY_LEN]) -> Vec<Manifest> {
        self.folder.manifests(key)
    }
    fn read(&self, key: &[u8; KEY_LEN], device: &str, rel: &str) -> Option<Vec<u8>> {
        self.folder.read(key, device, rel)
    }
    fn write(
        &self,
        key: &[u8; KEY_LEN],
        device: &str,
        rel: &str,
        plain: &[u8],
    ) -> anyhow::Result<()> {
        self.folder.write(key, device, rel, plain)
    }
    fn write_manifest(&self, key: &[u8; KEY_LEN], m: &Manifest) -> anyhow::Result<()> {
        self.folder.write_manifest(key, m)
    }
    fn check_key(&self, key: &[u8; KEY_LEN]) -> Result<()> {
        self.folder.check_key(key)?;
        self.check_contents(key)
    }
    fn checked_manifests_with_notes(
        &self,
        key: &[u8; KEY_LEN],
        device: &str,
        verify: Option<&super::VerifyNotes<'_>>,
    ) -> Result<Vec<Manifest>> {
        let manifests = self
            .folder
            .checked_manifests_with_notes(key, device, verify)?;
        self.check_contents(key)?;
        Ok(manifests)
    }
    fn before(&self) -> Result<()> {
        validate_git_remote(&self.remote)?;
        if !self.work.join(".git").try_exists()? {
            std::fs::create_dir_all(&self.work)?;
            // Check URL rewrites before sending anything to a new endpoint.
            let resolved = self.git(&["ls-remote", "--get-url", "--", &self.remote])?;
            ensure!(
                resolved.trim_end_matches(['\r', '\n']) == self.remote,
                "Git rewrites this destination · use its final clone URL"
            );
            self.git(&["clone", "--quiet", "--", &self.remote, "."])?;
            self.verify(false)?;
        } else {
            let branch = self.verify(false)?;
            // Check ancestry before rebasing. If two profiles both chose an
            // empty repository, blindly rebasing the rejected first push
            // would combine unrelated encrypted roots on the next retry.
            if let Err(error) = self.git(&["fetch", "--quiet", "origin", &branch]) {
                // Retry a failed first push when the remote still has no HEAD.
                if !self
                    .git(&["ls-remote", "--heads", "origin"])?
                    .trim()
                    .is_empty()
                {
                    return Err(error);
                }
                return Ok(());
            }
            let status = self.git(&["status", "--porcelain=v2", "--branch"])?;
            let changed = "Another profile started using this repository. Your unsent changes are local. Choose a different destination.";
            if status.lines().any(|s| s == "# branch.oid (initial)") {
                // An interrupted first publication can have untracked
                // ciphertext even before the first commit is made.
                ensure!(status.lines().all(|line| line.starts_with("# ")), changed);
                self.git(&["merge", "--quiet", "--ff-only", "FETCH_HEAD"])?;
            } else {
                ensure!(
                    self.git(&["merge-base", "HEAD", "FETCH_HEAD"]).is_ok(),
                    changed
                );
                self.git(&["rebase", "--quiet", "--autostash", "FETCH_HEAD"])?;
            }
        }
        Ok(())
    }

    fn after(&self) -> Result<()> {
        let status = self.git(&["status", "--porcelain=v2", "--branch"])?;
        if status.lines().any(|line| !line.starts_with("# ")) {
            self.git(&["add", "-A"])?;
            self.git(&["commit", "--quiet", "-m", "nus sync"])?;
        } else if status
            .lines()
            .any(|s| s.starts_with("# branch.ab +0 ") || s == "# branch.oid (initial)")
        {
            return Ok(());
        }
        // A clean tree can still have a pending commit. Verify all effective
        // push URLs before a retry, including separate pushurl entries.
        let branch = self.verify(true)?;
        self.git(&["push", "--quiet", "-u", "origin", &format!("HEAD:{branch}")])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_windows_paths_equate_directory_separators() {
        let local = r"C:\users\test\sync.git";
        let expected = if cfg!(windows) {
            "C:/users/test/sync.git"
        } else {
            local
        };
        assert_eq!(git_path(local.into()), expected);
        for other in [
            r"https://example.org/a\b",
            r"git@example.org:a\b",
            r"relative\path",
        ] {
            assert_eq!(git_path(other.into()), other);
        }
    }

    #[test]
    fn only_https_transfers_receive_the_repository_authorization() {
        let temp = tempfile::tempdir().unwrap();
        let url = "https://example.invalid/desk/nus-profile.git";
        let sample = "Basic disposable-sample";
        let git = Git::with_auth(url, temp.path(), Some(sample.into()));
        let transfer = git.command(&["push", "origin"], true).unwrap();
        assert!(!transfer
            .get_args()
            .any(|a| a.to_string_lossy().contains(sample)));
        let env = |cmd: &Command, name: &str| {
            cmd.get_envs()
                .find(|(key, _)| *key == name)
                .and_then(|(_, v)| v)
                .map(|v| v.to_string_lossy().into_owned())
        };
        assert_eq!(
            env(&transfer, "GIT_CONFIG_KEY_1"),
            Some(format!("http.{url}.extraHeader"))
        );
        assert_eq!(
            env(&transfer, "GIT_CONFIG_VALUE_1"),
            Some(format!("Authorization: {sample}"))
        );
        let local = git.command(&["status"], false).unwrap();
        assert!(env(&local, "GIT_CONFIG_VALUE_1").is_none());
        let ssh = Git::with_auth(
            "git@example.invalid:sample.git",
            temp.path(),
            Some(sample.into()),
        );
        assert!(ssh.command(&["pull"], true).is_err());
    }
}
