//! Patch capture deliberately uses a throwaway index. The agent can stage,
//! commit or leave new files untracked and the review still compares every
//! non-ignored file with the pinned base. Never stage in the user's index.
use super::{runner, Result};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{atomic::AtomicBool, Arc};
use tempfile::TempDir;

pub(super) struct Checkout {
    pub original: PathBuf,
    branch: String,
    base: String,
    stop: Arc<AtomicBool>,
    temp: TempDir,
    tree: PathBuf,
    pub cwd: PathBuf,
}

#[derive(PartialEq)]
pub(super) struct Proposal {
    pub patch: String,
    pub paths: Vec<String>,
}

fn git(folder: &Path) -> Command {
    let mut cmd = nus_compat::command("git");
    runner::in_dir(&mut cmd, folder);
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args([
            "--literal-pathspecs",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
        ]);
    cmd
}

fn output(cmd: &mut Command) -> Result<String> {
    runner::git(cmd, "")
}

fn head(folder: &Path) -> Result<String> {
    output(git(folder).args(["rev-parse", "--verify", "HEAD^{commit}"]))
        .map(|v| v.trim().into())
        .map_err(|_| "Work in a copy needs a Git project with a commit.".into())
}

fn branch(folder: &Path) -> Result<String> {
    output(git(folder).args(["rev-parse", "--symbolic-full-name", "HEAD"]))
}

impl Checkout {
    pub fn new(folder: &str, stop: Arc<AtomicBool>) -> Result<Self> {
        let dir = Path::new(folder)
            .canonicalize()
            .map_err(|e| format!("Project folder unavailable. {e}"))?;
        let base = head(&dir)?;
        let root = output(git(&dir).args(["rev-parse", "--show-toplevel"]))?;
        let original = Path::new(root.trim_end_matches(['\n', '\r']))
            .canonicalize()
            .map_err(|e| e.to_string())?;
        let relative = dir
            .strip_prefix(&original)
            .map_err(|_| "Choose a folder in this Git project.")?;
        let temp = tempfile::Builder::new()
            .prefix("nus-task-")
            .tempdir()
            .map_err(|e| e.to_string())?;
        let tree = temp.path().join("project");
        let cwd = tree.join(relative);
        let repo = Self {
            original,
            branch: branch(&dir)?,
            base,
            stop,
            temp,
            tree,
            cwd,
        };
        runner::prepare(
            git(&repo.original)
                .args(["worktree", "add", "--quiet", "--detach"])
                .arg(&repo.tree)
                .arg(&repo.base),
            &repo.stop,
        )?;
        if !repo.cwd.is_dir()
            || !repo
                .cwd
                .canonicalize()
                .map_err(|e| e.to_string())?
                .starts_with(repo.tree.canonicalize().map_err(|e| e.to_string())?)
        {
            return Err(
                "This folder is missing from the committed copy. Start from the project root."
                    .into(),
            );
        }
        Ok(repo)
    }

    fn preparing(&self, cmd: &mut Command) -> Result<String> {
        runner::prepare(cmd, &self.stop)
    }

    fn scratch(&self, dir: &Path) -> Command {
        let mut cmd = git(dir);
        cmd.env("GIT_INDEX_FILE", self.temp.path().join("snapshot-index"));
        cmd
    }

    fn diff(&self, dir: &Path, paths: &[String]) -> Result<String> {
        self.preparing(
            self.scratch(dir)
                .args([
                    "diff",
                    "--no-color",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-renames",
                    "--src-prefix=a/",
                    "--dst-prefix=b/",
                    "--full-index",
                    "--binary",
                    "--ita-invisible-in-index",
                    &self.base,
                    "--",
                ])
                .args(paths),
        )
    }

    pub fn snapshot(&self) -> Result<Proposal> {
        self.preparing(
            self.scratch(&self.tree)
                .args(["read-tree", "--reset", &self.base]),
        )?;
        self.preparing(
            self.scratch(&self.tree)
                .args(["add", "--intent-to-add", "--all", "--"]),
        )?;
        let names = self.preparing(self.scratch(&self.tree).args([
            "diff",
            "--no-renames",
            "--name-only",
            "-z",
            &self.base,
            "--",
        ]))?;
        let paths: Vec<String> = names.split_terminator('\0').map(String::from).collect();
        if paths.len() > 128 || paths.iter().any(|name| name.chars().any(char::is_control)) {
            return Err(
                "This change needs a smaller review or simpler filenames. Inspect the copy.".into(),
            );
        }
        let patch = self.diff(&self.tree, &[])?;
        if patch.len() > 128 * 1024
            || patch.lines().any(|line| {
                line == "GIT binary patch"
                    || (line.contains(" mode ")
                        && (line.ends_with(" 120000") || line.ends_with(" 160000")))
                    || line.starts_with("index ")
                        && (line.ends_with(" 120000") || line.ends_with(" 160000"))
            })
            || patch
                .chars()
                .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t' | '\r'))
        {
            return Err("Inspect the copy manually. Automatic review supports text files up to 128 KiB of changes.".into());
        }
        Ok(Proposal { patch, paths })
    }

    pub fn verify(&self, proposal: &Proposal) -> Result<()> {
        if &self.snapshot()? != proposal {
            return Err(
                "The copy changed after the proposed edit. Inspect it and start again.".into(),
            );
        }
        Ok(())
    }

    pub fn install(&self, proposal: &Proposal, reverse: bool) -> Result<()> {
        if !reverse {
            self.verify(proposal)?;
        }
        let stale = "The original branch or a reviewed file changed. Your edits are untouched.";
        if head(&self.original)? != self.base
            || branch(&self.original)? != self.branch
            || proposal.paths.is_empty()
        {
            return Err(stale.into());
        }
        // Compare only affected paths. Unrelated staged and unstaged edits stay
        // put. Reconstruct the proposal before undo, including newly added files.
        let paths = &proposal.paths;
        if !output(
            git(&self.original)
                .args(["diff", "--cached", "--name-only", &self.base, "--"])
                .args(paths),
        )?
        .is_empty()
        {
            return Err(stale.into());
        }
        output(
            self.scratch(&self.original)
                .args(["read-tree", "--reset", &self.base]),
        )?;
        if reverse {
            output(
                self.scratch(&self.original)
                    .args(["add", "--intent-to-add", "--all", "--force", "--"])
                    .args(paths),
            )?;
        }
        let expected = if reverse { proposal.patch.as_str() } else { "" };
        if self.diff(&self.original, paths)? != expected {
            return Err(stale.into());
        }
        // No --reject or --3way. A failed applicability check must not
        // leave the person with a partial change or a modified index.
        let mut apply = git(&self.original);
        apply.args(["apply", "--whitespace=nowarn"]);
        if reverse {
            apply.arg("--reverse");
        }
        runner::git(&mut apply, &proposal.patch)?;
        Ok(())
    }

    pub fn release(&self) {
        if self.tree.exists() {
            let _ = output(
                git(&self.original)
                    .args(["worktree", "remove", "--force"])
                    .arg(&self.tree),
            );
        }
    }
}

impl Drop for Checkout {
    fn drop(&mut self) {
        self.release();
    }
}
