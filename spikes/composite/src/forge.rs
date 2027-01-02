//! The third way for the profile: a private repo on a forge you already
//! have. GitHub (sign in from the card, or paste a token), Forgejo, Gitea
//! or GitLab (a token). nus finds or makes `nus-profile`, private, and the
//! git carrier does the rest — sealed files only, as ever. The token stays
//! in profile/sync/forge.token: never in a URL, never in git's config,
//! never on the carrier; git gets it as a header per command.
//!
//! The web calls go through `curl` on a worker; the card reads the phase
//! each frame.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Default for guided onboarding and ordinary sign-in. The CLI can explicitly
/// select an existing private GitHub repository with a GitHub App.
#[cfg(not(any(debug_assertions, test)))]
pub const REPO: &str = "nus-profile";

#[cfg(any(debug_assertions, test))]
const fn fixture_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let prefix = b"nus-sync-check-";
    if bytes.len() != prefix.len() + 16 { return false; }
    let mut i = 0;
    while i < bytes.len() {
        if i < prefix.len() {
            if bytes[i] != prefix[i] { return false; }
        } else if !matches!(bytes[i], b'a'..=b'f' | b'0'..=b'9') {
            return false;
        }
        i += 1;
    }
    true
}

#[cfg(any(debug_assertions, test))]
pub const REPO: &str = match option_env!("NUS_TEST_FORGE_REPO") {
    Some(name) if fixture_name(name) => name,
    Some(_) => panic!("NUS_TEST_FORGE_REPO requires nus-sync-check- followed by 16 lowercase hex digits"),
    None => "nus-profile",
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Kind {
    #[default]
    GitHub,
    Forgejo,
    Gitea,
    GitLab,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::GitHub, Kind::Forgejo, Kind::Gitea, Kind::GitLab];

    pub fn name(self) -> &'static str {
        match self {
            Kind::GitHub => "GitHub",
            Kind::Forgejo => "Forgejo",
            Kind::Gitea => "Gitea",
            Kind::GitLab => "GitLab",
        }
    }

    /// Where it usually lives; Forgejo's home is Codeberg.
    pub fn default_host(self) -> &'static str {
        match self {
            Kind::GitHub => "https://github.com",
            Kind::Forgejo => "https://codeberg.org",
            Kind::Gitea => "https://gitea.com",
            Kind::GitLab => "https://gitlab.com",
        }
    }

    /// Where a token is made, for the card's hint.
    pub fn token_hint(self) -> &'static str {
        match self {
            Kind::GitHub => "fine-grained token · private nus-profile · Contents read and write",
            Kind::Forgejo | Kind::Gitea => "settings › applications › generate token · repository read and write",
            Kind::GitLab => "private nus-profile · read_api and write_repository",
        }
    }

    /// The username git speaks the token with, over Basic auth.
    pub(crate) fn git_user(self, login: &str) -> String {
        match self {
            Kind::GitHub => "x-access-token".into(),
            Kind::GitLab => "oauth2".into(),
            Kind::Forgejo | Kind::Gitea => login.to_string(),
        }
    }
}

/// What the profile remembers about its forge (the token is a file apart).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Forge {
    pub kind: Kind,
    /// Scheme and host, no trailing slash.
    pub host: String,
    pub user: String,
    pub repo: String,
    pub clone_url: String,
}

impl Forge {
    /// `github · seb/nus-profile`
    pub fn word(&self) -> String {
        format!("{} · {}/{}", self.kind.name().to_lowercase(), self.user, self.repo)
    }
}

/// An explicit owner/name, never a URL or a request to create a repository.
#[derive(Clone)]
struct ExistingGitHub {
    owner: String,
    name: String,
}

impl ExistingGitHub {
    fn valid(owner: &str, name: &str) -> bool {
        (1..=39).contains(&owner.len())
            && owner.split('-').all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
            && (1..=100).contains(&name.len())
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            && !name.ends_with('.') && !name.to_ascii_lowercase().ends_with(".git")
            && !name.eq_ignore_ascii_case("nus-profile")
    }

    fn parse(value: &str) -> Result<Self, String> {
        let (owner, name) = value.split_once('/').filter(|(o, n)| Self::valid(o, n))
            .ok_or("Choose a separate, existing private GitHub repository as owner/name.")?;
        Ok(Self { owner: owner.into(), name: name.into() })
    }

    fn verify(&self, user: &str, get: impl FnOnce(&str) -> Result<(u16, String), String>) -> Result<String, String> {
        if self.owner != user {
            return Err("Sign in as the owner of the selected GitHub repository.".into());
        }
        let (code, body) = get(&format!("https://api.github.com/repos/{user}/{}", self.name))?;
        if code != 200 {
            return Err(format!("GitHub could not verify {user}/{} ({code}). Check App access.", self.name));
        }
        private_repo(Kind::GitHub, Kind::GitHub.default_host(), user, &body, "clone_url", Some(&self.name))
    }
}

fn sync_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_default().join("profile").join("sync")
}

fn forge_path() -> PathBuf {
    sync_dir().join("forge.json")
}

fn token_path() -> PathBuf {
    sync_dir().join("forge.token")
}

pub fn load() -> Option<Forge> {
    let s = std::fs::read_to_string(forge_path()).ok()?;
    serde_json::from_str(&s).ok()
}

// Bind credentials to the verified account and repo inside the encrypted
// record. forge.json remains a cheap label lookup that never unlocks a vault.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Credential {
    forge: Forge,
    access: String,
    renewal: Option<Renewal>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Renewal {
    client_id: String,
    refresh: String,
    expires: u64,
}

static SIGN_IN: Mutex<()> = Mutex::new(());
static REFRESH: Mutex<()> = Mutex::new(());

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()
}

impl Credential {
    fn header(&self) -> String {
        let login = self.forge.kind.git_user(&self.forge.user);
        format!("Basic {}", base64(format!("{login}:{}", self.access).as_bytes()))
    }

    fn read(path: &std::path::Path, expected: &Forge) -> Result<Self, String> {
        let text = crate::protected_state::read_text(path)
            .map_err(|_| "Could not unlock the Git sign-in. Check the keychain or sign in again.")?;
        let record = if text.starts_with('{') {
            serde_json::from_str::<Self>(&text).map_err(|_| "Check the saved Git sign-in.")?
        } else {
            // Legacy token-only records have no authenticated repo binding.
            if expected.repo != REPO { return Err("Sign in to the selected repository again.".into()); }
            Self { forge: expected.clone(), access: text.trim().into(), renewal: None }
        };
        if record.forge != *expected || !valid_host(expected.kind, &expected.host)
            || (expected.repo != REPO && (expected.kind != Kind::GitHub
                || !ExistingGitHub::valid(&expected.user, &expected.repo)))
            || !valid_repo(&expected.host, &expected.user, &expected.repo, &expected.clone_url)
            || record.access.is_empty() || record.access.chars().any(char::is_control) {
            return Err("Check the Git account and sign in again.".into());
        }
        Ok(record)
    }

    // Preflight metadata persistence. If its final atomic replace fails, keep
    // the previous account usable. Never put the access token in metadata.
    fn save(&self, dir: &std::path::Path) -> Result<(), String> {
        use std::io::Write;
        std::fs::create_dir_all(dir).map_err(|_| "Cannot create the Git sign-in folder")?;
        let path = dir.join("forge.token");
        let meta = dir.join("forge.json");
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| "Cannot save the Git account")?;
        serde_json::to_writer(tmp.as_file_mut(), &self.forge).map_err(|_| "Cannot store the Git account")?;
        tmp.flush().and_then(|_| tmp.as_file().sync_all()).map_err(|_| "Cannot save the Git account")?;
        let prior = match crate::protected_state::read_text(&path) {
            Ok(value) => Some(value),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err("Unlock the keychain to change Git accounts.".into()),
        };
        let bytes = serde_json::to_vec(self).map_err(|_| "Could not encode the sign-in")?;
        crate::protected_state::write(&path, &bytes)
            .map_err(|_| "Cannot save the Git sign-in. Check the keychain and retry.")?;
        if Self::read(&path, &self.forge).as_ref() == Ok(self) && tmp.persist(meta).is_ok() {
            return Ok(());
        }
        match prior {
            Some(old) => crate::protected_state::write(&path, old.as_bytes()),
            None => std::fs::remove_file(&path),
        }.map_err(|_| "Could not restore the previous Git sign-in. Sign in again.")?;
        Err("Could not verify the saved Git account. The previous sign-in was preserved.".into())
    }
}

pub fn token() -> Option<String> {
    let f = load()?;
    token_for(&f)
}

fn token_for(f: &Forge) -> Option<String> {
    let record = Credential::read(&token_path(), f).ok()?;
    if record.renewal.is_some_and(|r| now() >= r.expires) { return None; }
    Some(record.access)
}

pub fn forget() -> Result<(), String> {
    let _guard = SIGN_IN.lock().map_err(|_| "Git sign-in unavailable")?;
    for path in [token_path(), forge_path()] {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err("Could not remove the saved Git account. Check profile permissions and retry.".into()),
        }
    }
    Ok(())
}

/// Worker only. A missing vault credential for the selected forge must never
/// silently fall back to an unrelated Git helper. Manual remotes use native Git.
pub fn sync_auth(remote: &str) -> Result<Option<String>, String> {
    let _refresh = REFRESH.lock().map_err(|_| "Cannot refresh Git sign-in")?;
    let Some(f) = load() else {
        if forge_path().try_exists().unwrap_or(true) || token_path().try_exists().unwrap_or(true) {
            return Err("Could not read the saved Git account.".into());
        }
        return Ok(None);
    };
    if f.clone_url != remote { return Ok(None); }
    let record = Credential::read(&token_path(), &f)?;
    let Some(renewal) = record.renewal.as_ref().filter(|r| r.expires <= now() + 120) else {
        return Ok(Some(record.header()));
    };
    let body = serde_json::json!({
        "client_id": renewal.client_id, "grant_type": "refresh_token", "refresh_token": renewal.refresh,
    });
    let (code, response) = http("POST", "https://github.com/login/oauth/access_token",
        &["Accept: application/json".into()], Some(&body.to_string()))?;
    let (access, next) = github_tokens(&renewal.client_id, &json(&response))
        .filter(|(_, renewal)| code == 200 && renewal.is_some())
        .ok_or("GitHub sign-in expired. Connect your account again.")?;
    let _guard = SIGN_IN.lock().map_err(|_| "Cannot renew Git sign-in")?;
    // Sign-out or an account switch can win while the request is in flight.
    if load().as_ref() != Some(&f) || Credential::read(&token_path(), &f)? != record {
        return Err("Git account changed. Retry sync.".into());
    }
    let updated = Credential { forge: f, access, renewal: next };
    updated.save(&sync_dir())?;
    Ok(Some(updated.header()))
}

/// Plain base64, for one header.
pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

// ── The web, through curl ────────────────────────────────────────────────

/// Pass both authentication headers and request bodies through stdin.
fn request_config(headers: &[String], body: Option<&str>) -> Result<String, String> {
    fn quoted(s: &str) -> Result<String,String> {
        if s.chars().any(char::is_control) { return Err("Invalid request value".into()); }
        Ok(s.replace('\\', "\\\\").replace('"', "\\\""))
    }
    let mut config = String::new();
    for h in headers {
        config.push_str(&format!("header = \"{}\"\n", quoted(h)?));
    }
    if let Some(b) = body {
        config.push_str("header = \"Content-Type: application/json\"\n");
        config.push_str(&format!("data-raw = \"{}\"\n", quoted(b)?));
    }
    Ok(config)
}

/// One HTTPS request. Avoid following redirects with custom API tokens.
pub(crate) fn http(method: &str, url: &str, headers: &[String], body: Option<&str>) -> Result<(u16, String), String> {
    use std::io::Write;
    use std::process::Stdio;
    let input = request_config(headers, body)?;
    let mut child = nus_compat::command("curl")
        .args(["-q", "--config", "-", "-sS", "--proto", "=https", "--globoff",
            "-X", method, "-w", "\n%{http_code}", "-A", "nus", "--max-time", "30", "--url", url])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|e| format!("curl: {e}"))?;
    let sent = child.stdin.take().unwrap().write_all(input.as_bytes());
    let out = child.wait_with_output().map_err(|e| format!("curl: {e}"))?;
    if sent.is_err() || !out.status.success() {
        return Err("Could not reach the Git host. Check your connection and try again.".into());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, code) = text.rsplit_once('\n').ok_or("The Git host did not answer")?;
    Ok((code.trim().parse().unwrap_or(0), body.to_string()))
}

pub(crate) fn json(body: &str) -> serde_json::Value {
    serde_json::from_str(body).unwrap_or(serde_json::Value::Null)
}

pub(crate) fn api_headers(kind: Kind, token: &str) -> Vec<String> {
    match kind {
        Kind::GitHub => vec![format!("Authorization: Bearer {token}"), "Accept: application/vnd.github+json".into(), "X-GitHub-Api-Version: 2022-11-28".into()],
        Kind::Forgejo | Kind::Gitea => vec![format!("Authorization: token {token}"), "Accept: application/json".into()],
        Kind::GitLab => vec![format!("PRIVATE-TOKEN: {token}"), "Accept: application/json".into()],
    }
}

fn valid_host(kind: Kind, host: &str) -> bool {
    if kind == Kind::GitHub && host != kind.default_host() { return false; }
    if host.chars().any(|c| c.is_control() || c.is_whitespace()) || host.contains(['\\', '@']) {
        return false;
    }
    url::Url::parse(host).is_ok_and(|u| {
        u.scheme() == "https" && u.host().is_some() && u.username().is_empty()
            && u.password().is_none() && u.query().is_none() && u.fragment().is_none()
    })
}

fn valid_repo(host: &str, user: &str, repo: &str, remote: &str) -> bool {
    !user.is_empty() && !matches!(user, "." | "..")
        && user.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && remote.strip_suffix(".git").unwrap_or(remote) == format!("{host}/{user}/{repo}")
}

fn private_repo(kind: Kind, host: &str, user: &str, body: &str, url_key: &str, selected: Option<&str>) -> Result<String, String> {
    let repo = selected.unwrap_or(REPO);
    let v = json(body);
    let private = match kind {
        Kind::GitLab => v["visibility"].as_str() == Some("private"),
        _ => v["private"].as_bool().unwrap_or(false),
    };
    if !private { return Err(format!("Make {repo} private before connecting it.")); }
    let url = v[url_key].as_str().ok_or("Missing Git clone URL")?;
    if !valid_repo(host, user, repo, url) {
        return Err("The repository does not match the selected Git host and account.".into());
    }
    if !v["permissions"]["push"].as_bool().unwrap_or(selected.is_none()) {
        return Err(format!("Grant write access to the private {repo} repository."));
    }
    Ok(url.to_owned())
}

/// Who the token is: the login.
pub fn whoami(kind: Kind, host: &str, token: &str) -> Result<String, String> {
    if !valid_host(kind, host) { return Err("Choose a valid HTTPS Git host.".into()); }
    let url = match kind {
        Kind::GitHub => "https://api.github.com/user".to_string(),
        Kind::Forgejo | Kind::Gitea => format!("{host}/api/v1/user"),
        Kind::GitLab => format!("{host}/api/v4/user"),
    };
    let (code, body) = http("GET", &url, &api_headers(kind, token), None)?;
    let v = json(&body);
    let login = match kind {
        Kind::GitLab => v["username"].as_str(),
        _ => v["login"].as_str(),
    };
    match (code, login) {
        (200, Some(l)) => Ok(l.to_string()),
        (401 | 403, _) => Err("the token was refused".into()),
        (c, _) => Err(format!("{} said {c}", kind.name())),
    }
}

/// The private repo, found or made: its https clone URL.
fn ensure_repo(kind: Kind, host: &str, token: &str, user: &str, allow_create: bool) -> Result<String, String> {
    let h = api_headers(kind, token);
    check_repository(kind, host, user, allow_create, |method, url, body| http(method, url, &h, body))
}

fn check_repository(
    kind: Kind,
    host: &str,
    user: &str,
    allow_create: bool,
    mut request: impl FnMut(&str, &str, Option<&str>) -> Result<(u16, String), String>,
) -> Result<String, String> {
    let (get_url, post_url, post_body, url_key) = match kind {
        Kind::GitHub => (
            format!("https://api.github.com/repos/{user}/{REPO}"),
            "https://api.github.com/user/repos".to_string(),
            format!(r#"{{"name":"{REPO}","private":true,"description":"nus profile, sealed","auto_init":false}}"#),
            "clone_url",
        ),
        Kind::Forgejo | Kind::Gitea => (
            format!("{host}/api/v1/repos/{user}/{REPO}"),
            format!("{host}/api/v1/user/repos"),
            format!(r#"{{"name":"{REPO}","private":true,"description":"nus profile, sealed","auto_init":false}}"#),
            "clone_url",
        ),
        Kind::GitLab => (
            format!("{host}/api/v4/projects/{user}%2F{REPO}"),
            format!("{host}/api/v4/projects"),
            format!(r#"{{"name":"{REPO}","visibility":"private","description":"nus profile, sealed","initialize_with_readme":false}}"#),
            "http_url_to_repo",
        ),
    };
    let (code, body) = request("GET", &get_url, None)?;
    if code == 200 {
        return private_repo(kind, host, user, &body, url_key, None);
    }
    if code != 404 {
        return Err(format!("{} could not verify {REPO} ({code}). Check access and retry.", kind.name()));
    }
    if !allow_create || REPO != "nus-profile" {
        return Err(format!("{} could not find or access {user}/{REPO}.", kind.name()));
    }
    let (code, body) = request("POST", &post_url, Some(&post_body))?;
    match code {
        200 | 201 => private_repo(kind, host, user, &body, url_key, None),
        401 | 403 => Err(format!("Create a private {REPO} repository and grant write access.")),
        c => Err(format!("{} could not create {REPO} ({c})", kind.name())),
    }
}

// ── GitHub's device flow ────────────────────────────────────────────────

fn public_id(runtime: Option<String>, built: Option<&str>) -> Option<String> {
    runtime.as_deref().into_iter().chain(built).map(str::trim)
        .find(|id| (8..=64).contains(&id.len())
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.'))
        .map(str::to_owned)
}

fn app_id() -> Option<String> {
    public_id(std::env::var("NUS_GITHUB_APP_CLIENT_ID").ok(), option_env!("NUS_GITHUB_APP_CLIENT_ID"))
}

/// Prefer a selected-repository GitHub App. Existing OAuth deployments
/// can still explicitly configure their original client ID.
pub fn client_id() -> Option<String> {
    app_id().or_else(|| public_id(std::env::var("NUS_GITHUB_CLIENT_ID").ok(), option_env!("NUS_GITHUB_CLIENT_ID")))
}

fn install_url(slug: Option<&str>) -> String {
    match slug.map(str::trim).filter(|s| !s.is_empty() && s.len() <= 100 &&
        s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')) {
        Some(slug) => format!("https://github.com/apps/{slug}/installations/new"),
        None => "https://github.com/settings/installations".into(),
    }
}

/// GitHub App installation and repository creation stay on github.com.
/// The subsequent API check still verifies owner, privacy and access.
pub fn github_grant_url(source: Source) -> String {
    match source {
        Source::Token => return "https://github.com/settings/personal-access-tokens".into(),
        Source::OAuth => return "https://github.com/settings/applications".into(),
        Source::App => {}
    }
    let runtime = std::env::var("NUS_GITHUB_APP_SLUG").ok();
    install_url(runtime.as_deref().filter(|s| !s.trim().is_empty()).or(option_env!("NUS_GITHUB_APP_SLUG")))
}

fn new_repo_url(user: &str) -> String {
    let mut url = url::Url::parse("https://github.com/new").unwrap();
    url.query_pairs_mut().append_pair("owner", user).append_pair("name", REPO)
        .append_pair("visibility", "private");
    url.into()
}

fn github_tokens(client: &str, v: &serde_json::Value) -> Option<(String, Option<Renewal>)> {
    let token = v["access_token"].as_str().filter(|s| !s.is_empty())?;
    let renewal = match v["expires_in"].as_u64() {
        Some(seconds) => Some(Renewal {
            client_id: client.to_string(),
            refresh: v["refresh_token"].as_str().filter(|s| !s.is_empty())?.to_string(),
            expires: now().checked_add(seconds)?,
        }),
        None => None,
    };
    Some((token.to_owned(), renewal))
}

pub struct Device {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub interval: u64,
    pub expires_in: u64,
}

fn device_start(client_id: &str, source: Source) -> Result<Device, String> {
    let scope = if source == Source::App { "offline_access" } else { "repo" };
    let (code, body) = http(
        "POST",
        "https://github.com/login/device/code",
        &["Accept: application/json".into()],
        Some(&serde_json::json!({"client_id":client_id,"scope":scope}).to_string()),
    )?;
    let v = json(&body);
    if code != 200 {
        return Err(format!("GitHub could not start device sign-in ({code})."));
    }
    let value = |name: &str| v[name].as_str().filter(|s| !s.is_empty())
        .ok_or("GitHub did not return a valid device code.");
    let uri = value("verification_uri")?;
    if uri.trim_end_matches('/') != "https://github.com/login/device" {
        return Err("GitHub did not return the expected sign-in page.".into());
    }
    Ok(Device {
        device_code: value("device_code")?.into(),
        user_code: value("user_code")?.into(),
        verification_uri: uri.into(),
        interval: v["interval"].as_u64().unwrap_or(5).clamp(5, 900),
        expires_in: v["expires_in"].as_u64().unwrap_or(900).min(3600),
    })
}

enum Poll {
    Pending,
    SlowDown,
    Token(String, Option<Renewal>),
    Denied,
    Expired,
    Failed(String),
}

fn device_poll(client_id: &str, device_code: &str) -> Poll {
    let body = serde_json::json!({"client_id":client_id, "device_code":device_code,
        "grant_type":"urn:ietf:params:oauth:grant-type:device_code"}).to_string();
    match http("POST", "https://github.com/login/oauth/access_token", &["Accept: application/json".into()], Some(&body)) {
        Err(e) => Poll::Failed(e),
        Ok((_, b)) => {
            let v = json(&b);
            if let Some((t, refresh)) = github_tokens(client_id, &v) {
                return Poll::Token(t, refresh);
            }
            match v["error"].as_str() {
                Some("authorization_pending") => Poll::Pending,
                Some("slow_down") => Poll::SlowDown,
                Some("access_denied") => Poll::Denied,
                Some("expired_token") => Poll::Expired,
                Some(e) => Poll::Failed(e.to_string()),
                None => Poll::Failed("no answer".into()),
            }
        }
    }
}

// ── Sign-ins already on this machine ──────────────────────────────────────

/// A sign-in found here: the GitHub CLI's, or one git's credential helper
/// keeps (the macOS keychain, Git Credential Manager, libsecret…).
#[derive(Clone, PartialEq, Eq)]
pub struct Found {
    /// Where it came from, as the card says it: "gh", "git's keychain".
    pub source: &'static str,
    pub user: String,
    pub token: String,
}

/// `https://github.com/` → `github.com`.
pub fn host_name(host: &str) -> String {
    let h = host.trim().trim_end_matches('/');
    let h = h.split_once("://").map(|(_, r)| r).unwrap_or(h);
    h.split('/').next().unwrap_or(h).to_string()
}

/// Run a program with `input` on stdin and nothing that could ask a person
/// anything; its stdout, when it exits 0 within `secs`.
fn quiet(program: &str, args: &[&str], input: &str, secs: u64) -> Option<String> {
    use std::io::Write;
    let mut c = nus_compat::command(program);
    c.args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("GIT_ASKPASS", "true")
        .env("SSH_ASKPASS", "true")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = c.spawn().ok()?;
    if let Some(mut si) = child.stdin.take() {
        let _ = si.write_all(input.as_bytes());
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                let out = child.wait_with_output().ok()?;
                return st.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned());
            }
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(40)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// `gh auth status` names the account: "Logged in to github.com account seb
/// (keyring)", or in older versions "Logged in to github.com as seb".
fn gh_login(status: &str) -> Option<String> {
    for line in status.lines() {
        for key in [" account ", " as "] {
            if let Some((_, rest)) = line.split_once(key) {
                if line.contains("Logged in") {
                    let w: String = rest.trim().chars().take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
                    if !w.is_empty() {
                        return Some(w);
                    }
                }
            }
        }
    }
    None
}

/// What `git credential fill` answered: `username=` and `password=` lines.
fn parse_credential(out: &str) -> Option<(String, String)> {
    let mut user = String::new();
    let mut pass = String::new();
    for line in out.lines() {
        if let Some(v) = line.strip_prefix("username=") {
            user = v.to_string();
        } else if let Some(v) = line.strip_prefix("password=") {
            pass = v.to_string();
        }
    }
    (!pass.is_empty()).then_some((user, pass))
}

fn from_gh(host: &str) -> Option<Found> {
    let token = quiet("gh", &["auth", "token", "--hostname", host], "", 5)?.trim().to_string();
    if token.is_empty() {
        return None;
    }
    // gh prints its status on stderr in some versions; either is fine.
    let status = nus_compat::command("gh")
        .args(["auth", "status", "--hostname", host])
        .env("GH_PROMPT_DISABLED", "1")
        .output()
        .ok()
        .map(|o| format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
        .unwrap_or_default();
    Some(Found { source: "gh", user: gh_login(&status).unwrap_or_default(), token })
}

// The opt-in integration check uses only gh, never other credential
// providers. Match the normal account flow but prohibit repo creation.
#[cfg(test)]
pub(super) fn check_existing_github_account() -> Result<Flow, String> {
    if !REPO.starts_with("nus-sync-check-") || !matches!(
        std::env::var("NUS_PROFILE_ACCOUNT_CHECK").as_deref(), Ok("github-publish" | "github-read")
    ) {
        return Err("Expected the disposable GitHub CLI fixture.".into());
    }
    let found = from_gh("github.com").ok_or("No GitHub CLI sign-in.")?;
    let flow = Flow::new(Phase::Verifying);
    finish(&flow, Kind::GitHub, Kind::GitHub.default_host(), &found.token, None, false);
    Ok(flow)
}

// Exercise the same refresh path as automatic sync without waiting for
// expiry or changing the system clock. Only the test record's due time
// changes. The replacement credentials must come from GitHub itself.
#[cfg(test)]
pub(super) fn check_github_app_refresh(remote: &str) -> Result<(), String> {
    if !REPO.starts_with("nus-sync-check-")
        || std::env::var("NUS_PROFILE_ACCOUNT_CHECK").as_deref() != Ok("github-app")
    {
        return Err("Expected the disposable GitHub App fixture.".into());
    }
    let account = load().filter(|f| f.kind == Kind::GitHub && f.repo == REPO && f.clone_url == remote)
        .ok_or("Expected the confirmed GitHub App account.")?;
    let path = token_path();
    let mut original = Credential::read(&path, &account)?;
    let renewal = original.renewal.as_mut()
        .filter(|r| app_id().as_deref() == Some(r.client_id.as_str()) && r.expires > now())
        .ok_or("GitHub did not issue a usable expiring credential for this App.")?;
    renewal.expires = now();
    original.save(&sync_dir())?;

    let header = sync_auth(remote)?.ok_or("Lost the selected account during refresh.")?;
    let updated = Credential::read(&path, &account)?;
    let before = original.renewal.as_ref().unwrap();
    if updated.access == original.access || header != updated.header()
        || !updated.renewal.as_ref().is_some_and(|r| {
            r.client_id == before.client_id && r.refresh != before.refresh && r.expires > now() + 120
        }) {
        return Err("Could not verify a fresh GitHub token pair in the saved account.".into());
    }
    Ok(())
}

fn from_git(host: &str) -> Option<Found> {
    let input = format!("protocol=https\nhost={host}\n\n");
    let out = quiet("git", &["-c", "credential.interactive=false", "credential", "fill"], &input, 6)?;
    let (user, token) = parse_credential(&out)?;
    // x-access-token, oauth2, PersonalAccessToken: not a login.
    let user = if matches!(user.as_str(), "x-access-token" | "oauth2" | "PersonalAccessToken" | "token") { String::new() } else { user };
    Some(Found { source: "git's keychain", user, token })
}

/// Every sign-in for `host` this machine already has, each token once.
pub fn found_here(kind: Kind, host: &str) -> Vec<Found> {
    if !valid_host(kind, host) { return Vec::new(); }
    let h = host_name(host);
    let mut v = Vec::new();
    if kind == Kind::GitHub {
        v.extend(from_gh(&h));
    }
    if let Some(g) = from_git(&h) {
        if !v.iter().any(|f: &Found| f.token == g.token) {
            v.push(g);
        }
    }
    // Put a name to the nameless: ask the forge who the token is.
    for f in v.iter_mut().filter(|f| f.user.is_empty()) {
        if let Ok(u) = whoami(kind, host, &f.token) {
            f.user = u;
        }
    }
    v.retain(|f| !f.user.is_empty());
    v
}

/// The look, on a worker; None until it's done.
pub struct Probe {
    pub host: String,
    pub found: Arc<Mutex<Option<Vec<Found>>>>,
}

impl Probe {
    pub fn start(kind: Kind, host: &str) -> Probe {
        let found = Arc::new(Mutex::new(None));
        let (f, h) = (found.clone(), host.to_string());
        std::thread::Builder::new()
            .name("forge-look".into())
            .spawn(move || {
                let v = found_here(kind, &h);
                if let Ok(mut g) = f.lock() {
                    *g = Some(v);
                }
            })
            .ok();
        Probe { host: host.to_string(), found }
    }

    pub fn result(&self) -> Option<Vec<Found>> {
        self.found.lock().ok().and_then(|g| g.clone())
    }
}

// ── git's credential helper ─────────────────────────────────────────────

/// What `nus credential get` hands git for `host` (`github.com`): the
/// signed-in forge's user and token, when that's where git is going.
pub fn credential_for(host: &str) -> Option<(String, String)> {
    let f = load()?;
    if !host_name(&f.host).eq_ignore_ascii_case(host.trim()) {
        return None;
    }
    Some((f.kind.git_user(&f.user), token_for(&f)?))
}

/// The helper line git runs: the nus command beside the app, pointed at
/// this instance. None when the command isn't there.
pub fn helper_line() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let nus = exe.parent()?.join(if cfg!(windows) { "nus.exe" } else { "nus" });
    if !nus.is_file() {
        return None;
    }
    let inst = std::env::current_dir().ok()?.join("profile").join("instance");
    let q = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/").replace('\'', "'\\''");
    Some(format!("!NUS_INSTANCE='{}' '{}' credential", q(&inst), q(&nus)))
}

fn helper_key(host: &str) -> String {
    format!("credential.{}.helper", host.trim_end_matches('/'))
}

/// Let git in every shell use this sign-in (on), or stop (off): nus's
/// line added to, or taken out of, the global config for the forge's host.
pub fn set_git_uses(host: &str, on: bool) -> Result<(), String> {
    let key = helper_key(host);
    // Out first, so turning it on twice doesn't add it twice.
    let _ = quiet("git", &["config", "--global", "--unset-all", &key, "nus.*credential"], "", 5);
    if !on {
        return Ok(());
    }
    let line = helper_line().ok_or("the nus command isn't beside the app")?;
    quiet("git", &["config", "--global", "--add", &key, &line], "", 5).map(|_| ()).ok_or_else(|| "git config didn't take it".to_string())
}

// ── The flow, on a worker ─────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Asking GitHub for a code.
    Starting,
    /// Enter this code on that page; nus is waiting.
    Code { user_code: String, uri: String },
    /// The token is in; who is it, is the repo there.
    Verifying,
    Making,
    Done(Forge),
    Failed(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source { App, OAuth, Token }

// Keep a failed destination check separate from a confirmed repository.
// The retry can only re-check this same account and cannot create a repo.
struct Retry {
    user: String,
    token: String,
    renewal: Option<Renewal>,
}

#[derive(Clone)]
pub struct Flow {
    pending: Arc<Mutex<Option<Credential>>>,
    retry: Arc<Mutex<Option<Retry>>>,
    source: Source,
    existing: Option<ExistingGitHub>,
    pub phase: Arc<Mutex<Phase>>,
    pub cancel: Arc<std::sync::atomic::AtomicBool>,
}

impl Flow {
    fn new(phase: Phase) -> Self {
        Self {
            pending: Default::default(), retry: Default::default(), source: Source::Token, existing: None,
            phase: Arc::new(Mutex::new(phase)), cancel: Default::default(),
        }
    }
    pub fn github_access(&self) -> Option<Source> {
        self.retry.lock().ok()?.as_ref().map(|_| self.source)
    }
    /// A second CLI may have started a different sign-in between polls.
    pub fn matches_selection(&self, repo: Option<&str>) -> bool {
        match (&self.existing, repo) {
            (None, None) => true,
            (Some(target), Some(value)) => {
                value.split_once('/') == Some((target.owner.as_str(), target.name.as_str()))
            }
            _ => false,
        }
    }
    pub fn create_link(&self) -> Option<String> {
        self.retry.lock().ok()?.as_ref().map(|retry| new_repo_url(&retry.user))
    }
    pub fn retry_access(&self) {
        let Some(retry) = self.retry.lock().ok().and_then(|mut slot| slot.take()) else { return };
        let worker = self.clone();
        set(&self.phase, Phase::Verifying);
        if std::thread::Builder::new().name("forge-recheck".into()).spawn(move || {
            finish(&worker, Kind::GitHub, Kind::GitHub.default_host(), &retry.token, retry.renewal, false)
        }).is_err() {
            set(&self.phase, Phase::Failed("Could not recheck GitHub access.".into()));
        }
    }
    pub fn pending_auth(&self, remote: &str) -> Result<String, String> {
        let pending = self.pending.lock().map_err(|_| "Git sign-in interrupted")?;
        let record = pending.as_ref().filter(|r| r.forge.clone_url == remote)
            .ok_or("Confirm the selected Git account first")?;
        if self.cancel.load(std::sync::atomic::Ordering::Acquire) { return Err("Sign-in cancelled".into()); }
        Ok(record.header())
    }
    /// Only an explicit confirmation changes the persisted account. Preview
    /// and cancellation can leave the previous checkout and sign-in untouched.
    pub fn commit(&self) -> Result<(), String> {
        self.commit_at(&sync_dir())
    }

    fn commit_at(&self, dir: &std::path::Path) -> Result<(), String> {
        let _guard = SIGN_IN.lock().map_err(|_| "Git sign-in unavailable")?;
        let pending = self.pending.lock().map_err(|_| "Git sign-in interrupted")?;
        let record = pending.as_ref().ok_or("Complete Git sign-in first")?;
        if self.cancel.load(std::sync::atomic::Ordering::Acquire) { return Err("Sign-in cancelled".into()); }
        record.save(dir)
    }

    pub fn phase(&self) -> Phase {
        self.phase.lock().map(|p| p.clone()).unwrap_or(Phase::Failed("lost".into()))
    }
    pub fn cancel(&self) {
        self.cancel.store(true, std::sync::atomic::Ordering::Release);
        if let Ok(mut pending) = self.pending.lock() { *pending = None; }
        if let Ok(mut retry) = self.retry.lock() { *retry = None; }
    }
}

fn set(phase: &Arc<Mutex<Phase>>, p: Phase) {
    if let Ok(mut g) = phase.lock() {
        *g = p;
    }
}

/// From a token to a verified, staged account. Never persist before confirmation.
fn finish(flow: &Flow, kind: Kind, host: &str, token: &str, renewal: Option<Renewal>, create: bool) {
    let phase = &flow.phase;
    let cancelled = || flow.cancel.load(std::sync::atomic::Ordering::Acquire);
    if cancelled() { return; }
    set(phase, Phase::Verifying);
    let user = match whoami(kind, host, token) {
        Ok(u) => u,
        Err(e) => return set(phase, Phase::Failed(e)),
    };
    if cancelled() { return; }
    set(phase, Phase::Making);
    let remote = match &flow.existing {
        Some(target) => target.verify(&user, |url| http("GET", url, &api_headers(kind, token), None)),
        None => ensure_repo(kind, host, token, &user, create),
    };
    match remote {
        Ok(clone_url) => {
            if cancelled() { return; }
            let repo = flow.existing.as_ref().map_or(REPO, |target| target.name.as_str());
            let f = Forge { kind, host: host.to_string(), user, repo: repo.into(), clone_url };
            if let Ok(mut value) = flow.pending.lock() {
                if cancelled() { return; }
                *value = Some(Credential { forge: f.clone(), access: token.to_string(), renewal });
                set(phase, Phase::Done(f));
            } else {
                set(phase, Phase::Failed("Git sign-in interrupted".into()));
            }
        }
        Err(e) => {
            if kind == Kind::GitHub && flow.existing.is_none() {
                if let Ok(mut retry) = flow.retry.lock() {
                    if cancelled() { return; }
                    *retry = Some(Retry { user, token: token.into(), renewal });
                }
            }
            set(phase, Phase::Failed(e));
        }
    }
}

/// The CLI's legacy create-or-connect command.
pub fn start_token(kind: Kind, host: &str, token: &str) -> Flow {
    connect_token(kind, host, token, true)
}

/// UI callers opt into creation only when the user chose Create.
pub fn connect_token(kind: Kind, host: &str, token: &str, create: bool) -> Flow {
    let flow = Flow::new(Phase::Verifying);
    let (worker, host, token) = (flow.clone(), host.trim_end_matches('/').to_string(), token.trim().to_string());
    if std::thread::Builder::new().name("forge".into()).spawn(move || finish(&worker, kind, &host, &token, None, create)).is_err() {
        set(&flow.phase, Phase::Failed("Could not start Git sign-in".into()));
    }
    flow
}

/// The CLI's legacy create-or-connect command.
pub fn start_device(client_id: &str) -> Flow {
    connect_device(client_id, true)
}

/// The GitHub App is always restricted to repositories the owner granted.
pub fn connect_device(client_id: &str, create: bool) -> Flow {
    let source = if app_id().as_deref() == Some(client_id) { Source::App } else { Source::OAuth };
    device_flow(client_id, source, create, None)
}

pub fn connect_existing_github(repo: &str) -> Result<Flow, String> {
    let target = ExistingGitHub::parse(repo)?;
    let id = app_id().ok_or("A GitHub App client ID is required for a selected repository.")?;
    Ok(device_flow(&id, Source::App, false, Some(target)))
}

fn device_flow(client_id: &str, source: Source, create: bool, existing: Option<ExistingGitHub>) -> Flow {
    let mut flow = Flow::new(Phase::Starting);
    flow.source = source;
    flow.existing = existing;
    let allow_create = create && flow.source == Source::OAuth;
    let worker = flow.clone();
    let (p, c, id) = (flow.phase.clone(), flow.cancel.clone(), client_id.to_string());
    if std::thread::Builder::new()
        .name("forge".into())
        .spawn(move || {
            let d = match device_start(&id, source) {
                Ok(d) => d,
                Err(e) => return set(&p, Phase::Failed(e)),
            };
            if c.load(std::sync::atomic::Ordering::Acquire) { return; }
            set(&p, Phase::Code { user_code: d.user_code.clone(), uri: d.verification_uri.clone() });
            let mut wait = d.interval.max(5);
            let deadline = std::time::Instant::now() + Duration::from_secs(d.expires_in);
            loop {
                if c.load(std::sync::atomic::Ordering::Relaxed) {
                    return set(&p, Phase::Failed("cancelled".into()));
                }
                if std::time::Instant::now() > deadline {
                    return set(&p, Phase::Failed("the code expired · try again".into()));
                }
                std::thread::sleep(Duration::from_secs(wait));
                if c.load(std::sync::atomic::Ordering::Acquire) { return; }
                if std::time::Instant::now() >= deadline {
                    return set(&p, Phase::Failed("the code expired · try again".into()));
                }
                match device_poll(&id, &d.device_code) {
                    Poll::Pending => {}
                    Poll::SlowDown => wait += 5,
                    Poll::Token(t, renewal) => return finish(&worker, Kind::GitHub, Kind::GitHub.default_host(), &t, renewal, allow_create),
                    Poll::Denied => return set(&p, Phase::Failed("you said no on github".into())),
                    Poll::Expired => return set(&p, Phase::Failed("the code expired · try again".into())),
                    Poll::Failed(e) => return set(&p, Phase::Failed(e)),
                }
            }
        }).is_err() {
        set(&flow.phase, Phase::Failed("Could not start Git sign-in".into()));
    }
    flow
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_github_repository_never_falls_back_or_contacts_another_owner() {
        for invalid in ["", "one", "one/", "/repo", "-one/repo", "one--two/repo", "one/..",
            "one/../two", "one/repo.git", "one/repo.GIT", "one/repo%2Ftwo", "one/repo?query",
            "one/repo#frag", "one/repo ", "one/nus-profile", "one/NUS-Profile", "one/nus-profile."] {
            assert!(ExistingGitHub::parse(invalid).is_err(), "{invalid}");
        }
        let target = ExistingGitHub::parse("one/desk-1.0_private").unwrap();
        let mut flow = Flow::new(Phase::Starting);
        assert!(flow.matches_selection(None));
        assert!(!flow.matches_selection(Some("one/desk-1.0_private")));
        flow.existing = Some(target.clone());
        assert!(!flow.matches_selection(None));
        assert!(!flow.matches_selection(Some("one/other")));
        assert!(flow.matches_selection(Some("one/desk-1.0_private")));
        assert!(target.verify("two", |_| panic!("wrong owner contacted")).is_err());
        for status in [301, 403, 404] {
            assert!(target.verify("one", |url| {
                assert_eq!(url, "https://api.github.com/repos/one/desk-1.0_private");
                Ok((status, String::new()))
            }).is_err());
        }
    }

    #[test]
    fn selected_github_repository_must_be_private_writable_and_exact() {
        let target = ExistingGitHub::parse("one/desk").unwrap();
        let remote = "https://github.com/one/desk.git";
        let verify = |clone_url: &str, private: bool, push: Option<bool>| {
            let body = serde_json::json!({"private":private,"clone_url":clone_url,"permissions":{"push":push}});
            target.verify("one", |_| Ok((200, body.to_string())))
        };
        assert_eq!(verify(remote, true, Some(true)).unwrap(), remote);
        assert!(verify(remote, false, Some(true)).is_err());
        assert!(verify(remote, true, Some(false)).is_err());
        assert!(verify(remote, true, None).is_err());
        for url in ["https://github.com/two/desk.git", "https://github.com/one/nus-profile.git",
            "https://host.example/one/desk.git", "https://github.com/one/desk.git.git"] {
            assert!(verify(url, true, Some(true)).is_err());
        }
    }

    #[test]
    fn selected_github_sign_in_reopens_only_for_the_bound_repository() {
        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path().join("profile");
        nus_vault::install_test_key(&profile).unwrap();
        let dir = profile.join("sync");
        let path = dir.join("forge.token");
        let mut record = fixture("one", "test-credential");
        let default = record.forge.clone();
        record.forge.repo = "desk".into();
        record.forge.clone_url = "https://github.com/one/desk.git".into();
        record.save(&dir).unwrap();
        let meta = serde_json::from_slice(&std::fs::read(dir.join("forge.json")).unwrap()).unwrap();
        assert!(Credential::read(&path, &meta).unwrap() == record);
        assert!(Credential::read(&path, &default).is_err());
        record.forge.clone_url = default.clone_url;
        assert!(record.save(&dir).is_err());
        assert!(Credential::read(&path, &meta).is_ok());
        crate::protected_state::write(&path, b"legacy-test-token").unwrap();
        assert!(Credential::read(&path, &meta).is_err());
    }

    #[test]
    fn joins_and_access_retries_never_create_a_repository() {
        for kind in Kind::ALL {
            let mut gets = 0;
            let result = check_repository(kind, kind.default_host(), "one", false, |method, _, body| {
                assert_eq!(method, "GET");
                assert!(body.is_none());
                gets += 1;
                Ok((404, String::new()))
            });
            assert_eq!(gets, 1);
            assert!(result.unwrap_err().contains(REPO));
        }
    }

    #[test]
    fn explicit_creation_only_requests_a_private_repository() {
        let host = Kind::GitHub.default_host();
        let mut created = false;
        let result = check_repository(Kind::GitHub, host, "one", true, |method, url, body| {
            if method == "GET" { return Ok((404, String::new())); }
            assert_eq!(method, "POST");
            assert_eq!(url, "https://api.github.com/user/repos");
            let payload = json(body.unwrap());
            assert_eq!(payload["private"], true);
            assert_eq!(payload["name"], REPO);
            created = true;
            Ok((201, serde_json::json!({"private":true, "clone_url":format!("{host}/one/{REPO}.git")}).to_string()))
        });
        assert_eq!(created, REPO == "nus-profile");
        assert_eq!(result.is_ok(), created);
    }

    #[test]
    fn invalid_client_configuration_and_test_repository_names() {
        let built = Some("Iv1.abcdefghij");
        assert_eq!(public_id(None, built).as_deref(), built);
        assert_eq!(public_id(Some(" ".into()), built).as_deref(), built);
        assert_eq!(public_id(Some(" public-id ".into()), None), None);
        assert_eq!(public_id(Some(" Iv1.runtime1 ".into()), built).as_deref(), Some("Iv1.runtime1"));
        assert!(fixture_name("nus-sync-check-a061224dbef87100"));
        for invalid in ["nus-profile", "nus-sync-check-", "nus-sync-check-a061224dbef8710X",
            "nus-sync-check-a061224dbef87100/other", "nus-sync-check-a061224dbef8710"] {
            assert!(!fixture_name(invalid));
        }
    }

    #[test]
    fn grant_links_and_cancelled_retry_are_scoped_to_the_account() {
        assert_eq!(install_url(Some("example-app")), "https://github.com/apps/example-app/installations/new");
        assert_eq!(install_url(Some("../new")), "https://github.com/settings/installations");
        let flow = Flow::new(Phase::Failed("Missing repository".into()));
        *flow.retry.lock().unwrap() = Some(Retry { user: "one".into(), token: "test".into(), renewal: None });
        assert_eq!(flow.github_access(), Some(Source::Token));
        let expected = format!("https://github.com/new?owner=one&name={REPO}&visibility=private");
        assert_eq!(flow.create_link().as_deref(), Some(expected.as_str()));
        assert!(flow.pending_auth(&format!("https://github.com/one/{REPO}.git")).is_err());
        flow.cancel();
        assert!(flow.github_access().is_none() && flow.create_link().is_none());
    }

    #[test]
    fn base64_is_the_usual() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"x-access-token:ghp_abc"), "eC1hY2Nlc3MtdG9rZW46Z2hwX2FiYw==");
    }

    #[test]
    fn found_signins_parse() {
        assert_eq!(host_name("https://github.com/"), "github.com");
        assert_eq!(host_name("code.example.dev/x"), "code.example.dev");
        assert_eq!(gh_login("github.com\n  ✓ Logged in to github.com account seb (keyring)\n").as_deref(), Some("seb"));
        assert_eq!(gh_login("✓ Logged in to github.com as ana-b (oauth_token)").as_deref(), Some("ana-b"));
        assert_eq!(gh_login("You are not logged into any GitHub hosts."), None);
        assert_eq!(parse_credential("protocol=https\nhost=github.com\nusername=seb\npassword=gho_x\n"), Some(("seb".into(), "gho_x".into())));
        assert_eq!(parse_credential("protocol=https\nhost=github.com\n"), None);
    }

    fn fixture(user: &str, access: &str) -> Credential {
        let forge = Forge {
            kind: Kind::GitHub,
            host: "https://github.com".into(),
            user: user.into(),
            repo: REPO.into(),
            clone_url: format!("https://github.com/{user}/{REPO}.git"),
        };
        Credential { forge, access: access.into(), renewal: None }
    }

    #[test]
    fn confirmation_is_scoped_to_the_previewed_repository_and_can_be_cancelled() {
        let original = fixture("one", "first-test-credential");
        let next = fixture("two", "second-test-credential");
        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path().join("profile");
        nus_vault::install_test_key(&profile).unwrap();
        let dir = profile.join("sync");
        original.save(&dir).unwrap();
        let saved = dir.join("forge.token");
        let meta = dir.join("forge.json");
        let initial = std::fs::read(&saved).unwrap();
        let flow = Flow::new(Phase::Done(next.forge.clone()));
        *flow.pending.lock().unwrap() = Some(next.clone());
        assert!(flow.pending_auth(&original.forge.clone_url).is_err());
        assert!(flow.pending_auth(&next.forge.clone_url).unwrap() == next.header());
        flow.cancel();
        assert!(flow.pending_auth(&next.forge.clone_url).is_err());
        assert!(flow.commit_at(&dir).is_err());
        assert!(initial == std::fs::read(&saved).unwrap());
        assert!(Credential::read(&saved, &original.forge).unwrap() == original);

        let flow = Flow::new(Phase::Done(next.forge.clone()));
        *flow.pending.lock().unwrap() = Some(next.clone());
        flow.commit_at(&dir).unwrap();
        assert!(Credential::read(&saved, &original.forge).is_err());
        assert!(Credential::read(&saved, &next.forge).unwrap() == next);
        for path in [&saved, &meta] {
            let bytes = std::fs::read(path).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains("test-credential"));
        }
        // Failure to replace the label must preserve the existing credential.
        std::fs::remove_file(&meta).unwrap();
        std::fs::create_dir(&meta).unwrap();
        assert!(original.save(&dir).is_err());
        assert!(Credential::read(&saved, &next.forge).unwrap() == next);
    }

    #[test]
    fn private_repository_identity_and_permissions_are_verified() {
        let host = "https://github.com";
        let check = |url: &str, private: bool, push: bool| {
            let response = serde_json::json!({"clone_url": url, "private":private,
                "permissions":{"push":push}});
            private_repo(Kind::GitHub, host, "one", &response.to_string(), "clone_url", None)
        };
        let remote = &format!("https://github.com/one/{REPO}.git");
        assert_eq!(&check(remote, true, true).unwrap(), remote);
        assert!(check(remote, false, true).is_err());
        assert!(check(remote, true, false).is_err());
        assert!(check("https://github.com/two/nus-profile.git", true, true).is_err());
        assert!(check("https://example.invalid/one/nus-profile.git", true, true).is_err());
        assert!(check("https://github.com/one/nus-profile.git.git", true, true).is_err());
        assert!(!valid_host(Kind::GitHub, "https://other.example"));
        assert!(!valid_host(Kind::Gitea, "http://example.test"));
        assert!(!valid_host(Kind::Gitea, "https://a@example.test"));
        assert!(valid_host(Kind::GitLab, "https://example.test:8443"));
        let gitlab = format!("https://gitlab.com/one/{REPO}.git");
        assert_eq!(private_repo(Kind::GitLab, "https://gitlab.com", "one",
            &serde_json::json!({"visibility":"private","http_url_to_repo":gitlab}).to_string(),
            "http_url_to_repo", None).unwrap(), gitlab);
    }

    #[test]
    fn expiring_git_signins_require_a_refresh_record() {
        let token = |json| github_tokens("client", &json);
        assert!(token(serde_json::json!({"access_token":"fixture","expires_in":3600})).is_none());
        assert!(token(serde_json::json!({"access_token":"","expires_in":3600})).is_none());
        assert!(token(serde_json::json!({"access_token":"fixture"})).unwrap().1.is_none());
        let before = now();
        let (_, renewal) = token(serde_json::json!({
            "access_token":"fixture","expires_in":3600,"refresh_token":"renewal"
        })).unwrap();
        let renewal = renewal.unwrap();
        assert_eq!(renewal.client_id, "client");
        assert!(renewal.expires >= before + 3600);
    }

    #[test]
    fn hosts_and_words() {
        assert_eq!(Kind::Forgejo.default_host(), "https://codeberg.org");
        let f = Forge { kind: Kind::GitHub, host: "https://github.com".into(), user: "seb".into(), repo: REPO.into(), clone_url: format!("https://github.com/seb/{REPO}.git") };
        assert_eq!(f.word(), format!("github · seb/{REPO}"));
        assert_eq!(Kind::GitLab.git_user("seb"), "oauth2");
        assert_eq!(Kind::Gitea.git_user("seb"), "seb");
    }
}
