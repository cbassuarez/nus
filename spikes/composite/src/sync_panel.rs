//! One staged setup for the start card, Profile, Settings and the palette.
//! The destination is read and authenticated on a worker before the user
//! accepts. No sync writes or new credentials are committed on Back.
use super::*;
use crate::{synccli::Spec, syncui};
use nus_sync::{backup, pair, Carrier};
use std::{
    net::{SocketAddr, TcpListener},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    time::{Duration, Instant},
};

type Key = [u8; nus_sync::KEY_LEN];

#[cfg(target_os = "macos")]
#[path = "shot/sync_backup.rs"]
mod check_backup;

const DEVICE_PAGE: usize = 3;

fn published_age(at: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let age = now.saturating_sub(at);
    if at == 0 {
        "unknown time".into()
    } else if at > now + 60 {
        "check device clock".into()
    } else if age < 60 {
        "just now".into()
    } else if age < 3600 {
        format!("{} min ago", age / 60)
    } else if age < 86400 {
        format!("{} h ago", age / 3600)
    } else {
        format!("{} d ago", age / 86400)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    FindSignIn,
    Add,
    Replace,
    Switch,
    Versions,
    RestoreVersion,
    ChangeCode,
    LaterSetup,
    Browse,
    Remote,
    Create,
    Recover,
    Receive,
    Offer,
    Allow,
    Recovery,
    Reveal,
    Export,
    Import,
    Snapshots,
    Snapshot,
    Earlier,
    Later,
    Local,
    Forget,
    Devices,
    Rotate,
    DisconnectFolder,
    DisconnectGit,
}
impl Tool {
    pub fn title(self) -> &'static str {
        match self {
            Self::Add => "Use both",
            Self::Replace => "Replace",
            Self::Switch => "Switch profile",
            Self::Versions => "Saved versions",
            Self::RestoreVersion => "Restore version",
            Self::ChangeCode => "New code",
            Self::LaterSetup => "Continue locally",
            Self::FindSignIn => "Find a local sign-in",
            Self::Browse => "Browse",
            Self::Remote => "Git remote",
            Self::Create => "Create",
            Self::Recover => "Recovery words",
            Self::Receive => "Pair",
            Self::Offer => "Add a device",
            Self::Allow => "Allow once",
            Self::Recovery => "Recovery words",
            Self::Reveal => "Show words",
            Self::Export => "Export backup",
            Self::Import => "Restore backup",
            Self::Snapshots => "Browse snapshots",
            Self::Snapshot => "Save snapshot",
            Self::Earlier => "Older",
            Self::Later => "Newer",
            Self::Local => "This device only",
            Self::Forget => "Forget key",
            Self::Devices => "Devices",
            Self::Rotate => "Replace key",
            Self::DisconnectFolder => "Disconnect folder",
            Self::DisconnectGit => "Disconnect Git",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Setup,
    Pair,
    Words,
    Remote,
    Review,
    Transfer,
    Receipt,
    Versions,
    RetryKey,
    Offer,
    Recovery,
    Reveal,
    Export,
    Import,
    Restore,
    Confirm(Tool),
    Message,
}
impl Page {
    pub fn typing(self) -> bool {
        matches!(self, Self::Pair | Self::Words | Self::Remote | Self::Import)
    }
    pub fn secret(self) -> bool {
        matches!(self, Self::Words | Self::Import)
    }
}
#[derive(Clone)]
struct Review {
    spec: Spec,
    key: Key,
    preview: nus_sync::enrollment::Preview,
    categories: (bool, bool),
    join: bool,
    mode: Page,
    prior: Spec,
    existing: Option<Key>,
}
#[derive(Clone)]
struct CopySource {
    file: PathBuf,
    key: Option<Key>,
}
impl CopySource {
    fn preview(&self) -> Result<backup::Preview, String> {
        match &self.key {
            Some(k) => backup::preview(&self.file, k),
            None => backup::preview_snapshot(&syncui::profile_dir(), &self.file),
        }
        .map_err(|e| e.to_string())
    }
}
enum Done {
    Checked(Review),
    Verified(Review),
    RetryPair(Spec, Key, String),
    Preview(CopySource, backup::Preview),
    Message(String, String),
}
enum Choose {
    Folder,
    Save,
    File,
    Destination,
}
#[derive(Default)]
pub struct Panel {
    picker: Option<(Choose, crate::pick::Picker)>,
    worker: Option<Receiver<Result<Done, String>>>,
    review: Option<Review>,
    paired: Option<(Spec, Key, Instant)>,
    replace: Option<bool>,
    return_receipt: bool,
    focused_tool: Option<Tool>,
    approval_deadline: Option<Instant>,
    approval_seconds: u64,
    versions: Vec<serde_json::Value>,
    draft: Option<(Page, String)>,
    source: Option<CopySource>,
    files: Vec<PathBuf>,
    devices: Vec<String>,
    index: usize,
    key: Option<Key>,
    heading: String,
    text: String,
    error: String,
    invitation: String,
    qr: Option<qrcode::QrCode>,
    peer: Option<Receiver<SocketAddr>>,
    approve: Option<Sender<()>>,
    cancel: Arc<AtomicBool>,
    running_cli: Option<&'static str>,
    expires: Option<Instant>,
    standalone: bool,
    direct: bool,
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
impl Panel {
    pub(super) fn review_identity(&self) -> Option<(&str, Face)> {
        let review = self.review.as_ref().filter(|r| r.join)?;
        let name = review.preview.profile_name.as_deref()?;
        let face = review
            .preview
            .profile_emoji
            .clone()
            .map(Face::Emoji)
            .unwrap_or_default();
        Some((name, face))
    }
    pub(crate) fn access_description(&self) -> String {
        if !self.error.is_empty() {
            return self.error.clone();
        }
        if self.busy() && self.text.is_empty() {
            return "Checking the destination".into();
        }
        if let Some(review) = &self.review {
            return review.summary(self.replace);
        }
        self.text.clone()
    }
    pub(super) fn reset_focus(&mut self) {
        self.focused_tool = None;
    }
    fn cancel_review_check(&mut self) {
        // Verification can outlive the card. Detach the result before leaving
        // Review so its worker cannot commit after Back or Cancel.
        self.worker = None;
    }
    pub(crate) fn clear(&mut self) {
        *self = Self::default()
    }
    pub(super) fn committing(&self, page: Page) -> bool {
        self.running_cli == Some("rotate")
            || (self.worker.is_some()
                && matches!(page, Page::Export | Page::Restore | Page::Message))
    }
    fn busy(&self) -> bool {
        self.worker.is_some() || self.picker.is_some() || self.running_cli.is_some()
    }
    fn run(
        &mut self,
        write: bool,
        f: impl FnOnce() -> Result<Done, String> + Send + 'static,
    ) -> Result<(), String> {
        if self.busy() {
            return Err("Please wait for the current operation to finish.".into());
        }
        let guard = if write {
            Some(syncui::try_profile_write()?)
        } else {
            None
        };
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("profile setup".into())
            .spawn(move || {
                let result = f();
                drop(guard);
                let _ = tx.send(result);
            })
            .map_err(|e| e.to_string())?;
        self.worker = Some(rx);
        Ok(())
    }
}

fn invitation(text: &str) -> Result<(String, Option<SocketAddr>), String> {
    let text = text
        .trim()
        .strip_prefix("nus sync pair ")
        .unwrap_or(text.trim());
    let mut parts = text.split_whitespace();
    let code = parts
        .next()
        .filter(|s| pair::nameplate(s).is_some() && s.split('-').count() == 3)
        .ok_or("Enter the one-time code from your other device.")?;
    let addr = match parts.next() {
        None => {
            return Err(
                "Include the address and port after the code, as shown on the other device.".into(),
            )
        }
        Some("--discover") => None,
        Some(value) => {
            let addr = if value == "--to" {
                parts.next().unwrap_or_default()
            } else {
                value
            };
            Some(
                addr.parse()
                    .map_err(|_| "Enter the address and port shown on the other device.")?,
            )
        }
    };
    if parts.next().is_some() {
        return Err("Check the pairing code and address.".into());
    }
    Ok((code.into(), addr))
}

impl Review {
    fn other(&self) -> Option<String> {
        if self.spec.folder.is_some() {
            self.prior.git.clone()
        } else {
            self.prior.folder.as_deref().map(folder_label)
        }
    }

    fn changes_key(&self) -> bool {
        self.existing.is_some_and(|old| old != self.key)
    }

    fn summary(&self, replace: Option<bool>) -> String {
        let p = &self.preview;
        let dest = self
            .spec
            .git
            .clone()
            .unwrap_or_else(|| folder_label(self.spec.folder.as_ref().unwrap()));
        let mut lines = Vec::new();
        if let Some(name) = &p.profile_name {
            lines.push(format!("Profile · {name}"));
        }
        lines.push(dest);
        if self.spec.folder.is_some() && self.spec.folder != self.prior.folder {
            if let Some(p) = &self.prior.folder {
                lines.push(format!("Replaces {}", folder_label(p)));
            }
        }
        if self.spec.git.is_some() && self.spec.git != self.prior.git {
            if let Some(g) = &self.prior.git {
                lines.push(format!("Replaces {g}"));
            }
        }
        if let Some(other) = self.other() {
            let label = match if self.changes_key() {
                Some(true)
            } else {
                replace
            } {
                Some(true) => "Disconnect",
                Some(false) => "Also keep",
                None => "Currently connected",
            };
            lines.push(format!("{label} · {other}"));
        }
        if p.devices == 0 {
            lines.push("New destination · encrypted on this device".into());
        } else {
            let devices = if p.devices == 1 { "device" } else { "devices" };
            let label = p
                .labels
                .first()
                .map(|x| {
                    x.chars()
                        .filter(|c| !c.is_control())
                        .take(24)
                        .collect::<String>()
                })
                .unwrap_or_default();
            lines.push(format!("{} {devices} · {label}", p.devices));
            lines.push(format!("{} included · {} excluded", p.included, p.excluded));
        }
        if p.unmatched > 0 {
            lines.push("Other encrypted profiles will stay separate.".into());
        }
        let personal = if self.categories.0 { "on" } else { "off" };
        let tabs = if self.categories.1 { "on" } else { "off" };
        lines.push(format!(
            "Profile & appearance · Personal data {personal} · Tabs {tabs}"
        ));
        if self.join {
            lines.push("Use the incoming profile and keep local copies of replaced files.".into());
        }
        if self.changes_key() {
            lines.push("This will replace the key on this device.".into());
        }
        lines.join("\n")
    }
}

fn destination(spec: &Spec, auth: Option<String>) -> Result<PathBuf, String> {
    if let Some(root) = &spec.folder {
        syncui::validate_folder(root)?;
        return Ok(root.clone());
    }
    let remote = spec.git.as_ref().ok_or("Choose a destination first.")?;
    let profile = syncui::profile_dir();
    let git = if let Some(header) = auth {
        nus_sync::Git::with_auth(remote, &profile.join("sync/git"), Some(header))
    } else {
        crate::synccli::git_at(&profile, remote)?
    };
    git.before().map_err(|e| e.to_string())?;
    Ok(git.work)
}

fn inspect(
    root: &std::path::Path,
    key: &Key,
    join: bool,
    categories: (bool, bool),
) -> Result<nus_sync::enrollment::Preview, String> {
    let p = nus_sync::enrollment::preview(root, key, categories.0, categories.1)
        .map_err(|e| e.to_string())?;
    if join && p.devices == 0 {
        return Err(
            "Waiting for your profile. Check the destination on the first device, then retry."
                .into(),
        );
    }
    Ok(p)
}

const ICLOUD_PROFILE: &str = "NUS Profile";

fn icloud_root() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Mobile Documents/com~apple~CloudDocs"))
}

pub(crate) fn folder_label(path: &std::path::Path) -> String {
    if let Some(drive) = icloud_root().filter(|_| cfg!(target_os = "macos")) {
        if let Ok(relative) = path.strip_prefix(drive) {
            if relative.as_os_str().is_empty() {
                return "iCloud Drive".into();
            }
            return format!("iCloud Drive / {}", relative.display());
        }
    }
    path.display().to_string()
}

fn icloud_folder() -> Result<PathBuf, String> {
    if !cfg!(target_os = "macos") {
        return Err("Choose your iCloud Drive folder using Browse.".into());
    }
    let drive = icloud_root().ok_or("Home directory unavailable.")?;
    if !drive.is_dir() {
        return Err(
            "iCloud Drive is unavailable. Sign in to iCloud on this Mac or choose a folder.".into(),
        );
    }
    Ok(drive.join(ICLOUD_PROFILE))
}

fn copy_info(info: &backup::Preview) -> String {
    format!(
        "{} files · {} personal notes · {} KiB",
        info.files,
        info.notes,
        info.bytes.div_ceil(1024)
    )
}

impl App {
    fn page(&mut self, page: Page) {
        self.me_card.step = Some(Step::Key);
        self.me_card.sync_page = page;
        self.sync.panel.reset_focus();
        self.me_card.seed(String::new());
        self.me_card.hits.clear();
        self.sync.panel.error.clear();
        self.dirty = true;
    }
    fn standalone(&mut self, page: Page) {
        self.open_me_card_at(Step::Key);
        self.sync.panel.standalone = true;
        self.page(page);
    }
    fn sync_message(&mut self, title: &str, text: String) {
        self.sync.panel.clear();
        self.sync.panel.standalone = true;
        self.sync.panel.heading = title.into();
        self.sync.panel.text = text;
        self.page(Page::Message);
    }
    pub(crate) fn sync_change(&mut self, folder: Option<String>, git: Option<String>) {
        if folder.as_deref() == Some("") || git.as_deref() == Some("") {
            if let Err(e) = self.sync_destinations(folder, git) {
                self.notice_problem("Could not disconnect", e);
            }
        } else if let Some(p) = folder {
            self.open_me_card_at(Step::Folder);
            self.me_card.seed(p);
        } else if let Some(g) = git {
            self.open_me_card_at(Step::Forge);
            self.sync_tool(Tool::Remote);
            self.me_card.seed(g);
        }
    }
    pub(crate) fn sync_tool(&mut self, tool: Tool) {
        if crate::private::enabled() {
            return;
        }
        if let Err(e) = self.do_tool(tool) {
            if self.me_card.open && self.me_card.step == Some(Step::Key) {
                self.sync.panel.error = e;
            } else {
                self.notice_problem("Profile sync", e)
            }
        }
        self.dirty = true;
    }
    fn do_tool(&mut self, tool: Tool) -> Result<(), String> {
        use Tool::*;
        if self.sync.panel.busy() && tool != Allow {
            return Ok(());
        }
        self.sync.panel.error.clear();
        match tool {
            FindSignIn => {
                let host = if self.me_card.step == Some(Step::ForgeToken) {
                    self.me_card.host.as_str()
                } else {
                    self.me_card.forge.default_host()
                };
                self.me_card.found = Some(crate::forge::Probe::start(self.me_card.forge, host));
            }
            Browse => self.choose_sync_file(Choose::Folder)?,
            Remote => {
                if !self.me_card.open {
                    self.open_me_card_at(Step::Forge);
                }
                self.me_card.way = Way::Forge;
                self.sync.panel.direct = true;
                self.page(Page::Remote);
                if nus_sync::validate_git_remote(&self.behavior.sync_git).is_ok() {
                    self.me_card.seed(self.behavior.sync_git.clone());
                }
            }
            Add | Replace => self.sync.panel.replace = Some(tool == Replace),
            ChangeCode => {
                self.sync.panel.paired = None;
                self.page(Page::Pair);
            }
            Switch => self.page(Page::Confirm(Switch)),
            Versions => self.open_saved_versions()?,
            RestoreVersion => self.page(Page::Confirm(RestoreVersion)),
            LaterSetup => self.page(Page::Confirm(LaterSetup)),
            Create if self.me_card.intent == Intent::Join && syncui::key().is_none() => {
                return Err("Go back to choose a new profile.".into())
            }
            Create => self.change_method(Page::Setup),
            Recover => self.change_method(Page::Words),
            Receive => self.change_method(Page::Pair),
            Recovery if self.me_card.sync_page == Page::Receipt && self.me_card.open => {
                self.sync.panel.return_receipt = true;
                self.page(Page::Recovery)
            }
            Recovery => {
                if syncui::key().is_none() {
                    self.open_me_card_at(Step::Sync)
                } else {
                    self.standalone(Page::Recovery)
                }
            }
            Reveal => {
                let key = syncui::key().ok_or("Unlock this device’s sync key first.")?;
                self.sync.panel.key = Some(key);
                self.sync.panel.expires = Some(Instant::now() + Duration::from_secs(90));
                self.page(Page::Reveal);
            }
            Offer => self.offer_device()?,
            Allow => {
                self.sync
                    .panel
                    .approve
                    .take()
                    .ok_or("Offer expired")?
                    .send(())
                    .map_err(|_| "Pairing expired")?;
                self.sync.panel.approval_deadline = None;
                self.sync.panel.text = "Waiting for the other device…".into();
            }
            Export => {
                self.standalone(Page::Export);
                self.sync.panel.key = Some(nus_sync::new_key());
            }
            Import => {
                self.standalone(Page::Import);
                self.choose_sync_file(Choose::File)?;
            }
            Snapshot => {
                self.standalone(Page::Message);
                self.library.flush(true);
                self.sync.panel.run(true, || {
                    let path =
                        backup::snapshot(&syncui::profile_dir()).map_err(|e| e.to_string())?;
                    Ok(Done::Message(
                        "Local snapshot".into(),
                        if path.is_some() {
                            "Saved an encrypted copy on this device."
                        } else {
                            "No changes since your last snapshot."
                        }
                        .into(),
                    ))
                })?;
            }
            Earlier | Later if !self.sync.panel.versions.is_empty() => {
                let p = &mut self.sync.panel;
                p.index = if tool == Earlier {
                    (p.index + 1).min(p.versions.len() - 1)
                } else {
                    p.index.saturating_sub(1)
                };
            }
            Earlier | Later if !self.sync.panel.devices.is_empty() => {
                let panel = &mut self.sync.panel;
                panel.index = if tool == Earlier {
                    (panel.index + 1).min((panel.devices.len() - 1) / DEVICE_PAGE)
                } else {
                    panel.index.saturating_sub(1)
                };
            }
            Snapshots | Earlier | Later => {
                if tool == Snapshots {
                    self.standalone(Page::Restore);
                    self.sync.panel.files =
                        backup::snapshots(&syncui::profile_dir()).map_err(|e| e.to_string())?;
                }
                let panel = &mut self.sync.panel;
                if panel.files.is_empty() {
                    return Err("No snapshots yet. Choose Save snapshot to make one.".into());
                }
                panel.index = match tool {
                    Earlier => (panel.index + 1).min(panel.files.len() - 1),
                    Later => panel.index.saturating_sub(1),
                    _ => 0,
                };
                let src = CopySource {
                    file: panel.files[panel.index].clone(),
                    key: None,
                };
                panel.source = None;
                panel.run(false, move || {
                    let info = src.preview()?;
                    Ok(Done::Preview(src, info))
                })?;
            }
            Devices => {
                self.standalone(Page::Message);
                self.start_panel_job("devices")?;
            }
            Local | Forget | Rotate | DisconnectFolder | DisconnectGit => {
                self.standalone(Page::Confirm(tool))
            }
        }
        Ok(())
    }
    fn open_saved_versions(&mut self) -> Result<(), String> {
        let data = self
            .sync_remote("conflicts", &serde_json::json!({}))
            .ok_or("Saved versions unavailable")??;
        let mut versions = data["conflicts"].as_array().cloned().unwrap_or_default();
        versions.reverse();
        self.standalone(Page::Versions);
        self.sync.panel.versions = versions;
        Ok(())
    }
    fn start_panel_job(&mut self, name: &'static str) -> Result<(), String> {
        self.sync_remote(name, &serde_json::json!({}))
            .ok_or("Unavailable action")??;
        self.sync.panel.running_cli = Some(name);
        Ok(())
    }
    fn choose_sync_file(&mut self, choice: Choose) -> Result<(), String> {
        if crate::background_check::enabled() {
            crate::background_check::refuse("open sync picker");
        }
        let picker = match choice {
            Choose::Folder => crate::pick::folder(&self.window, "Choose a dedicated sync folder"),
            Choose::File => crate::pick::file(&self.window, "Open an encrypted NUS backup"),
            Choose::Save => crate::pick::save_as(
                &self.window,
                "Save encrypted backup",
                syncui::profile_dir()
                    .parent()
                    .unwrap_or(std::path::Path::new("."))
                    .into(),
                "NUS backup.nusbackup".into(),
            ),
            Choose::Destination => crate::pick::folder(
                &self.window,
                "Create a recovered profile inside this folder",
            ),
        }?;
        self.sync.panel.picker = Some((choice, picker));
        Ok(())
    }
    fn picked_sync_file(&mut self, choice: Choose, path: PathBuf) -> Result<(), String> {
        let profile = syncui::profile_dir();
        match choice {
            Choose::Folder => self.me_card.seed(path.to_string_lossy().into_owned()),
            Choose::Save => {
                let key = self.sync.panel.key.ok_or("Start export again.")?;
                self.library.flush(true);
                self.sync.panel.run(true, move || {
                    let info = backup::export(&profile, &path, &key).map_err(|e| e.to_string())?;
                    Ok(Done::Message(
                        "Backup verified".into(),
                        format!(
                            "{} · Keep the backup words separately.\n{}",
                            copy_info(&info),
                            path.display()
                        ),
                    ))
                })?;
            }
            Choose::File => {
                self.sync.panel.source = Some(CopySource {
                    file: path,
                    key: None,
                })
            }
            Choose::Destination => {
                let src = self
                    .sync
                    .panel
                    .source
                    .clone()
                    .ok_or("Select a backup first.")?;
                let dest = path.join("Recovered NUS").join("profile");
                self.sync.panel.run(true, move || {
                    let parent = dest.parent().unwrap();
                    std::fs::create_dir(parent)
                        .map_err(|e| format!("Choose another location for Recovered NUS. {e}"))?;
                    let result = match src.key {
                        Some(k) => backup::restore(&src.file, &dest, &k),
                        None => backup::restore_snapshot(&profile, &src.file, &dest),
                    };
                    if let Err(e) = result {
                        let _ = std::fs::remove_dir(parent);
                        return Err(e.to_string());
                    }
                    Ok(Done::Message(
                        "Recovered as a copy".into(),
                        format!(
                            "Your current profile is unchanged. The new profile is in {}",
                            dest.display()
                        ),
                    ))
                })?;
            }
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn check_pairing_receiver(&self) {
        assert!(crate::background_check::enabled());
        let (code, addr) = invitation(&self.sync.panel.invitation).unwrap();
        assert!(addr.unwrap().ip().is_loopback());
        let key = syncui::key().unwrap();
        std::thread::spawn(move || {
            let (word, _) = pair::receive(
                &code,
                "Studio",
                addr,
                Duration::from_secs(12),
                false,
                &AtomicBool::new(false),
            )
            .unwrap();
            assert!(nus_sync::decode_key(&word) == Some(key));
        });
    }

    fn offer_device(&mut self) -> Result<(), String> {
        let key = syncui::key().ok_or("Connect a profile before adding a device.")?;
        let ip = if crate::background_check::enabled() {
            std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
        } else {
            pair::local_address().ok_or("Connect both computers to the same local network.")?
        };
        let listener = TcpListener::bind((ip, 0)).map_err(|e| e.to_string())?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let code = pair::new_code();
        self.standalone(Page::Offer);
        let panel = &mut self.sync.panel;
        panel.invitation = format!("{code} {addr}");
        panel.qr = qrcode::QrCode::new(panel.invitation.as_bytes()).ok();
        let (pt, pr) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        panel.peer = Some(pr);
        panel.approve = Some(tx);
        let cancel = panel.cancel.clone();
        let name = device();
        panel.run(false,move||{
            let peer=pair::offer_with_approval(&listener,&code,&nus_sync::encode_key(&key),&name,
                Duration::from_secs(180),false,&cancel,|addr|{
                    pt.send(addr).is_ok() && rx.recv_timeout(Duration::from_secs(20)).is_ok()
                        && syncui::key()==Some(key)
                })?;
            Ok(Done::Message("Key received".into(),format!("{peer} received the key. Confirm the destination on that device to start syncing.")))
        })
    }
    pub(crate) fn select_icloud(&self) -> Result<String, String> {
        icloud_folder()?;
        Ok(ICLOUD_PROFILE.to_string())
    }

    fn stage_sync(&mut self, requested_join: bool) -> Result<(), String> {
        let mut spec = Spec::default();
        let mut auth = None;
        let join = requested_join || self.me_card.intent == Intent::Join;
        match self.me_card.way {
            Way::Folder => {
                let input = self
                    .me_card
                    .draft_folder
                    .as_deref()
                    .ok_or("Choose a folder first.")?;
                let mut path = PathBuf::from(input);
                if self.me_card.icloud && path.is_relative() {
                    // Present a readable location in setup. Resolve relative names
                    // only inside Drive and persist the full path for the worker.
                    if !path
                        .components()
                        .all(|part| matches!(part, std::path::Component::Normal(_)))
                    {
                        return Err("Choose a folder inside iCloud Drive using Browse.".into());
                    }
                    let default = icloud_folder()?;
                    path = default
                        .parent()
                        .ok_or("iCloud Drive is unavailable.")?
                        .join(&path);
                }
                if self.me_card.icloud && !path.is_dir() && icloud_folder()? == path {
                    if join {
                        return Err("Waiting for NUS Profile in iCloud Drive. Check the folder on the first Mac and try again.".into());
                    }
                    // Never create a missing share, parent folder, or path typed by hand.
                    std::fs::create_dir(&path).map_err(|e| {
                        format!("Could not create NUS Profile in iCloud Drive. {e}")
                    })?;
                }
                spec.folder = Some(path);
            }
            Way::Forge => {
                let remote = self
                    .me_card
                    .draft_git
                    .clone()
                    .ok_or("Choose a repository first.")?;
                nus_sync::validate_git_remote(&remote).map_err(|e| e.to_string())?;
                if let Some(flow) = &self.me_card.flow {
                    auth = Some(flow.pending_auth(&remote)?);
                }
                spec.git = Some(remote);
            }
            Way::Here => return Err("Choose a destination first.".into()),
        }
        let prior = self.spec();
        let existing = syncui::key();
        if existing.is_none()
            && syncui::profile_dir()
                .join("sync/key")
                .try_exists()
                .map_err(|e| e.to_string())?
        {
            return Err("Unlock the existing key before continuing.".into());
        }
        let mode = self.me_card.sync_page;
        if join && mode == Page::Setup && existing.is_none() {
            self.page(Page::Pair);
            return Ok(());
        }
        let value = self.me_card.input.trim().to_string();
        let cancel = self.sync.panel.cancel.clone();
        let categories = (self.behavior.sync_personal, self.behavior.sync_session);
        let paired = if mode == Page::RetryKey {
            let (_, key, _) = self
                .sync
                .panel
                .paired
                .as_ref()
                .filter(|(s, _, at)| s == &spec && Instant::now() < *at)
                .ok_or("This key expired. Request a new code on the other device.")?;
            Some(*key)
        } else {
            None
        };
        self.sync.panel.error.clear();
        self.sync.panel.run(true, move || {
            let address = if mode == Page::Pair {
                Some(invitation(&value)?)
            } else {
                None
            };
            let root = destination(&spec, auth)?;
            if join && !nus_sync::enrollment::has_profile(&root).map_err(|e| e.to_string())? {
                return Err(
                    "Waiting for the first device’s files. Check the destination, then retry."
                        .into(),
                );
            }
            let key = if let Some((code, addr)) = address {
                let (word, _) = pair::receive(
                    &code,
                    &device(),
                    addr,
                    Duration::from_secs(120),
                    addr.is_none(),
                    &cancel,
                )
                .map_err(|e| format!("{e}  Ask the other device for a new invitation."))?;
                if cancel.load(Ordering::Acquire) {
                    return Err("Pairing cancelled".into());
                }
                nus_sync::decode_key(&word).ok_or("Invalid profile key")?
            } else if mode == Page::Words {
                nus_sync::decode_any(&value).ok_or("Check the recovery words and try again.")?
            } else {
                paired.or(existing).unwrap_or_else(nus_sync::new_key)
            };
            let preview = match inspect(&root, &key, join, categories) {
                Ok(p) => p,
                Err(e) if mode == Page::Pair => return Ok(Done::RetryPair(spec, key, e)),
                Err(e) => return Err(e),
            };
            Ok(Done::Checked(Review {
                spec,
                prior,
                existing,
                key,
                preview,
                categories,
                join,
                mode,
            }))
        })
    }

    fn accept_sync(&mut self) -> Result<(), String> {
        let review = self
            .sync
            .panel
            .review
            .clone()
            .ok_or("Review the destination first.")?;
        if review.other().is_some() && !review.changes_key() && self.sync.panel.replace.is_none() {
            return Err("Choose Use both or Replace before continuing.".into());
        }
        if review.changes_key() && self.me_card.sync_page != Page::Confirm(Tool::Switch) {
            self.page(Page::Confirm(Tool::Switch));
            return Ok(());
        }
        let auth = match (&self.me_card.flow, &review.spec.git) {
            (Some(flow), Some(remote)) => Some(flow.pending_auth(remote)?),
            _ => None,
        };
        self.sync.panel.error.clear();
        self.sync.panel.run(true, move || {
            let root = destination(&review.spec, auth)?;
            let now = inspect(&root, &review.key, review.join, review.categories)?;
            if now != review.preview {
                return Err(
                    "The destination changed during review. Go back and review the latest files."
                        .into(),
                );
            }
            Ok(Done::Verified(review))
        })
    }

    fn commit_sync(&mut self, review: Review) -> Result<(), String> {
        let guard = syncui::try_profile_write()?;
        self.refresh_shared_prefs();
        if self.spec() != review.prior
            || syncui::key() != review.existing
            || (self.behavior.sync_personal, self.behavior.sync_session) != review.categories
        {
            return Err("Your profile changed. Review the destination again.".into());
        }
        let profile = syncui::profile_dir();
        if review.existing.is_none()
            && profile
                .join("sync/key")
                .try_exists()
                .map_err(|e| e.to_string())?
        {
            return Err("Unlock your existing key first.".into());
        }
        let replace = review.changes_key() || self.sync.panel.replace == Some(true);
        let folder = review
            .spec
            .folder
            .as_ref()
            .map(|p| p.display().to_string())
            .or_else(|| replace.then(String::new));
        let git = review
            .spec
            .git
            .clone()
            .or_else(|| replace.then(String::new));
        let changed = Some(review.key) != review.existing;
        let joining = profile
            .join("sync/pending-join")
            .try_exists()
            .map_err(|e| e.to_string())?
            || syncui::pending_transfer() == Some(true);
        let same_destination = if review.spec.folder.is_some() {
            review.spec.folder == review.prior.folder
        } else {
            review.spec.git == review.prior.git
        };
        let resume = joining && !changed && same_destination;
        if joining && !replace && !same_destination && review.other().is_some() {
            return Err("Finish joining the first destination before adding another. You can also choose Replace.".into());
        }
        // The key can survive Continue locally. A fresh join with that key must
        // still prefer the incoming identity. Don't reset a partial join.
        let prefer = review.join && !resume;
        self.prepare_sync_identity()?;
        // Keep the old sign-in and key until the destination and user choices have
        // both been rechecked. Roll back any partially persisted local setup.
        let rollback = syncui::SetupRollback::capture(&profile, self.me_card.flow.is_some())?;
        let result = (|| -> Result<(), String> {
            if changed {
                syncui::save_key(&nus_sync::encode_key(&review.key))?;
            }
            if let Some(flow) = &self.me_card.flow {
                flow.commit()?;
            }
            self.save_destinations(&guard, folder, git)?;
            if prefer {
                nus_sync::prefer_incoming(&profile, &review.key).map_err(|e| e.to_string())?;
            }
            syncui::begin_transfer(review.join || resume)?;
            Ok(())
        })();
        if let Err(e) = result {
            let restored = rollback.restore();
            self.behavior.sync_folder = review
                .prior
                .folder
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            self.behavior.sync_git = review.prior.git.unwrap_or_default();
            self.save_prefs();
            restored?;
            return Err(e);
        }
        drop(guard);
        self.me_card.flow = None;
        self.me_card.seed(String::new());
        self.sync.panel.clear();
        self.start_transfer();
        Ok(())
    }

    pub(crate) fn resume_first_sync(&mut self) {
        if self.sync_ready() {
            if let Some(join) = syncui::pending_transfer() {
                self.me_card.intent = if join { Intent::Join } else { Intent::Create };
                self.page(Page::Transfer);
                self.sync.panel.error =
                    "Your first transfer is unfinished. Retry to continue setup.".into();
            }
        }
    }

    fn start_transfer(&mut self) {
        self.page(Page::Transfer);
        self.sync.panel.text = "Waiting for the first transfer…".into();
        if let Err(e) = self.try_sync_now() {
            self.sync.panel.error = e;
        }
    }

    pub(crate) fn transfer_result(&mut self, report: &nus_sync::Report) {
        if !self.me_card.open
            || self.me_card.step != Some(Step::Key)
            || self.me_card.sync_page != Page::Transfer
        {
            return;
        }
        if let Some(error) = report.errors.first() {
            self.sync.panel.error = if error.contains("retry after delivery") {
                "Still pending. Some files haven’t arrived intact. Wait for the first device to finish syncing, then retry.".into()
            } else {
                format!("Still pending. {error}")
            };
            return;
        }
        self.page(Page::Receipt);
        self.sync.panel.text = format!(
            "{} received · {} sent",
            report.pulled.len(),
            report.pushed.len()
        );
        if !report.kept.is_empty() {
            self.sync.panel.text.push_str(&format!(
                "\n{} local versions saved. Review them in Settings → Sync.",
                report.kept.len()
            ));
        }
        if !self.behavior.sync_folder.is_empty() {
            self.sync.panel.text.push_str(
                "\nSaved to the folder. Delivery to other devices depends on your cloud provider.",
            );
        }
        self.sync.panel.text.push_str(
            "\nKeep your recovery words somewhere private. Add another device in Settings → Sync.",
        );
    }

    pub(super) fn sync_next(&mut self) {
        if self.me_card.sync_page == Page::Offer && self.sync.panel.approval_deadline.is_some() {
            self.sync_tool(Tool::Allow);
            return;
        }
        if self.sync.panel.busy() {
            return;
        }
        if let Err(e) = self.submit_sync() {
            if self.me_card.step == Some(Step::Key) {
                self.sync.panel.error = e;
            } else {
                self.notice_problem("Profile sync", e);
            }
        }
        self.dirty = true;
    }
    fn submit_sync(&mut self) -> Result<(), String> {
        use Page::*;
        if let Some(tool) = self.sync.panel.focused_tool.take() {
            if self.secondary_sync_action() == Some(tool) {
                return self.do_tool(tool);
            }
        }
        match self.me_card.sync_page {
            Remote => {
                let remote = self.me_card.input.trim().to_string();
                nus_sync::validate_git_remote(&remote).map_err(|e| e.to_string())?;
                self.me_card.draft_git = Some(remote);
                self.page(
                    if self.me_card.intent == Intent::Join && syncui::key().is_none() {
                        Pair
                    } else {
                        Setup
                    },
                );
            }
            Setup => self.stage_sync(false)?,
            Pair | Words | RetryKey => self.stage_sync(true)?,
            Transfer if self.sync.rx.is_none() => self.start_transfer(),
            Transfer => {}
            Receipt => self.me_sync_done(),
            Versions => self.close_me_card(),
            Review => self.accept_sync()?,
            Offer => {}
            Recovery => self.do_tool(Tool::Reveal)?,
            Reveal if self.sync.panel.return_receipt => {
                self.sync.panel.key = None;
                self.sync.panel.expires = None;
                self.page(Receipt);
            }
            Reveal | Message => self.close_me_card(),
            Export => self.choose_sync_file(Choose::Save)?,
            Import => {
                let mut src = self
                    .sync
                    .panel
                    .source
                    .clone()
                    .ok_or("Open a backup file first.")?;
                src.key = Some(
                    nus_sync::from_paper(&self.me_card.input)
                        .ok_or("Check all 24 backup words.")?,
                );
                self.sync.panel.run(false, move || {
                    let info = src.preview()?;
                    Ok(Done::Preview(src, info))
                })?;
            }
            Restore => {
                if self.sync.panel.source.is_some() {
                    self.choose_sync_file(Choose::Destination)?
                }
            }
            Confirm(t) => {
                match t {
                    Tool::LaterSetup => {
                        self.keep_here()?;
                        self.me_continue_locally();
                        return Ok(());
                    }
                    Tool::Switch => return self.accept_sync(),
                    Tool::RestoreVersion => {
                        let v = self
                            .sync
                            .panel
                            .versions
                            .get(self.sync.panel.index)
                            .ok_or("Select a saved version first.")?;
                        let args = serde_json::json!({"lost":v["lost"],"keep":"mine"});
                        self.sync_remote("resolve", &args)
                            .ok_or("Restore unavailable")??;
                        self.open_saved_versions()?;
                        return Ok(());
                    }
                    Tool::Local => self.keep_here()?,
                    Tool::Forget => {
                        self.keep_here()?;
                        syncui::forget_key()?;
                    }
                    Tool::Rotate => {
                        self.start_panel_job("rotate")?;
                        return Ok(());
                    }
                    Tool::DisconnectFolder => self.sync_destinations(Some(String::new()), None)?,
                    Tool::DisconnectGit => self.sync_destinations(None, Some(String::new()))?,
                    _ => return Err("Unknown sync action.".into()),
                }
                self.close_me_card();
            }
        }
        Ok(())
    }

    fn secondary_sync_action(&self) -> Option<Tool> {
        match self.me_card.sync_page {
            Page::Transfer if self.sync.rx.is_none() => Some(Tool::LaterSetup),
            Page::Receipt => Some(Tool::Recovery),
            Page::RetryKey => Some(Tool::ChangeCode),
            _ => None,
        }
    }
    pub(super) fn sync_cycle(&mut self, reverse: bool) {
        if self.sync.panel.busy() {
            return;
        }
        self.dirty = true;
        if let Some(tool) = self.secondary_sync_action() {
            self.sync.panel.focused_tool = self.sync.panel.focused_tool.is_none().then_some(tool);
            return;
        }
        if self.me_card.sync_page == Page::Review {
            if self
                .sync
                .panel
                .review
                .as_ref()
                .is_some_and(|r| r.other().is_some() && !r.changes_key())
            {
                self.sync.panel.replace = Some(self.sync.panel.replace.map_or(reverse, |v| !v));
                self.sync.panel.error.clear();
            }
            return;
        }
        let pages = self.setup_pages();
        let old = self.me_card.sync_page;
        if let Some(i) = pages.iter().position(|p| *p == old) {
            let next = pages[(i + if reverse { pages.len() - 1 } else { 1 }) % pages.len()];
            self.change_method(next);
        }
    }

    fn setup_pages(&self) -> &'static [Page] {
        if self.me_card.intent == Intent::Join && syncui::key().is_none() {
            &[Page::Pair, Page::Words]
        } else if self.me_card.intent == Intent::Create {
            &[Page::Setup]
        } else {
            &[Page::Setup, Page::Pair, Page::Words]
        }
    }

    fn change_method(&mut self, next: Page) {
        let old = self.me_card.sync_page;
        if old == next {
            return;
        }
        let draft = self.sync.panel.draft.take();
        if old.typing() && !self.me_card.input.is_empty() {
            self.sync.panel.draft = Some((old, self.me_card.input.clone()));
        } else if let Some((p, s)) = &draft {
            if *p != next {
                self.sync.panel.draft = Some((*p, s.clone()));
            }
        }
        self.page(next);
        if let Some((p, s)) = draft {
            if p == next {
                self.me_card.seed(s);
            }
        }
    }

    pub(super) fn sync_back(&mut self) -> bool {
        if self.sync.panel.committing(self.me_card.sync_page) {
            return true;
        }
        if self.me_card.step != Some(Step::Key) {
            self.sync.panel.picker = None;
            return false;
        }
        match self.me_card.sync_page {
            Page::Confirm(Tool::RestoreVersion) => {
                self.page(Page::Versions);
                return true;
            }
            Page::Confirm(Tool::LaterSetup) => {
                self.page(Page::Transfer);
                self.sync.panel.text =
                    "Setup is saved on this device. Retry to finish the first transfer.".into();
                return true;
            }
            Page::Confirm(Tool::Switch) => {
                self.sync.panel.cancel_review_check();
                self.page(Page::Review);
                return true;
            }
            Page::Transfer => {
                if !self.me_card.first {
                    self.close_me_card();
                }
                return true;
            }
            Page::Receipt => {
                self.me_sync_done();
                return true;
            }
            Page::Reveal | Page::Recovery if self.sync.panel.return_receipt => {
                self.sync.panel.key = None;
                self.sync.panel.expires = None;
                self.page(Page::Receipt);
                return true;
            }
            Page::Review => {
                self.sync.panel.cancel_review_check();
                let method = self
                    .sync
                    .panel
                    .review
                    .take()
                    .map_or(Page::Setup, |v| v.mode);
                self.page(if method == Page::Pair {
                    Page::RetryKey
                } else {
                    method
                });
                if let Some((page, text)) = self.sync.panel.draft.take() {
                    if page == method {
                        self.me_card.seed(text);
                    }
                }
                return true;
            }
            _ => {}
        }
        if self.sync.panel.standalone {
            self.close_me_card();
            return true;
        }
        let page = self.me_card.sync_page;
        let direct = self.sync.panel.direct;
        self.sync.panel.clear();
        self.sync.panel.direct = direct;
        self.me_card.sync_page = Page::Setup;
        if direct && page != Page::Remote {
            self.page(Page::Remote);
            self.me_card
                .seed(self.me_card.draft_git.clone().unwrap_or_default());
            return true;
        }
        self.sync.panel.direct = false;
        false
    }

    fn panel_job_tick(&mut self, name: &str) {
        let result = self
            .sync_remote("job", &serde_json::json!({}))
            .unwrap_or_else(|| Err("Sync stopped.".into()));
        if result.as_ref().is_ok_and(|v| v.get("running").is_some()) {
            return;
        }
        self.sync.panel.running_cli = None;
        match result {
            Err(e) => self.sync_message("Could not finish", e),
            Ok(value) => {
                let data = &value["result"];
                if name == "devices" {
                    let mut rows = Vec::new();
                    for m in data["devices"].as_array().into_iter().flatten() {
                        let label = m["device"]
                            .as_str()
                            .unwrap_or("Device")
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(25)
                            .collect::<String>();
                        let tag = m["tag"]
                            .as_str()
                            .map(|t| format!(" · {t}"))
                            .unwrap_or_default();
                        let here = if m["this"] == true {
                            " (this device)"
                        } else {
                            ""
                        };
                        let count = m["files"].as_u64().unwrap_or(0);
                        rows.push(format!(
                            "{label}{tag}{here}\nPublished {} · {count} {}",
                            published_age(m["at"].as_u64().unwrap_or(0)),
                            if count == 1 { "file" } else { "files" }
                        ));
                    }
                    self.sync_message(
                        "Devices with published copies",
                        "No devices have published yet.".into(),
                    );
                    self.sync.panel.devices = rows;
                } else if data["unfinished"].as_array().is_some_and(|a| !a.is_empty()) {
                    self.sync_message(
                        "Key replaced · sync pending",
                        "Retry sync to finish. Record the new recovery words before pairing again."
                            .into(),
                    );
                } else {
                    self.sync_message("Key replaced","Save the new recovery words, then pair your other devices again. Old copies remain readable with the old key.".into());
                }
            }
        }
    }
    pub(crate) fn sync_panel_tick(&mut self) {
        self.snapshot_tick();
        if !self.me_card.open {
            return;
        }
        if let Some(name) = self.sync.panel.running_cli {
            self.panel_job_tick(name);
            return;
        }
        if self
            .sync
            .panel
            .paired
            .as_ref()
            .is_some_and(|(_, _, until)| Instant::now() >= *until)
        {
            self.sync.panel.paired = None;
            if self.me_card.sync_page == Page::RetryKey {
                self.page(Page::Pair);
                self.sync.panel.error =
                    "Request a new pairing code. The previous key expired.".into();
            }
        }
        if let Some(at) = self.sync.panel.approval_deadline {
            let remaining = at.saturating_duration_since(Instant::now()).as_secs();
            if remaining != self.sync.panel.approval_seconds {
                self.sync.panel.approval_seconds = remaining;
                self.dirty = true;
            }
            if Instant::now() >= at {
                self.sync.panel.approval_deadline = None;
                self.sync.panel.approve = None;
            }
        }
        if self.sync.panel.expires.is_some_and(|t| Instant::now() >= t) {
            self.sync.panel.key = None;
            self.sync.panel.expires = None;
            self.page(Page::Recovery);
        }
        if let Some(result) = self.sync.panel.picker.as_mut().and_then(|(_, p)| p.poll()) {
            let (choice, _) = self.sync.panel.picker.take().unwrap();
            let result = match result {
                Ok(Some(path)) => self.picked_sync_file(choice, path),
                Ok(None) => {
                    if matches!(choice, Choose::File) {
                        self.close_me_card()
                    }
                    Ok(())
                }
                Err(e) => Err(e),
            };
            if let Err(e) = result {
                self.notice_problem("Could not use this location", e)
            }
            self.dirty = true;
        }
        if let Some(addr) = self
            .sync
            .panel
            .peer
            .as_ref()
            .and_then(|rx| rx.try_recv().ok())
        {
            self.sync.panel.peer = None;
            self.sync.panel.approval_deadline = Some(Instant::now() + Duration::from_secs(20));
            self.sync.panel.text = format!(
                "{} entered your code. Only approve if this is the device you’re pairing.",
                addr.ip()
            );
            self.dirty = true;
        }
        let Some(rx) = self.sync.panel.worker.as_ref() else {
            return;
        };
        let result = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("The operation stopped. Please retry.".into()),
            Ok(result) => result,
        };
        self.sync.panel.worker = None;
        self.dirty = true;
        match result {
            Ok(Done::RetryPair(spec, key, e)) => {
                self.sync.panel.paired =
                    Some((spec, key, Instant::now() + Duration::from_secs(180)));
                self.page(Page::RetryKey);
                self.sync.panel.error = format!("Key received. {e} Retry within 3 minutes.");
            }
            Ok(Done::Verified(review)) => {
                if let Err(e) = self.commit_sync(review) {
                    self.sync.panel.error = e;
                }
            }
            Ok(Done::Checked(review)) => {
                if review.mode == Page::Pair {
                    self.sync.panel.paired = Some((
                        review.spec.clone(),
                        review.key,
                        Instant::now() + Duration::from_secs(180),
                    ));
                }
                if review.mode == Page::Words {
                    self.sync.panel.draft = Some((Page::Words, self.me_card.input.clone()));
                }
                self.sync.panel.replace = None;
                self.sync.panel.review = Some(review);
                self.page(Page::Review);
            }
            Ok(Done::Preview(src, info)) => {
                self.sync.panel.source = Some(src);
                self.sync.panel.text = format!(
                    "{} · {}\nA new Recovered NUS folder will be created. Your active profile stays untouched. Rules and layouts are saved for review.",
                    copy_info(&info), published_age(info.created)
                );
                self.page(Page::Restore);
            }
            Ok(Done::Message(title, text)) => self.sync_message(&title, text),
            Err(e) if self.me_card.sync_page == Page::Offer => {
                self.sync_message("Pairing stopped", e)
            }
            Err(e) => self.sync.panel.error = e,
        }
    }

    fn snapshot_tick(&mut self) {
        if let Some(rx) = &self.sync.snapshot {
            let err = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Ok(result) => result.err(),
                Err(_) => Some("The snapshot worker stopped.".into()),
            };
            self.sync.snapshot = None;
            if let Some(e) = err {
                self.notice_problem("Could not save a local snapshot", e)
            }
        }
        if !self.behavior.sync_snapshots
            || crate::private::enabled()
            || !self
                .windows
                .first()
                .is_none_or(|w| w.ordinal == self.ordinal)
            || self.me_card.open
            || self.sync.rx.is_some()
            || self
                .sync
                .last_snapshot
                .is_some_and(|t| t.elapsed() < Duration::from_secs(900))
        {
            return;
        }
        let Ok(guard) = syncui::try_profile_write() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.sync.last_snapshot = Some(Instant::now());
        self.library.flush(true);
        match std::thread::Builder::new()
            .name("profile snapshot".into())
            .spawn(move || {
                let result = backup::snapshot(&syncui::profile_dir())
                    .map(|_| ())
                    .map_err(|e| e.to_string());
                drop(guard);
                let _ = tx.send(result);
            }) {
            Ok(_) => self.sync.snapshot = Some(rx),
            Err(e) => self.notice_problem("Could not start local backup", e.to_string()),
        }
    }

    pub(super) fn draw_sync_panel(
        &mut self,
        scene: &mut Scene,
        title: Style,
        x: f32,
        mut y: f32,
        w: f32,
        foot: f32,
    ) {
        use Page::*;
        let page = self.me_card.sync_page;
        let panel = &self.sync.panel;
        let busy = panel.busy();
        let committing = panel.committing(page);
        let has_key =
            matches!(page, Page::Setup | Page::Pair | Page::Words) && syncui::key().is_some();
        let error = panel.error.clone();
        let mut text = String::new();
        let mut next = "NEXT";
        let mut hint = "";
        let mut actions = Vec::new();
        let mut back = if panel.standalone { "CANCEL" } else { "BACK" };
        let message_title = panel.heading.clone();
        let heading=match page{
            Remote=>{hint="SSH, HTTPS or local repository path";text="Use a dedicated private repository. Your system Git credentials stay on this device.".into();"Connect a Git remote"}
            Setup|Pair|Words=>{
                if self.setup_pages().len()>1 {
                    for method in self.setup_pages() {
                        actions.push(match method {Setup=>Tool::Create,Pair=>Tool::Receive,_=>Tool::Recover})
                    }
                }
                next="REVIEW";
                if page==Pair {
                    hint="Code and address";
                    text="On the other computer choose Add a device in Sync. Enter its code and address together, then approve the connection there.".into();
                    "Pair with another device"
                }else if page==Words {
                    hint="24 words or a NUS key";
                    text="Enter the recovery words in order. We’ll check this destination before saving the key.".into();
                    "Recover your profile"
                }else{
                    text=if has_key && self.me_card.intent==Intent::Create {"Use this device’s saved key. To bring in a different profile, go back and choose Join."}
                        else if has_key {"Use this device’s saved key. For another profile, choose Pair or Recovery words."}
                        else if self.me_card.intent==Intent::Create {"We’ll check this destination before saving a new encrypted profile."}
                        else {"Start a new encrypted profile here. Already have a profile? Pair with your other device or use your recovery words."}.into();
                    if has_key{"Connect this profile"}else if self.me_card.intent==Intent::Create{"Create an encrypted profile"}else{"Create or join a profile"}
                }
            }
            RetryKey=>{
                actions.push(Tool::ChangeCode);
                next="RETRY";
                text="Your key arrived. Retry this destination within three minutes without pairing again.".into();
                "Check the destination"
            }
            Review=>{
                if let Some(r)=&panel.review{
                    text=r.summary(panel.replace);
                    next=if r.changes_key(){"REVIEW SWITCH"}else if r.join{"JOIN & SYNC"}else{"START SYNC"};
                    if r.other().is_some() && !r.changes_key() {
                        actions.extend([Tool::Add,Tool::Replace]);
                        if panel.replace.is_none() {next="";}
                    }
                }
                "Review sync"
            }
            Transfer=>{
                back="";
                next="";
                text=panel.text.clone();
                if self.sync.rx.is_none(){
                    next="RETRY";
                    actions.push(Tool::LaterSetup);
                    "First transfer pending"
                }else{"Syncing your profile"}
            }
            Receipt=>{
                text=panel.text.clone();
                next="CONTINUE";
                back="";
                actions.push(Tool::Recovery);
                "First transfer complete"
            }
            Versions=>{
                next="DONE";
                back="";
                if let Some(item)=panel.versions.get(panel.index){
                    let file=item["file"].as_str().unwrap_or("Profile file");
                    let age=published_age(item["at"].as_u64().unwrap_or(0));
                    text=format!("{} of {} · {age}\n{file}\nSaved when sync replaced a local copy. Restoring changes this device and will sync on the next transfer.",panel.index+1,panel.versions.len());
                    actions.push(Tool::RestoreVersion);
                    if panel.index>0 { actions.push(Tool::Later); }
                    if panel.index+1<panel.versions.len(){ actions.push(Tool::Earlier); }
                }else{text="No saved versions to review.".into();}
                "Saved local versions"
            }
            Recovery=>{
                text="These 24 words unlock your encrypted profile on another device. Keep them private. Anyone with them and a copy can read your data.".into();
                next="SHOW WORDS";"Profile recovery"
            }
            Reveal=>{next="HIDE";back="";"Write down your recovery words"}
            Export=>{next="I SAVED THEM · EXPORT";"Save these separate backup words"}
            Import=>{hint="24 backup words";text="Use the words for this backup file. NUS will verify the contents before you choose where to restore.".into();next="PREVIEW";"Open an encrypted backup"}
            Restore=>{
                text=panel.text.clone();
                next=if panel.source.is_some(){"RESTORE AS COPY"}else{""};
                if panel.index>0 { actions.push(Tool::Later); }
                if panel.index+1<panel.files.len(){ actions.push(Tool::Earlier); }
                "Restore a profile"
            }
            Confirm(t)=>{
                text=match t{
                    Tool::LaterSetup=>"Stop the pending sync on this device and continue locally? Your key stays here. You can reconnect later in Settings → Sync.",
                    Tool::Switch=>"The profile is verified. Switching disconnects all current destinations and replaces this device’s key. Save the previous recovery words first. Existing remote copies stay in place.",
                    Tool::RestoreVersion=>"Replace the current file with this saved version? The change will be shared on the next sync.",
                    Tool::Local=>"Stop syncing through Git and folders on this device. This keeps the local profile, recovery key and existing remote copies.",
                    Tool::Rotate=>"Replace the shared key for future changes. You’ll need new recovery words and must pair other devices again. Old copies remain accessible with the old key.",
                    Tool::Forget=>"Disconnect all destinations and remove the key from this device. Make sure you have another device or your recovery words first.",
                    _=>"Stop using this destination on this device. Existing remote copies will remain in place."
                }.into();
                next="CONFIRM";t.title()
            }
            Offer=>{
                next="";
                if panel.text.is_empty(){
                    text=format!("{}\nEnter both on the other device. The invitation works once and expires in three minutes.",panel.invitation);
                }else{
                    text=panel.text.clone();
                    if let Some(until)=panel.approval_deadline {
                        text.push_str(&format!("\nPress Return to allow · {}s remaining",until.saturating_duration_since(Instant::now()).as_secs()));
                        if panel.approve.is_some(){actions.push(Tool::Allow)}
                    }
                }
                "Add a device"
            }
            Message => {
                next = "DONE";
                back = "";
                text = if panel.devices.is_empty() {
                    panel.text.clone()
                } else {
                    let start = panel.index * DEVICE_PAGE;
                    let end = (start + DEVICE_PAGE).min(panel.devices.len());
                    if start > 0 { actions.push(Tool::Later); }
                    if end < panel.devices.len() { actions.push(Tool::Earlier); }
                    panel.devices[start..end].join("\n")
                };
                if message_title.is_empty() { "Profile sync" } else { message_title.as_str() }
            }
        }.to_string();
        let ui = self.ui();
        let dim = Style {
            color: self.theme.dim,
            ..ui
        };
        let line = self.px(19.);
        self.me_title(scene, title, x, y + title.px, &heading);
        y += title.px + self.px(14.);
        if busy && page != Offer {
            text = match page {
                Pair => "Connecting… Approve the request on the other computer.",
                Setup | Words => "Checking the destination…",
                Export | Import | Restore => "Verifying the backup…",
                _ => "Working…",
            }
            .into();
            actions.clear();
            hint = "";
            next = "";
            back = if committing { "" } else { "CANCEL" };
        }
        if !actions.is_empty() {
            let mut left = x;
            for tool in actions {
                let selected = matches!(
                    (tool, page),
                    (Tool::Receive, Pair)
                        | (Tool::Recover, Words)
                        | (Tool::Create, Setup)
                        | (Tool::Allow, _)
                ) || self.sync.panel.focused_tool == Some(tool)
                    || (tool == Tool::Add && self.sync.panel.replace == Some(false))
                    || (tool == Tool::Replace && self.sync.panel.replace == Some(true));
                left += self.me_button(
                    scene,
                    left,
                    y + self.px(16.),
                    &if tool == Tool::Create && has_key {
                        "SAVED KEY".into()
                    } else {
                        tool.title().to_uppercase()
                    },
                    selected,
                    CardHit::Sync(tool),
                ) + self.px(6.);
            }
            y += self.px(40.);
        }
        if !hint.is_empty() {
            y = self.me_input(scene, x, y, w, hint) + self.px(8.)
        }
        let mut width = w;
        if page == Offer && self.sync.panel.text.is_empty() {
            if let Some(qr) = self.sync.panel.qr.as_ref() {
                let n = qr.width();
                let unit = (self.px(128.).min(foot - y - self.px(28.)) / (n + 8) as f32)
                    .floor()
                    .max(1.);
                let side = unit * (n + 8) as f32;
                let ox = (x + w - side).floor();
                let oy = y.floor();
                scene.rect(Rect::new(ox, oy, side, side), [1.; 4]);
                for row in 0..n {
                    for col in 0..n {
                        if qr[(col, row)] == qrcode::Color::Dark {
                            scene.rect(
                                Rect::new(
                                    ox + (col + 4) as f32 * unit,
                                    oy + (row + 4) as f32 * unit,
                                    unit,
                                    unit,
                                ),
                                [0., 0., 0., 1.],
                            );
                        }
                    }
                }
                width -= side + self.px(14.);
            }
        }
        if matches!(page, Export | Reveal) && !busy {
            if let Some(k) = self.sync.panel.key {
                let words = nus_sync::paper_key(&k);
                let step = ((foot - y - self.px(44.)) / 8.).clamp(self.px(10.), self.px(20.));
                let style = Style {
                    px: self.px(14.).min(step * 0.82),
                    ..ui
                };
                for (i, word) in words.split_whitespace().enumerate() {
                    self.fonts.draw(
                        scene,
                        style,
                        x + (i / 8) as f32 * w / 3.,
                        y + step * ((i % 8 + 1) as f32),
                        &format!("{:02}  {}", i + 1, word),
                    );
                }
                y += step * 8. + self.px(4.);
                text = if page == Export {
                    "Store these separately from your file."
                } else {
                    "Keep private · hides after 90 seconds"
                }
                .into();
            }
        }
        if !error.is_empty() {
            text = error
        }
        for paragraph in text.lines() {
            for line_text in crate::reader::wrap_article(&self.fonts, dim, paragraph, width) {
                if y + line > foot - self.px(20.) {
                    break;
                }
                y += line;
                self.fonts.draw(scene, dim, x, y, &line_text);
            }
        }
        let mut left = x;
        if !next.is_empty() {
            left += self.me_button(
                scene,
                x,
                foot,
                next,
                self.sync.panel.focused_tool.is_none(),
                CardHit::Next,
            ) + self.px(10.)
        }
        if !back.is_empty() {
            self.me_button(scene, left, foot, back, false, CardHit::Back);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sync_folder_label_keeps_local_paths_and_names_icloud_subfolders() {
        let local = PathBuf::from("/Volumes/Work/NUS Profile");
        assert_eq!(folder_label(&local), local.display().to_string());
        #[cfg(target_os = "macos")]
        {
            let root = icloud_root().unwrap();
            assert_eq!(folder_label(&root), "iCloud Drive");
            assert_eq!(folder_label(&root.join("Work/NUS Profile")), "iCloud Drive / Work/NUS Profile");
            let sibling = root.with_file_name("com~apple~CloudDocs-backup");
            assert_eq!(folder_label(&sibling), sibling.display().to_string());
        }
    }

    #[test]
    fn cancel_discards_an_already_queued_verification_result() {
        let mut panel = Panel::default();
        let (tx, rx) = mpsc::channel();
        panel.worker = Some(rx);
        tx.send(Err("queued".into())).unwrap();
        panel.cancel_review_check();
        assert!(!panel.busy());
        assert!(tx.send(Err("late".into())).is_err());
    }

    #[test]
    fn accepts_card_and_cli_invitations_with_separate_recovery() {
        let addr = "127.0.0.1:9876".parse().unwrap();
        for input in [
            "7-orbit-ledger 127.0.0.1:9876",
            "nus sync pair 7-orbit-ledger --to 127.0.0.1:9876",
        ] {
            assert_eq!(
                invitation(input).unwrap(),
                ("7-orbit-ledger".into(), Some(addr))
            );
        }
        assert!(invitation("7-orbit-ledger 127.0.0.1:9876 extra").is_err());
        assert!(invitation("7-orbit-ledger").is_err());
        assert_eq!(invitation("7-orbit-ledger --discover").unwrap().1, None);
        assert!(Page::Words.secret() && Page::Import.secret());
    }
}
