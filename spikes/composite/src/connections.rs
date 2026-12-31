//! Named, machine-local connections. Import legacy Ask declarations read-only.
//! New entries cannot become an automatic destination on their own.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};
use url::{Host, Url};

const DIRECTORY: &str = "profile/assistant-connections.json";
const LEGACY: &str = "profile/assistants.json";

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Command,
    Endpoint,
    Work,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Connection {
    pub kind: Kind,
    pub name: String,
    pub command: String,
    pub url: String,
    pub model: String,
    pub key_env: String,
    pub acp: bool,
    pub check: String,
    #[serde(skip)]
    pub legacy: bool,
}

impl Connection {
    pub fn id(&self) -> String {
        let namespace = match self.kind {
            Kind::Command => "declared",
            Kind::Endpoint => "endpoint",
            Kind::Work => "work",
        };
        format!("{namespace}:{}", self.name)
    }

    pub fn label(&self) -> &'static str {
        match self.kind {
            Kind::Command if self.legacy => "Ask · assistants.json",
            Kind::Command => "Ask · command",
            Kind::Endpoint if self.local() => "Ask · loopback endpoint",
            Kind::Endpoint => "Ask · remote endpoint",
            Kind::Work if self.acp => "Work · ACP",
            Kind::Work => "Work · command",
        }
    }

    pub fn local(&self) -> bool {
        self.kind == Kind::Endpoint && Url::parse(&self.url).is_ok_and(|u| loopback(&u))
    }

    // The rendered row refers to an exact configuration, never a changing list index.
    pub fn token(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }

    fn validate(&self) -> Result<(), String> {
        if self.name.is_empty() || self.name.trim() != self.name || self.name.chars().count() > 64 {
            return Err("Enter a connection name of up to 64 characters.".into());
        }
        for item in [
            &self.name,
            &self.command,
            &self.url,
            &self.model,
            &self.check,
            &self.key_env,
        ] {
            if item.chars().any(char::is_control) || item.chars().count() > 2000 {
                return Err("Each field must be a single line of up to 2,000 characters.".into());
            }
            if crate::secrets::scrub(item).findings > 0 {
                return Err("Remove credentials from this field. Use a wrapper or an environment variable name.".into());
            }
        }
        match self.kind {
            Kind::Endpoint => {
                self.base_url()?;
                if self.model.trim().is_empty() {
                    return Err("Enter the model ID the server expects.".into());
                }
                if !self.key_env.is_empty() && !valid_env(&self.key_env) {
                    return Err("Enter the name of an environment variable ending in _KEY or _TOKEN, never its value.".into());
                }
            }
            _ if self.command.trim().is_empty() => {
                return Err("Provide a trusted command to run.".into())
            }
            Kind::Work if self.check.trim().is_empty() => {
                return Err("Add the project check that must pass before applying changes.".into())
            }
            _ => {}
        }
        Ok(())
    }

    fn base_url(&self) -> Result<Url, String> {
        let mut u =
            Url::parse(&self.url).map_err(|_| "Enter the server base URL, including /v1.")?;
        if !u.has_host()
            || !u.username().is_empty()
            || u.password().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
            || (u.scheme() != "https" && !(u.scheme() == "http" && loopback(&u)))
        {
            return Err("Use HTTPS or local HTTP. Remove credentials, query strings and fragments from the URL.".into());
        }
        let path = u.path().trim_end_matches('/');
        let base = path.strip_suffix("/chat/completions").unwrap_or(path);
        let base = if base.is_empty() {
            "/v1".to_owned()
        } else {
            base.to_owned()
        };
        u.set_path(&format!("{base}/"));
        Ok(u)
    }
}

fn loopback(u: &Url) -> bool {
    match u.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain("localhost")) => true,
        _ => false,
    }
}

fn valid_env(name: &str) -> bool {
    name.len() <= 120
        && name.starts_with(|c: char| c.is_ascii_uppercase())
        && name
            .bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
        && (name.ends_with("_KEY") || name.ends_with("_TOKEN"))
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Directory {
    pub items: Vec<Connection>,
    pub work: String,
}

impl Directory {
    pub fn read() -> Result<Self, String> {
        let mut dir: Self = match std::fs::read(DIRECTORY) {
            Ok(data) => serde_json::from_slice(&data).map_err(|_| {
                "Check profile/assistant-connections.json. Could not read the connection list."
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(_) => return Err("Could not open the connection list.".into()),
        };
        let mut entries = legacy();
        entries.append(&mut dir.items);
        dir.items = entries;
        Ok(dir)
    }

    fn save(&self) -> Result<(), String> {
        if crate::private::enabled() {
            return Err("Edit connections in a regular window.".into());
        }
        let items: Vec<_> = self.items.iter().filter(|c| !c.legacy).collect();
        crate::store::write_json(
            Path::new(DIRECTORY),
            &json!({"items":items, "work":self.work}),
        )
        .map_err(|_| {
            "Could not save the connection list. Your previous settings are preserved.".into()
        })
    }

    pub fn find(&self, token: u64) -> Result<&Connection, String> {
        self.items
            .iter()
            .find(|c| c.token() == token)
            .ok_or_else(|| "This connection changed. Reopen it to continue.".into())
    }

    pub fn select_work(&mut self, token: u64) -> Result<(), String> {
        let c = self.find(token)?;
        if c.kind != Kind::Work {
            return Err("Choose a Work connection.".into());
        }
        c.validate()?;
        self.work = c.name.clone();
        self.save()
    }

    pub fn update(&mut self, draft: &Editor, remove: bool) -> Result<(), String> {
        let edited = &draft.entry;
        let original = draft.original.as_ref();
        if let Some(old) = original {
            if old.legacy || !self.items.contains(old) {
                return Err("This connection changed. Reopen it to continue.".into());
            }
        }
        if !remove {
            edited.validate()?;
            if self
                .items
                .iter()
                .any(|c| Some(c) != original && c.name.eq_ignore_ascii_case(&edited.name))
            {
                return Err("Choose a unique connection name.".into());
            }
        }
        if let Some(old) = original {
            if old.kind == Kind::Work && self.work == old.name {
                self.work = if remove {
                    String::new()
                } else {
                    edited.name.clone()
                };
            }
            self.items.retain(|c| c != old);
        }
        if !remove {
            self.items.push(edited.clone());
        }
        self.save()
    }
}

fn legacy() -> Vec<Connection> {
    let Ok(data) = std::fs::read(LEGACY) else {
        return Vec::new();
    };
    let Ok(Value::Array(items)) = serde_json::from_slice(&data) else {
        return Vec::new();
    };
    items
        .into_iter()
        .filter_map(|c| {
            let name = c.get("name")?.as_str()?.trim();
            let command = c.get("command")?.as_str()?.trim();
            (!name.is_empty() && !command.is_empty()).then(|| Connection {
                name: name.into(),
                command: command.into(),
                legacy: true,
                ..Connection::default()
            })
        })
        .collect()
}

pub fn asks() -> Vec<Connection> {
    Directory::read()
        .map(|d| d.items)
        .unwrap_or_else(|_| legacy())
        .into_iter()
        .filter(|c| c.kind != Kind::Work && !c.name.is_empty())
        .collect()
}

pub fn work() -> Option<Connection> {
    let dir = Directory::read().ok()?;
    if dir.work.is_empty() {
        return None;
    }
    dir.items
        .into_iter()
        .find(|c| c.kind == Kind::Work && c.name == dir.work && !c.command.trim().is_empty())
}

// Use the same system transport as built-in direct API requests. Never put
// credential values or prompt bytes on argv and never follow redirects.
fn request(c: &Connection, question: Option<&str>, stop: &AtomicBool) -> Result<Value, String> {
    let base = c.base_url()?;
    let url = base
        .join(if question.is_some() {
            "chat/completions"
        } else {
            "models"
        })
        .map_err(|_| "Check the endpoint URL.")?;
    let quote = |s: &str| serde_json::to_string(s).expect("string serialization");
    let mut config = format!(
        "url = {}\nheader = \"content-type: application/json\"\n",
        quote(url.as_str())
    );
    if !c.key_env.is_empty() {
        if !valid_env(&c.key_env) {
            return Err("Check the API key environment variable name.".into());
        }
        let key = std::env::var(&c.key_env)
            .ok()
            .filter(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_graphic()))
            .ok_or_else(|| format!("Set {} in the environment that launches nus.", c.key_env))?;
        config.push_str(&format!(
            "header = {}\n",
            quote(&format!("Authorization: Bearer {key}"))
        ));
    }
    if let Some(q) = question {
        let payload =
            json!({"model":c.model,"messages":[{"role":"user","content":q}],"stream":false});
        config.push_str(&format!("data-binary = {}\n", quote(&payload.to_string())));
    }
    let path = crate::assistants::resolve("curl", "")
        .ok_or("Install curl to connect to a model server.")?;
    let mut cmd = nus_compat::command(path);
    cmd.args([
        "--disable",
        "--silent",
        "--globoff",
        "--connect-timeout",
        "8",
        "--max-time",
        if question.is_some() { "110" } else { "20" },
        "--max-filesize",
        "4194304",
        "--proto",
        if c.local() { "=http,https" } else { "=https" },
        "--config",
        "-",
        "--write-out",
        "\n%{http_code}",
    ]);
    if c.local() {
        cmd.args(["--noproxy", "*"]);
    }
    if !c.key_env.is_empty() {
        cmd.env_remove(&c.key_env);
    }
    let text = crate::ask::exchange(&mut cmd, &config, None, stop, true)?;
    let (body, status) = text.rsplit_once('\n').ok_or("Missing endpoint status.")?;
    match status.parse::<u16>() {
        Ok(200..=299) => serde_json::from_str(body)
            .map_err(|_| "Expected a JSON response. Check the API base URL.".into()),
        Ok(401 | 403) => Err("Access denied. Check the API key variable and model access.".into()),
        Ok(404) => Err("Endpoint or model unavailable. Check the base URL and model ID.".into()),
        Ok(code) => Err(format!("Endpoint returned HTTP {code}.")),
        _ => Err("Could not read endpoint status.".into()),
    }
}

pub fn complete(c: &Connection, prompt: &str, stop: &AtomicBool) -> Result<String, String> {
    if c.kind != Kind::Endpoint {
        return Err("Choose a model endpoint.".into());
    }
    c.validate()?;
    let response = request(c, Some(prompt), stop)?;
    response
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "No text answer. Check that the server supports chat completions.".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Name,
    Command,
    Base,
    Model,
    Variable,
    Check,
}
impl Part {
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Connection name",
            Self::Command => "Trusted command",
            Self::Base => "API base URL",
            Self::Model => "Model ID",
            Self::Variable => "API key variable",
            Self::Check => "Check command",
        }
    }
    pub fn get(self, c: &mut Connection) -> &mut String {
        match self {
            Self::Name => &mut c.name,
            Self::Command => &mut c.command,
            Self::Base => &mut c.url,
            Self::Model => &mut c.model,
            Self::Variable => &mut c.key_env,
            Self::Check => &mut c.check,
        }
    }
}

#[derive(Default)]
pub struct Editor {
    pub original: Option<Connection>,
    pub entry: Connection,
    pub deleting: bool,
    pub models: Vec<String>,
    pub status: String,
    pub pending: Option<Receiver<Result<Vec<String>, String>>>,
}
impl Editor {
    pub fn edit(&mut self, part: Part, value: &str) {
        if part == Part::Base || part == Part::Variable {
            self.models.clear();
        }
        self.status.clear();
        self.pending = None;
        *part.get(&mut self.entry) = value.to_owned();
    }

    pub fn probe(&mut self, answer: bool) {
        if self.pending.is_some() || self.entry.kind != Kind::Endpoint {
            return;
        }
        let c = self.entry.clone();
        self.status = if answer {
            "Testing the selected model…"
        } else {
            "Listing models…"
        }
        .into();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let result = if answer {
                complete(&c, "Reply only with OK.", &AtomicBool::new(false)).map(|_| Vec::new())
            } else {
                request(&c, None, &AtomicBool::new(false)).and_then(|v| {
                    let mut items: Vec<String> = v
                        .get("data")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|m| m.get("id")?.as_str())
                        .filter(|id| {
                            !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
                        })
                        .take(512)
                        .map(str::to_owned)
                        .collect();
                    items.sort();
                    items.dedup();
                    if items.is_empty() {
                        Err("No model list available. Enter the model ID manually.".into())
                    } else {
                        Ok(items)
                    }
                })
            };
            let _ = tx.send(result);
        });
    }
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        self.status = match rx.try_recv() {
            Ok(Ok(v)) if v.is_empty() => "Test answer received.".into(),
            Ok(Ok(v)) => {
                self.models = v;
                format!(
                    "{} models listed. Choose one under Model ID.",
                    self.models.len()
                )
            }
            Ok(Err(e)) => e,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                "Could not finish the connection check.".into()
            }
        };
        self.pending = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(url: &str) -> Connection {
        Connection {
            name: "Studio".into(),
            kind: Kind::Endpoint,
            model: "my/model:latest".into(),
            url: url.into(),
            ..Default::default()
        }
    }

    #[test]
    fn model_endpoints_normalize_base_and_complete_urls() {
        for (base, expected) in [
            ("http://127.0.0.1:1234", "http://127.0.0.1:1234/v1/"),
            ("http://[::1]:1234/v1", "http://[::1]:1234/v1/"),
            (
                "https://gateway.example/custom/v1/chat/completions",
                "https://gateway.example/custom/v1/",
            ),
        ] {
            assert_eq!(endpoint(base).base_url().unwrap().as_str(), expected);
        }
        assert!(!endpoint("https://localhost.example").local());
        assert!(endpoint("http://localhost:8080/v1").local());
        for bad in [
            "http://remote.example/v1",
            "http://localhost.example/v1",
            "https://name:password@host/v1",
            "https://host/v1?key=value",
            "file:///tmp",
        ] {
            assert!(endpoint(bad).base_url().is_err());
        }
    }

    #[test]
    fn directory_uses_explicit_route_and_key_name() {
        let mut e = endpoint("http://localhost:4000/v1");
        assert_eq!(e.id(), "endpoint:Studio");
        assert!(valid_env("LOCAL_API_KEY"));
        assert!(!valid_env("token"));
        assert!(!valid_env("MY_TOKEN=example"));
        assert!(!valid_env("123_KEY"));
        let original = e.token();
        e.model = "another".to_string();
        assert_ne!(e.token(), original);
        let work:Directory=serde_json::from_str(r#"{"items":[{"name":"Studio","kind":"work","acp":true,"command":"agent --acp","check":"check"}]}"#).unwrap();
        assert!(work.items[0].acp);
        assert!(work.work.is_empty());
        assert!(serde_json::from_str::<Directory>(r#"{"items":[{"kind":"unknown"}]}"#).is_err());
    }

    #[test]
    fn changing_server_forgets_discovery_and_test_results() {
        let mut editor = Editor {
            entry: endpoint("http://localhost:8080/v1"),
            status: "checked".into(),
            models: vec!["old".into()],
            ..Default::default()
        };
        editor.edit(Part::Base, "https://example.org/v1");
        assert!(editor.status.is_empty());
        assert!(editor.models.is_empty());
        assert_eq!(editor.entry.model, "my/model:latest");
    }
}
