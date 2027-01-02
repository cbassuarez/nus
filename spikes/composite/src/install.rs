//! Where a copy of nus keeps its profile. Every copy of a channel shares one
//! (`installs/<channel>/shared`): rebuilds, redownloads and moved bundles
//! come back to the same settings, sessions and sign-ins. The profile lock
//! lets one copy in at a time; the compatibility contract snapshots it
//! before a newer version upgrades it and refuses an older one.
//!
//! A copy can keep a profile of its own instead (Settings · Updates ·
//! PROFILE): its identity is listed in `installs/<channel>/separate`, and
//! it gets `installs/<channel>/<identity>` as before — fresh, with an offer
//! to import. Channels never share: Current, Preview and Development keep
//! separate profiles by contract.
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The shared profile's folder name inside a channel.
const SHARED: &str = "shared";

/// Where this copy's profile was placed at launch.
#[derive(Clone, Debug)]
pub struct Placement {
    pub channel_root: PathBuf,
    pub identity: String,
    pub root: PathBuf,
    pub separate: bool,
}

static PLACED: OnceLock<Placement> = OnceLock::new();

/// This copy's placement, when it was placed (a bundle or package launch).
pub fn placement() -> Option<&'static Placement> {
    PLACED.get()
}

/// Stable across launches and moving an app on the same volume; a replacement
/// bundle has a new filesystem identity, even when its version is unchanged.
#[cfg(target_os = "macos")]
pub fn bundle_root(base: &Path, bundle: &Path) -> std::io::Result<PathBuf> {
    let identity=bundle_identity(bundle)?;
    let channel = nus_compat::Channel::for_version(env!("NUS_BUILD_VERSION")).directory();
    place(base, channel, &identity)
}
#[cfg(target_os="macos")]
fn bundle_identity(bundle:&Path)->std::io::Result<String>{
    use std::os::macos::fs::MetadataExt;
    let m = std::fs::metadata(bundle)?;
    let identity = format!("{:x}-{:x}-{:x}-{:x}", m.st_dev(), m.st_ino(), m.st_birthtime(), m.st_birthtime_nsec());
    Ok(identity)
}

#[cfg(not(target_os = "macos"))]
pub fn package_root(base: &Path, exe: &Path) -> std::io::Result<PathBuf> {
    let channel = nus_compat::Channel::for_version(env!("NUS_BUILD_VERSION")).directory();
    let identity = if installed_here(&base.join("installs").join(channel), exe) { INSTALLED.into() } else { package_identity(exe)? };
    place(base, channel, &identity)
}

/// The Windows installer always installs a channel to one fixed folder and
/// records it here. That copy is the same installation across installer
/// upgrades and in-app updates, so it keeps one profile; a portable copy is
/// still identified by its files.
const INSTALLED: &str = "installed";
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn installed_here(channel_root: &Path, exe: &Path) -> bool {
    let Ok(recorded) = std::fs::read_to_string(channel_root.join("installed-location")) else { return false };
    match (Path::new(recorded.trim()).canonicalize(), exe.parent().map(Path::canonicalize)) {
        (Ok(recorded), Some(Ok(folder))) => recorded == folder,
        _ => false,
    }
}
#[cfg(not(target_os="macos"))]
fn package_identity(exe:&Path)->std::io::Result<String>{
    let meta = std::fs::metadata(exe)?;
    let directory = std::fs::metadata(exe.parent().unwrap())?;
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    directory.created().ok().hash(&mut hash);
    meta.created().ok().hash(&mut hash);
    meta.modified().ok().hash(&mut hash);
    meta.len().hash(&mut hash);
    #[cfg(unix)] {
        use std::os::unix::fs::MetadataExt;
        meta.dev().hash(&mut hash);
        meta.ino().hash(&mut hash);
    }
    Ok(format!("{:x}",hash.finish()))
}

/// Only the verified in-app updater can continue an Own profile. Ordinary
/// redownloads use their channel's shared profile.
pub fn continue_after_update(current:&Path,candidate:&Path)->std::io::Result<()> {
    let channel=current.parent().ok_or_else(||std::io::Error::other("No installation channel"))?;
    if !matches!(channel.file_name().and_then(|n|n.to_str()),Some("release"|"preview"|"development")) || !current.join("profile").is_dir(){return Err(std::io::Error::other("Updates require an installed profile"));}
    // The swap keeps the installer's folder, and with it this identity.
    if current.file_name().is_some_and(|n| n == INSTALLED) { return Ok(()); }
    // The shared profile needs no continuation: the new copy shares it too.
    if current.file_name().is_some_and(|n| n == SHARED) { return Ok(()); }
    #[cfg(target_os="macos")] let identity=bundle_identity(candidate)?;
    #[cfg(not(target_os="macos"))] let identity=package_identity(&candidate.join(if cfg!(windows){"nus.exe"}else{"nus-desktop"}))?;
    crate::security::write_secret(&channel.join(format!("{identity}.update")),current.to_string_lossy().as_bytes())
}

/// Place this copy and remember where (see `placement`).
fn place(base: &Path, channel: &str, identity: &str) -> std::io::Result<PathBuf> {
    let (root, separate) = resolve(base, channel, identity)?;
    let _ = PLACED.set(Placement { channel_root: base.join("installs").join(channel), identity: identity.into(), root: root.clone(), separate });
    Ok(root)
}

/// The profile root for a copy: its own when it asked for one (or is an
/// in-app update of such a copy), else the channel's shared one.
fn resolve(base: &Path, channel: &str, identity: &str) -> std::io::Result<(PathBuf, bool)> {
    let channel_root = base.join("installs").join(channel);
    std::fs::create_dir_all(&channel_root)?;
    // Serialize placement and migration before any copy opens its profile.
    let _placement_guard = nus_compat::profile::Guard::acquire(&channel_root)?;
    if is_separate(&channel_root, identity)? {
        return Ok((prepare(base, channel, identity)?, true));
    }
    Ok((shared(base, channel)?, false))
}

fn read_marker(path: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

// The updater binds a new identity to its original Own profile. Keep that
// binding even when Shared is chosen so switching back finds the same data.
fn is_separate(channel_root: &Path, identity: &str) -> std::io::Result<bool> {
    let choices = read_marker(&channel_root.join("separate"))?.unwrap_or_default();
    if choices.lines().any(|l| l.trim().strip_prefix("shared:") == Some(identity)) {
        return Ok(false);
    }
    Ok(choices.lines().any(|l| l.trim() == identity)
        || channel_root.join(format!("{identity}.update")).try_exists()?)
}

/// The channel's shared profile. The first time, the profile last used in
/// this channel moves in whole. A busy profile or a failed move stops launch
/// rather than silently creating a second local profile.
fn shared(base: &Path, channel: &str) -> std::io::Result<PathBuf> {
    let channel_root = base.join("installs").join(channel);
    let root = channel_root.join(SHARED);
    if !root.join("profile").exists() {
        if let Some(last) = last_root(&channel_root)? {
            let guard = nus_compat::profile::Guard::acquire(&last)?;
            // Windows cannot rename the enclosing directory with a locked
            // child file. Keep that file in place and move the live profile
            // last, after its metadata/generations have moved successfully.
            #[cfg(windows)] let moved = move_locked_contents(&last, &root, |from, to| std::fs::rename(from, to));
            #[cfg(not(windows))] let moved = std::fs::rename(&last, &root);
            moved.map_err(|e| std::io::Error::other(format!("Could not continue the local profile: {e}. Your data is retained; quit other nus copies and retry.")))?;
            drop(guard);
            #[cfg(windows)] {
                let _ = std::fs::remove_file(last.join(".nus-profile.lock"));
                let _ = std::fs::remove_dir(&last);
            }
        }
    }
    prepare(base, channel, SHARED)
}

#[cfg(any(windows, test))]
fn move_locked_contents(from: &Path, to: &Path, mut move_entry: impl FnMut(&Path, &Path) -> std::io::Result<()>) -> std::io::Result<()> {
    let mut entries = std::fs::read_dir(from)?.map(|e| e.map(|e| e.path())).collect::<std::io::Result<Vec<_>>>()?;
    entries.retain(|p| p.file_name().is_none_or(|n| n != ".nus-profile.lock"));
    entries.sort_by_key(|p| p.file_name().is_some_and(|n| n == "profile"));
    // Refuse an existing destination before moving any data.
    std::fs::create_dir(to)?;
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    for source in entries {
        let destination = to.join(source.file_name().unwrap());
        if let Err(error) = move_entry(&source, &destination) {
            let mut rollback_error = None;
            for (source, destination) in moved.into_iter().rev() {
                if let Err(e) = std::fs::rename(destination, source) { rollback_error = Some(e); }
            }
            let _ = std::fs::remove_dir(to);
            return Err(match rollback_error {
                Some(e) => std::io::Error::other(format!("{error}; metadata rollback needs attention: {e}; both folders are preserved")),
                None => error,
            });
        }
        moved.push((source, destination));
    }
    Ok(())
}

/// A stale pointer must not cause a move or an import offer from another
/// channel. Retain the original spelling for paths under a system alias.
fn recorded_profile(channel_root: &Path) -> std::io::Result<Option<PathBuf>> {
    let Some(pointer) = read_marker(&channel_root.join("last-install"))? else { return Ok(None) };
    let profile = PathBuf::from(pointer.trim());
    let Some(root) = profile.parent() else { return Ok(None) };
    if profile.file_name().is_none_or(|name| name != "profile")
        || !root.symlink_metadata().is_ok_and(|m| m.is_dir())
        || !profile.symlink_metadata().is_ok_and(|m| m.is_dir())
        || root.canonicalize()?.parent() != Some(channel_root.canonicalize()?.as_path())
    {
        return Ok(None);
    }
    Ok(Some(profile))
}

/// A legacy installation can have a name and shells before settings have
/// ever been saved. If its last-install pointer went missing, only continue
/// a single unambiguous profile. Own copies (including in-app updates) and
/// links are never candidates for migration into Shared.
fn last_root(channel_root: &Path) -> std::io::Result<Option<PathBuf>> {
    let last = recorded_profile(channel_root)?.map(|p| p.canonicalize()).transpose()?;
    let choices = read_marker(&channel_root.join("separate"))?.unwrap_or_default();
    let mut own = std::collections::HashSet::new();
    for entry in std::fs::read_dir(channel_root)? {
        let entry = entry?;
        if entry.path().extension().is_some_and(|ext| ext == "update") && entry.file_type()?.is_file() {
            let binding = std::fs::read_to_string(entry.path())?;
            if let Ok(root) = Path::new(&binding).canonicalize() {
                own.insert(root);
            }
        }
    }
    let mut candidate = None;
    let mut ambiguous = false;
    for entry in std::fs::read_dir(channel_root)? {
        let entry = entry?;
        let id = entry.file_name();
        if id == SHARED || !entry.file_type()?.is_dir() || choices.lines().any(|l| id == l.trim()) {
            continue;
        }
        let root = entry.path();
        let profile = root.join("profile");
        if !profile.symlink_metadata().is_ok_and(|m| m.is_dir()) || own.contains(&root.canonicalize()?) {
            continue;
        }
        let known = ["settings.json", "me.json", "shells.json", "session.json", ".vault-id", "compatibility.json"];
        if !known.iter().any(|f| profile.join(f).symlink_metadata().is_ok_and(|m| m.is_file())) {
            continue;
        }
        if last.as_ref() == Some(&profile.canonicalize()?) {
            return Ok(Some(root));
        }
        ambiguous |= candidate.replace(root).is_some();
    }
    Ok(candidate.filter(|_| !ambiguous))
}

/// Settings · PROFILE: keep this copy's own profile (`true`) or share the
/// channel's. Takes effect when the copy starts again.
pub fn set_separate(separate: bool) -> std::io::Result<()> {
    let Some(p) = placement() else { return Err(std::io::Error::other("This copy has no installation profile")) };
    choose_profile(p, separate)
}

fn choose_profile(p: &Placement, separate: bool) -> std::io::Result<()> {
    let _guard = nus_compat::profile::Guard::acquire(&p.channel_root)?;
    let path = p.channel_root.join("separate");
    let text = read_marker(&path)?.unwrap_or_default();
    let shared = format!("shared:{}", p.identity);
    let mut ids: Vec<&str> = text.lines().map(str::trim)
        .filter(|l| !l.is_empty() && *l != p.identity && *l != shared).collect();
    if separate {
        ids.push(&p.identity);
    } else if p.channel_root.join(format!("{}.update", p.identity)).try_exists()? {
        ids.push(&shared);
    }
    let mut out = ids.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    crate::security::write_secret(&path, out.as_bytes())
}

/// Whether this copy will keep its own profile from its next launch.
pub fn wants_separate() -> bool {
    placement().is_some_and(|p| is_separate(&p.channel_root, &p.identity).unwrap_or(p.separate))
}

/// The other profiles in this channel: copies that kept their own, and
/// ones from before sharing. (root, bytes on disk)
pub fn other_profiles() -> Vec<PathBuf> {
    let Some(p) = placement() else { return Vec::new() };
    let Ok(dir) = std::fs::read_dir(&p.channel_root) else { return Vec::new() };
    let here = p.root.canonicalize().ok();
    dir.flatten().map(|e| e.path()).filter(|r| r.join("profile").is_dir() && r.canonicalize().ok() != here).collect()
}

fn prepare(base: &Path, channel: &str, identity: &str) -> std::io::Result<PathBuf> {
    let channel_root = base.join("installs").join(channel);
    if let Some(previous) = read_marker(&channel_root.join(format!("{identity}.update")))? {
        let previous=PathBuf::from(previous);
        if let (Ok(root),Ok(allowed))=(previous.canonicalize(),channel_root.canonicalize()) {
            if root.parent() == Some(allowed.as_path())
                && root.file_name().is_some_and(|n| n != SHARED)
                && root.join("profile").symlink_metadata().is_ok_and(|m| m.is_dir())
            {
                return Ok(root);
            }
        }
        return Err(std::io::Error::other("Update profile continuation is invalid; original profile preserved"));
    }
    let root = channel_root.join(identity);
    let profile = root.join("profile");
    let exists = profile.exists();
    std::fs::create_dir_all(&profile)?;
    if !exists {
        let previous = recorded_profile(&channel_root)?
            .filter(|p| p != &profile && p.join("settings.json").is_file())
            .or_else(|| base.join("profile/settings.json").is_file().then(|| base.join("profile")));
        if let Some(previous) = previous {
            std::fs::write(profile.join("previous-install"), previous.to_string_lossy().as_bytes())?;
        }
        std::fs::write(profile.join("onboarding-pending"), b"1")?;
    }
    crate::security::write_secret(&channel_root.join("last-install"), profile.to_string_lossy().as_bytes())?;
    Ok(root)
}

/// The channel folder this profile belongs to, when it is a real install
/// (`installs/<channel>/<identity>`) — not a test's or a portable one.
fn channel_root() -> Option<PathBuf> {
    let here = std::env::current_dir().ok()?;
    let channel = here.parent()?;
    let named = matches!(channel.file_name().and_then(|n| n.to_str()), Some("release" | "preview" | "development"));
    (named && channel.parent()?.file_name().is_some_and(|n| n == "installs")).then(|| channel.to_path_buf())
}

fn welcomed_in(channel: &Path, version: &str) -> bool {
    std::fs::read_to_string(channel.join("welcomed")).is_ok_and(|s| s.lines().any(|l| l.trim() == version))
}

fn mark_welcomed_in(channel: &Path, version: &str) {
    if welcomed_in(channel, version) {
        return;
    }
    let mut text = std::fs::read_to_string(channel.join("welcomed")).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(version);
    text.push('\n');
    let _ = std::fs::write(channel.join("welcomed"), text);
}

/// Welcome is for a version's first opening. A rebuilt or redownloaded
/// copy of a version already welcomed reuses its channel's profile and
/// starts without the tour.
pub fn version_welcomed() -> bool {
    channel_root().is_some_and(|c| welcomed_in(&c, env!("NUS_BUILD_VERSION")))
}

/// Remember that this version has been welcomed, for the copies after it.
pub fn mark_version_welcomed() {
    if crate::private::enabled() { return; }
    if let Some(c) = channel_root() {
        mark_welcomed_in(&c, env!("NUS_BUILD_VERSION"));
    }
}

pub fn previous() -> Option<PathBuf> {
    let p = std::fs::read_to_string("profile/previous-install").ok()?;
    let p = PathBuf::from(p);
    p.join("settings.json").is_file().then_some(p)
}

pub fn complete() {
    if crate::private::enabled() { return; }
    mark_version_welcomed();
    let _ = std::fs::remove_file("profile/onboarding-pending");
    let _ = std::fs::remove_file("profile/previous-install");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_style_migration_keeps_the_lock_and_rolls_back_before_the_live_profile() {
        for fail in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let old = temp.path().join("old");
            let shared = temp.path().join("shared");
            std::fs::create_dir_all(old.join("profile")).unwrap();
            std::fs::write(old.join("profile/settings.json"), "local Here").unwrap();
            std::fs::write(old.join("metadata.json"), "saved metadata").unwrap();
            let guard = nus_compat::profile::Guard::acquire(&old).unwrap();
            let result = move_locked_contents(&old, &shared, |from, to| {
                if from.file_name().is_some_and(|n| n == "profile") {
                    assert!(shared.join("metadata.json").exists());
                    assert!(old.join(".nus-profile.lock").exists());
                    if fail { return Err(std::io::Error::other("injected profile rename failure")); }
                }
                std::fs::rename(from, to)
            });
            assert_eq!(result.is_err(), fail);
            assert!(nus_compat::profile::Guard::acquire(&old).is_err());
            if fail {
                assert_eq!(std::fs::read_to_string(old.join("profile/settings.json")).unwrap(), "local Here");
                assert_eq!(std::fs::read_to_string(old.join("metadata.json")).unwrap(), "saved metadata");
                assert!(!shared.exists());
            } else {
                assert_eq!(std::fs::read_to_string(shared.join("profile/settings.json")).unwrap(), "local Here");
                assert!(!old.join("profile").exists());
            }
            drop(guard);
        }
    }

    #[test]
    fn only_registered_updates_continue_an_existing_profile() {
        let temp=tempfile::tempdir().unwrap();
        let current=prepare(temp.path(),"release","old").unwrap();
        let marker=current.parent().unwrap().join("verified.update");
        std::fs::write(&marker,current.to_string_lossy().as_bytes()).unwrap();
        assert_eq!(prepare(temp.path(),"release","verified").unwrap(),current.canonicalize().unwrap());
        assert_ne!(prepare(temp.path(),"release","redownload").unwrap(),current);
        std::fs::write(marker,temp.path().to_string_lossy().as_bytes()).unwrap();
        assert!(prepare(temp.path(),"release","verified").is_err());
    }
    #[test]
    fn only_the_recorded_installer_folder_is_the_installed_copy() {
        let temp=tempfile::tempdir().unwrap();
        let channel=temp.path().join("installs/preview");
        let installed=temp.path().join("Programs/nus/preview");
        let portable=temp.path().join("Downloads/nus");
        for dir in [&channel,&installed,&portable] { std::fs::create_dir_all(dir).unwrap(); }
        assert!(!installed_here(&channel,&installed.join("nus.exe")));
        std::fs::write(channel.join("installed-location"),format!("{}\r\n",installed.display())).unwrap();
        assert!(installed_here(&channel,&installed.join("nus.exe")));
        assert!(!installed_here(&channel,&portable.join("nus.exe")));
        // An installed copy continues its own profile without an update marker.
        let root=prepare(temp.path(),"preview",INSTALLED).unwrap();
        assert!(continue_after_update(&root,&portable).is_ok());
        assert!(!channel.join(format!("{INSTALLED}.update")).exists());
    }
    #[test]
    fn fresh_regular_redownload_and_other_builds() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let first = prepare(base, "release", "one").unwrap();
        assert!(first.join("profile/onboarding-pending").exists());
        assert!(!first.join("profile/previous-install").exists());
        std::fs::write(first.join("profile/settings.json"), r#"{"preset_name":"custom"}"#).unwrap();
        std::fs::remove_file(first.join("profile/onboarding-pending")).unwrap();
        assert_eq!(prepare(base, "release", "one").unwrap(), first);
        assert!(!first.join("profile/onboarding-pending").exists());
        let second = prepare(base, "release", "two").unwrap();
        assert!(second.join("profile/onboarding-pending").exists());
        assert!(!second.join("profile/settings.json").exists());
        assert_eq!(std::fs::read_to_string(second.join("profile/previous-install")).unwrap(), first.join("profile").to_string_lossy());
        let dev = prepare(base, "development", "two").unwrap();
        assert!(!dev.join("profile/previous-install").exists());
        assert_ne!(dev, second);
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn moving_a_bundle_keeps_identity_redownloading_changes_it_both_share() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("data");
        let bundle = temp.path().join("nus.app");
        std::fs::create_dir(&bundle).unwrap();
        let id = bundle_identity(&bundle).unwrap();
        let first = bundle_root(&base, &bundle).unwrap();
        let moved = temp.path().join("moved.app");
        std::fs::rename(&bundle, &moved).unwrap();
        assert_eq!(id, bundle_identity(&moved).unwrap());
        std::fs::create_dir(&bundle).unwrap();
        assert_ne!(id, bundle_identity(&bundle).unwrap());
        // A redownload is a new copy, and still comes home to the same profile.
        assert_eq!(first, bundle_root(&base, &bundle).unwrap());
    }

    #[test]
    fn copies_share_one_profile_unless_they_keep_their_own() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let (a, sa) = resolve(base, "release", "one").unwrap();
        let (b, sb) = resolve(base, "release", "two").unwrap();
        assert_eq!(a, b);
        assert!(!sa && !sb);
        assert!(a.ends_with("installs/release/shared"));
        // Channels never share.
        let (dev, _) = resolve(base, "development", "one").unwrap();
        assert_ne!(dev, a);
        // A copy that keeps its own gets its own, offered the shared one to import.
        std::fs::write(a.join("profile/settings.json"), "{}").unwrap();
        std::fs::write(base.join("installs/release/separate"), "two\n").unwrap();
        let (own, separate) = resolve(base, "release", "two").unwrap();
        assert!(separate);
        assert_ne!(own, a);
        assert_eq!(std::fs::read_to_string(own.join("profile/previous-install")).unwrap(), a.join("profile").to_string_lossy());
        assert_eq!(resolve(base, "release", "one").unwrap().0, a);
    }

    #[test]
    fn local_here_profile_survives_updates_and_reinstallation_without_sync() {
        let temp = tempfile::tempdir().unwrap();
        let (first, _) = resolve(temp.path(), "preview", "first-download").unwrap();
        let files = [
            ("settings.json", r#"{"behavior":{"sync_folder":"","sync_git":""}}"#),
            ("me.json", r#"{"name":"Local","way":"Here"}"#),
            (".vault-id", "0123456789abcdef0123456789abcdef"),
            ("session.json", "saved tabs"),
        ];
        for (name, text) in files { std::fs::write(first.join("profile").join(name), text).unwrap(); }
        continue_after_update(&first, &temp.path().join("new-package")).unwrap();
        for identity in ["updated-copy", "reinstalled-copy", "moved-copy"] {
            let (next, own) = resolve(temp.path(), "preview", identity).unwrap();
            assert_eq!(next, first);
            assert!(!own);
            for (name, text) in files { assert_eq!(std::fs::read_to_string(next.join("profile").join(name)).unwrap(), text); }
        }
        let roots = std::fs::read_dir(first.parent().unwrap()).unwrap().flatten().filter(|p| p.path().is_dir()).count();
        assert_eq!(roots, 1, "updates/reinstalls must not grow a second profile");
    }

    #[test]
    fn a_stable_upgrade_preserves_the_profile_and_recovery_copy() {
        use nus_compat::profile::{Contract, Guard};
        let temp = tempfile::tempdir().unwrap();
        let (first, _) = resolve(temp.path(), "release", "nus-0.0.3").unwrap();
        let files = [
            ("me.json", r#"{"name":"River","face":{"Emoji":"🦊"},"created":"2026-12-30"}"#),
            ("shells.json", r#"[{"name":"Work","program":"/bin/sh","args":["-l"]}]"#),
            ("settings.json", r#"{"schema":3,"preset_name":"custom"}"#),
            ("session.json", "saved tabs"),
            (".vault-id", "0123456789abcdef0123456789abcdef"),
        ];
        let guard = Guard::acquire(&first).unwrap();
        guard.open(&Contract::new("0.0.3", 144, 3)).unwrap();
        for (name, bytes) in files {
            std::fs::write(first.join("profile").join(name), bytes).unwrap();
        }
        drop(guard);

        let (next, separate) = resolve(temp.path(), "release", "nus-0.0.4").unwrap();
        assert!(!separate);
        assert_eq!(next, first);
        let guard = Guard::acquire(&next).unwrap();
        let generation = guard.open(&Contract::new("0.0.4", 144, 3)).unwrap().unwrap();
        let snapshot = next.join("generations").join(generation).join("profile");
        let (preview, _) = resolve(temp.path(), "preview", "nus-0.0.4-rc.1").unwrap();
        for (name, bytes) in files {
            assert_eq!(std::fs::read_to_string(next.join("profile").join(name)).unwrap(), bytes);
            assert_eq!(std::fs::read_to_string(snapshot.join(name)).unwrap(), bytes);
            assert!(!preview.join("profile").join(name).exists());
        }
    }

    #[test]
    fn migration_finds_a_single_legacy_profile_even_without_settings() {
        for stale in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let old = prepare(temp.path(), "release", "old").unwrap();
            std::fs::write(old.join("profile/me.json"), r#"{"name":"River"}"#).unwrap();
            let marker = old.parent().unwrap().join("last-install");
            if stale {
                std::fs::write(marker, "missing/profile").unwrap();
            } else {
                std::fs::remove_file(marker).unwrap();
            }
            let (shared, _) = resolve(temp.path(), "release", "new").unwrap();
            assert!(shared.join("profile/me.json").is_file());
            assert!(!old.exists());
        }
    }

    #[test]
    fn a_stale_pointer_cannot_offer_another_channels_profile() {
        let temp = tempfile::tempdir().unwrap();
        let (preview, _) = resolve(temp.path(), "preview", "one").unwrap();
        std::fs::write(preview.join("profile/settings.json"), "{}").unwrap();
        let release = temp.path().join("installs/release");
        std::fs::create_dir_all(&release).unwrap();
        std::fs::write(release.join("last-install"), preview.join("profile").to_string_lossy().as_bytes()).unwrap();
        let (current, _) = resolve(temp.path(), "release", "one").unwrap();
        assert!(preview.join("profile/settings.json").exists());
        assert!(!current.join("profile/settings.json").exists());
        assert!(!current.join("profile/previous-install").exists());
    }

    #[test]
    fn ambiguous_legacy_profiles_are_left_in_place() {
        let temp = tempfile::tempdir().unwrap();
        let a = prepare(temp.path(), "release", "one").unwrap();
        let b = prepare(temp.path(), "release", "two").unwrap();
        for root in [&a, &b] {
            std::fs::write(root.join("profile/me.json"), "{}").unwrap();
        }
        std::fs::remove_file(a.parent().unwrap().join("last-install")).unwrap();
        let (shared, _) = resolve(temp.path(), "release", "new").unwrap();
        assert!(!shared.join("profile/me.json").exists());
        assert!(a.join("profile/me.json").exists());
        assert!(b.join("profile/me.json").exists());
    }

    #[test]
    fn updated_own_copy_can_switch_to_shared_and_back_without_losing_either() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let old = prepare(base, "release", "old").unwrap();
        let channel = old.parent().unwrap();
        std::fs::write(old.join("profile/settings.json"), "{}").unwrap();
        std::fs::write(channel.join("separate"), "another\n").unwrap();
        std::fs::write(channel.join("new.update"), old.to_string_lossy().as_bytes()).unwrap();
        let (root, separate) = resolve(base, "release", "new").unwrap();
        let p = Placement { channel_root: channel.into(), identity: "new".into(), root, separate };
        assert!(p.separate && is_separate(channel, "new").unwrap());
        assert_eq!(p.root, old.canonicalize().unwrap());

        choose_profile(&p, false).unwrap();
        assert!(!is_separate(channel, "new").unwrap());
        let (shared, separate) = resolve(base, "release", "new").unwrap();
        assert!(!separate);
        assert!(!shared.join("profile/settings.json").exists());
        assert!(old.join("profile/settings.json").exists());
        std::fs::write(shared.join("profile/me.json"), "{}").unwrap();

        choose_profile(&p, true).unwrap();
        assert_eq!(resolve(base, "release", "new").unwrap(), (p.root, true));
        assert!(is_separate(channel, "another").unwrap());
        assert!(shared.join("profile/me.json").exists());
    }

    #[test]
    fn the_last_used_profile_moves_in_when_idle() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let old = prepare(base, "preview", "old").unwrap();
        std::fs::write(old.join("profile/settings.json"), r#"{"preset_name":"mine"}"#).unwrap();
        std::fs::write(old.join("profile/.vault-id"), "0123456789abcdef0123456789abcdef").unwrap();
        let (shared, _) = resolve(base, "preview", "new").unwrap();
        assert!(!old.exists(), "the old profile should have moved");
        assert_eq!(std::fs::read_to_string(shared.join("profile/settings.json")).unwrap(), r#"{"preset_name":"mine"}"#);
        assert!(shared.join("profile/.vault-id").is_file(), "the vault moves with it");
    }

    #[test]
    fn a_profile_in_use_never_creates_a_duplicate() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let old = prepare(base, "preview", "old").unwrap();
        std::fs::write(old.join("profile/settings.json"), "{}").unwrap();
        let held = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(old.join(".nus-profile.lock")).unwrap();
        held.lock().unwrap();
        assert!(resolve(base, "preview", "new").is_err());
        assert!(old.join("profile/settings.json").is_file());
        assert!(!base.join("installs/preview/shared/profile").exists());
        // Match Guard's explicit release: parallel tests may spawn a Unix
        // child that briefly inherits this open file description before exec.
        held.unlock().unwrap();
        drop(held);
        let (shared, _) = resolve(base, "preview", "new").unwrap();
        assert!(shared.join("profile/settings.json").is_file());
        assert!(!old.exists());
    }

    #[test]
    fn a_failed_profile_move_does_not_start_fresh() {
        let temp = tempfile::tempdir().unwrap();
        let old = prepare(temp.path(), "preview", "old").unwrap();
        std::fs::write(old.join("profile/settings.json"), "{}").unwrap();
        let shared = temp.path().join("installs/preview/shared");
        std::fs::create_dir(&shared).unwrap();
        std::fs::write(shared.join("unexpected"), "preserve").unwrap();
        assert!(resolve(temp.path(), "preview", "new").is_err());
        assert!(old.join("profile/settings.json").is_file());
        assert!(!shared.join("profile").exists());
    }

    #[test]
    fn a_version_is_welcomed_once_per_channel() {
        let base = std::env::temp_dir().join(format!("nus-welcomed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        assert!(!welcomed_in(&base, "0.9.0"));
        mark_welcomed_in(&base, "0.9.0");
        mark_welcomed_in(&base, "0.9.0");
        assert!(welcomed_in(&base, "0.9.0"));
        assert!(!welcomed_in(&base, "0.10.0"));
        mark_welcomed_in(&base, "0.10.0");
        assert_eq!(std::fs::read_to_string(base.join("welcomed")).unwrap(), "0.9.0\n0.10.0\n");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn legacy_settings_are_offered_without_being_applied() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join("profile")).unwrap();
        std::fs::write(temp.path().join("profile/settings.json"), "{}").unwrap();
        let root = prepare(temp.path(), "release", "new").unwrap();
        assert!(root.join("profile/previous-install").exists());
        assert!(!root.join("profile/settings.json").exists());
    }
}
