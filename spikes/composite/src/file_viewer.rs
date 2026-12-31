//! Local document rendering. The browser serves this HTML at the ORIGINAL file
//! URL, so relative links and images resolve without copying a document tree.
use serde::{Deserialize, Serialize};
use std::{
    fmt::Write,
    io::Read,
    path::Path,
    sync::{Arc, RwLock},
};
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Markdown,
    Json,
    Csv,
    Text,
}
impl Kind {
    pub const ALL: [Self; 4] = [Self::Markdown, Self::Json, Self::Csv, Self::Text];
    pub fn label(self) -> &'static str {
        match self {
            Self::Markdown => "Markdown",
            Self::Json => "JSON",
            Self::Csv => "CSV",
            Self::Text => "Plain text",
        }
    }
    pub fn of(path: &Path) -> Option<Self> {
        Some(
            match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
                "md" | "markdown" | "mdown" => Self::Markdown,
                "json" => Self::Json,
                "csv" | "tsv" => Self::Csv,
                "txt" | "log" => Self::Text,
                _ => return None,
            },
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    Follow,
    Paper,
    Ink,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Font {
    Serif,
    Sans,
    Mono,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub enabled: bool,
    pub markdown: bool,
    pub json: bool,
    pub csv: bool,
    pub text: bool,
    pub theme: Theme,
    pub font: Font,
    pub text_size: u8,
    pub width: u16,
    pub line_height: u16,
    pub wrap: bool,
    pub local_images: bool,
    pub remote_images: bool,
    pub csv_header: bool,
    pub contents: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            enabled: true,
            markdown: true,
            json: true,
            csv: true,
            text: true,
            theme: Theme::Follow,
            font: Font::Serif,
            text_size: 18,
            width: 860,
            line_height: 170,
            wrap: true,
            local_images: true,
            remote_images: false,
            csv_header: true,
            contents: true,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Enabled(bool),
    Format(Kind, bool),
    Theme(Theme),
    Font(Font),
    Size(u8),
    Width(u16),
    LineHeight(u16),
    Wrap(bool),
    LocalImages(bool),
    RemoteImages(bool),
    CsvHeader(bool),
    Contents(bool),
}
impl Setting {
    pub fn label(self) -> String {
        match self {
            Self::Enabled(v) => if v {
                "Open supported files as formatted documents."
            } else {
                "Open files without nus document formatting."
            }
            .into(),
            Self::Format(k, v) => format!(
                "{} {} files.",
                if v {
                    "Show a formatted view of"
                } else {
                    "Use the source for"
                },
                k.label()
            ),
            Self::Theme(Theme::Follow) => "Follow the app’s current colors.".into(),
            Self::Theme(Theme::Paper) => "Always use a light page.".into(),
            Self::Theme(Theme::Ink) => "Always use a dark page.".into(),
            Self::Font(Font::Serif) => "Use serif type for document text.".into(),
            Self::Font(Font::Sans) => "Use sans serif type for document text.".into(),
            Self::Font(Font::Mono) => "Use monospace type for document text.".into(),
            Self::Size(v) => format!("Set document text to {v} pixels."),
            Self::Width(v) => format!("Limit the page to {v} pixels wide."),
            Self::LineHeight(v) => format!("Set line spacing to {v}%."),
            Self::Wrap(v) => if v {
                "Wrap long text and code lines."
            } else {
                "Scroll long text and code horizontally."
            }
            .into(),
            Self::LocalImages(v) => if v {
                "Show images linked from local files."
            } else {
                "Hide local images."
            }
            .into(),
            Self::RemoteImages(v) => if v {
                "Load images from linked web servers."
            } else {
                "Do not request remote images."
            }
            .into(),
            Self::CsvHeader(v) => if v {
                "Treat the first row as column headings."
            } else {
                "Treat every row as data."
            }
            .into(),
            Self::Contents(v) => if v {
                "Show a collapsible table of contents."
            } else {
                "Hide the table of contents."
            }
            .into(),
        }
    }
}
impl Preferences {
    pub fn allows(&self, kind: Kind) -> bool {
        self.enabled
            && match kind {
                Kind::Markdown => self.markdown,
                Kind::Json => self.json,
                Kind::Csv => self.csv,
                Kind::Text => self.text,
            }
    }
    pub fn set(&mut self, s: Setting) {
        match s {
            Setting::Enabled(v) => self.enabled = v,
            Setting::Format(k, v) => {
                *match k {
                    Kind::Markdown => &mut self.markdown,
                    Kind::Json => &mut self.json,
                    Kind::Csv => &mut self.csv,
                    Kind::Text => &mut self.text,
                } = v
            }
            Setting::Theme(v) => self.theme = v,
            Setting::Font(v) => self.font = v,
            Setting::Size(v) => self.text_size = v.clamp(12, 28),
            Setting::Width(v) => self.width = v.clamp(520, 1600),
            Setting::LineHeight(v) => self.line_height = v.clamp(120, 220),
            Setting::Wrap(v) => self.wrap = v,
            Setting::LocalImages(v) => self.local_images = v,
            Setting::RemoteImages(v) => self.remote_images = v,
            Setting::CsvHeader(v) => self.csv_header = v,
            Setting::Contents(v) => self.contents = v,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub prefs: Preferences,
    pub paper: [f32; 4],
    pub ink: [f32; 4],
    pub accent: [f32; 4],
}
impl Default for Config {
    fn default() -> Self {
        Self {
            prefs: Preferences::default(),
            paper: [0.98, 0.97, 0.94, 1.0],
            ink: [0.12, 0.13, 0.14, 1.0],
            accent: [0.1, 0.4, 0.5, 1.0],
        }
    }
}
pub type Shared = Arc<RwLock<Config>>;
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    push_escaped(&mut out, s);
    out
}
fn push_escaped(out: &mut String, s: &str) {
    let mut start = 0;
    for (i, byte) in s.bytes().enumerate() {
        let entity = match byte {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            b'\'' => "&#39;",
            _ => continue,
        };
        out.push_str(&s[start..i]);
        out.push_str(entity);
        start = i + 1;
    }
    out.push_str(&s[start..]);
}
fn safe_url(s: &str, image: bool, p: &Preferences) -> bool {
    let base = url::Url::parse("file:///document/root.md").unwrap();
    let Ok(u) = base.join(s) else {
        return false;
    };
    if !u.username().is_empty() || u.password().is_some() {
        return false;
    }
    match u.scheme() {
        "file" => u.host_str().is_none_or(|h| h == "localhost") && (!image || p.local_images),
        "http" | "https" => !image || p.remote_images,
        "mailto" => !image,
        _ => false,
    }
}
fn markdown(source: &str, p: &Preferences) -> String {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS;
    let mut heads = Vec::new();
    let mut heading = None;
    let mut used = std::collections::HashSet::from(["nus-document-style".to_string()]);
    for event in Parser::new_ext(source, options) {
        match event {
            Event::Start(Tag::FootnoteDefinition(name)) => {
                used.insert(name.into_string());
            }
            Event::Start(Tag::Heading { level, .. }) => heading = Some((level, String::new())),
            Event::Text(t) | Event::Code(t) => {
                if let Some((_, text)) = &mut heading {
                    text.push_str(&t);
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(h) = heading.take() {
                    heads.push(h);
                }
            }
            _ => {}
        }
    }
    // A literal "Part 2-1" can collide with the second "Part 2". Reserve
    // generated fragments as well, so every contents link has its own target.
    let mut next_suffix = std::collections::HashMap::new();
    let ids: Vec<String> = heads
        .iter()
        .map(|(_, s)| {
            let base = s
                .to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric() || c.is_whitespace() || *c == '-' || *c == '_')
                .map(|c| if c.is_whitespace() { '-' } else { c })
                .collect::<String>();
            let base = if base.is_empty() {
                "section".into()
            } else {
                base
            };
            let mut id = base.clone();
            while !used.insert(id.clone()) {
                let count = next_suffix.entry(base.clone()).or_insert(1usize);
                id = format!("{base}-{count}");
                *count += 1;
            }
            id
        })
        .collect();
    let mut index = 0;
    let events = Parser::new_ext(source, options).map(|event| match event {
        Event::Html(t) | Event::InlineHtml(t) => Event::Text(t),
        Event::Start(Tag::Heading {
            level,
            classes,
            attrs,
            ..
        }) => {
            let id = ids[index].clone();
            index += 1;
            Event::Start(Tag::Heading {
                level,
                id: Some(id.into()),
                classes,
                attrs,
            })
        }
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) => Event::Start(Tag::Link {
            link_type,
            dest_url: if safe_url(&dest_url, false, p) {
                dest_url
            } else {
                "#".into()
            },
            title,
            id,
        }),
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) => Event::Start(Tag::Image {
            link_type,
            dest_url: if safe_url(&dest_url, true, p) {
                dest_url
            } else {
                "".into()
            },
            title,
            id,
        }),
        other => other,
    });
    let mut out = String::new();
    if p.contents && !heads.is_empty() {
        out.push_str(
            "<details class='contents'><summary>Contents</summary><nav aria-label='Contents'><ul>",
        );
        let first_level = heads
            .iter()
            .map(|(level, _)| *level as usize)
            .min()
            .unwrap();
        for ((level, text), id) in heads.iter().zip(&ids) {
            out.push_str(&format!(
                "<li style='padding-inline-start:{}em'><a href='#{}'>{}</a></li>",
                *level as usize - first_level,
                escape(id),
                escape(if text.is_empty() { id } else { text })
            ));
        }
        out.push_str("</ul></nav></details>");
    }
    // Wrap only parser-generated tables. Raw document HTML was turned into
    // literal text above and cannot contribute markup here.
    let events = events.flat_map(|event| {
        let before = matches!(event, Event::Start(Tag::Table(_))).then_some(Event::Html(
            "<div class='table-scroll' tabindex='0' role='region' aria-label='Markdown table'>"
                .into(),
        ));
        let after =
            matches!(event, Event::End(TagEnd::Table)).then_some(Event::Html("</div>".into()));
        before.into_iter().chain([event]).chain(after)
    });
    pulldown_cmark::html::push_html(&mut out, events);
    out
}
/// Validate once without materializing an unbounded Value tree. For the visible
/// prefix, use serde's token boundaries so keys stay in order (including
/// duplicates) and a large ID or precise decimal never passes through f64.
struct JsonTree<'a> {
    rest: &'a str,
    remaining: usize,
    limited: bool,
    html: String,
}
impl JsonTree<'_> {
    fn token(&mut self) -> Option<()> {
        let mut tokens =
            serde_json::Deserializer::from_str(self.rest).into_iter::<serde::de::IgnoredAny>();
        tokens.next()?.ok()?;
        let (token, tail) = self.rest.split_at(tokens.byte_offset());
        push_escaped(&mut self.html, token);
        self.rest = tail.trim_start();
        Some(())
    }

    fn value(&mut self, depth: usize) -> Option<()> {
        self.remaining -= 1;
        let (kind, unit, close) = match self.rest.as_bytes().first()? {
            b'[' => ("Array", "item", ']'),
            b'{' => ("Object", "key", '}'),
            _ => {
                self.html.push_str("<code class='value'>");
                self.token()?;
                self.html.push_str("</code>");
                return Some(());
            }
        };
        self.rest = self.rest[1..].trim_start();
        self.html.push_str(if depth < 2 {
            "<details open>"
        } else {
            "<details>"
        });
        let summary = self.html.len();
        self.html.push_str("<dl>");
        let mut count = 0;
        while !self.rest.starts_with(close) {
            if self.remaining == 0 || depth >= 32 {
                self.limited = true;
                self.html
                    .push_str("<dt>Tree limit reached. See Source below.</dt><dd></dd>");
                break;
            }
            if count != 0 {
                self.rest = self.rest.strip_prefix(',')?.trim_start();
            }
            self.html.push_str("<dt>");
            if close == '}' {
                self.token()?;
                self.rest = self.rest.strip_prefix(':')?.trim_start();
            } else {
                write!(&mut self.html, "{count}").ok()?;
            }
            self.html.push_str("</dt><dd>");
            self.value(depth + 1)?;
            self.html.push_str("</dd>");
            count += 1;
            if self.limited {
                break;
            }
        }
        if !self.limited {
            self.rest = self.rest.strip_prefix(close)?.trim_start();
        }
        let label = if self.limited {
            format!("<summary>{kind} · partial</summary>")
        } else {
            let plural = if count == 1 { "" } else { "s" };
            format!("<summary>{kind} · {count} {unit}{plural}</summary>")
        };
        self.html.insert_str(summary, &label);
        self.html.push_str("</dl></details>");
        Some(())
    }
}

fn json_document(source: &str) -> String {
    if let Err(error) = serde_json::from_str::<serde::de::IgnoredAny>(source) {
        return format!(
            "<p role='alert'>Invalid JSON: {}</p>{}",
            escape(&error.to_string()),
            text_document(source, Some(error.line()))
        );
    }
    let mut tree = JsonTree {
        rest: source.trim_start(),
        remaining: 20_000,
        limited: false,
        html: String::new(),
    };
    if tree.value(0).is_none() {
        // Even if the tree could not be built, always show the original data.
        return text_document(source, None);
    }
    let mut out = tree.html;
    if tree.limited {
        out.insert_str(0, "<p class='tree-limit'>Partial tree · <a href='#json-source'>Jump to complete source</a></p>");
    }
    out.push_str(if tree.limited {
        "<details open id='json-source'><summary>Source</summary><pre><code>"
    } else {
        "<details id='json-source'><summary>Source</summary><pre><code>"
    });
    push_escaped(&mut out, source);
    out.push_str("</code></pre></details>");
    out
}

/// Empty anchors supply line links without adding numbers to copied text.
/// Keep very long logs in one text node instead of creating millions of spans.
fn text_document(source: &str, error_line: Option<usize>) -> String {
    let mut out = String::from("<pre class='text'><code>");
    let normalized = source
        .contains('\r')
        .then(|| source.replace("\r\n", "\n").replace('\r', "\n"));
    let source = normalized.as_deref().unwrap_or(source);
    if source.split_inclusive('\n').take(20_001).count() > 20_000 {
        push_escaped(&mut out, source);
    } else {
        for (i, line) in source.split_inclusive('\n').enumerate() {
            let n = i + 1;
            let class = if Some(n) == error_line {
                "line error"
            } else {
                "line"
            };
            write!(out, "<span class='{class}' id='L{n}'><a href='#L{n}' tabindex='-1' aria-label='Line {n}' data-line='{n}'></a>").unwrap();
            push_escaped(&mut out, line);
            out.push_str("</span>");
        }
    }
    out.push_str("</code></pre>");
    out
}

fn csv_table(source: &str, tsv: bool, header: bool) -> Result<String, String> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(if tsv { b'\t' } else { b',' })
        .from_reader(source.as_bytes());
    let mut html = String::new();
    let mut row = csv::StringRecord::new();
    let plural = |n| if n == 1 { "" } else { "s" };
    let (mut rows, mut cells, mut width, mut uneven) = (0, 0, 0, 0);
    while reader.read_record(&mut row).map_err(|e| e.to_string())? {
        cells += row.len();
        if rows >= 10_000 || cells > 100_000 {
            return Err("This table exceeds the 10,000 row / 100,000 cell viewer limit. Open the source in the editor.".into());
        }
        if rows == 0 {
            width = row.len();
        }
        let headings = header && rows == 0;
        if headings {
            html.push_str("<thead><tr><th class='row-num' scope='col' aria-label='Row'>#</th>");
        } else {
            let n = rows + 1 - usize::from(header);
            if n == 1 {
                html.push_str("<tbody>");
            }
            let mut warning = String::new();
            if row.len() != width {
                uneven += 1;
                write!(
                    warning,
                    " title='Expected {width} field{}, found {}' class='uneven'",
                    plural(width),
                    row.len(),
                )
                .unwrap();
            }
            write!(html, "<tr id='R{n}'{warning}><th class='row-num' scope='row'><a href='#R{n}' tabindex='-1'>{n}</a></th>").unwrap();
        }
        for cell in row.iter() {
            html.push_str(if headings { "<th scope='col'>" } else { "<td>" });
            push_escaped(&mut html, cell);
            html.push_str(if headings { "</th>" } else { "</td>" });
        }
        html.push_str("</tr>");
        if headings {
            html.push_str("</thead>");
        }
        rows += 1;
    }
    if rows == 0 {
        return Ok("<p>This table is empty.</p>".into());
    }
    let data_rows = rows - usize::from(header);
    if data_rows > 0 {
        html.push_str("</tbody>");
    }
    let mut stats = format!(
        "{data_rows} row{} · {width} column{}",
        plural(data_rows),
        plural(width)
    );
    if uneven != 0 {
        write!(
            stats,
            " · {uneven} row{} with a different field count",
            plural(uneven)
        )
        .unwrap();
    }
    html.insert_str(0, &format!(
        "<p class='table-stats'>{stats}</p><div class='table-scroll' tabindex='0' role='region' aria-label='Data table'><table>"
    ));
    html.push_str("</table></div>");
    Ok(html)
}
pub fn render(path: &Path, source: &str, config: &Config) -> String {
    let p = &config.prefs;
    let kind = Kind::of(path).unwrap_or(Kind::Text);
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let body = match kind {
        Kind::Markdown => markdown(source, p),
        Kind::Json => json_document(source),
        Kind::Csv => csv_table(
            source,
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("tsv")),
            p.csv_header,
        )
        .unwrap_or_else(|e| format!("<p role='alert'>{}</p>", escape(&e))),
        Kind::Text => text_document(source, None),
    };
    document(path, kind, &body, config)
}
/// Use the same stylesheet for the initial file and in-place preference
/// changes. All values come from enums, bounded numbers and RGB channels.
pub(crate) fn document_style(config: &Config) -> String {
    let p = &config.prefs;
    let rgb = |c: [f32; 4]| {
        format!(
            "#{:02x}{:02x}{:02x}",
            (c[0].clamp(0.0, 1.0) * 255.0) as u8,
            (c[1].clamp(0.0, 1.0) * 255.0) as u8,
            (c[2].clamp(0.0, 1.0) * 255.0) as u8
        )
    };
    let (bg, fg, accent) = match p.theme {
        Theme::Follow => (rgb(config.paper), rgb(config.ink), rgb(config.accent)),
        Theme::Paper => ("#faf8f2".into(), "#24272b".into(), "#176075".into()),
        Theme::Ink => ("#1d2025".into(), "#ecebe6".into(), "#85cddb".into()),
    };
    let font = match p.font {
        Font::Serif => "Georgia,serif",
        Font::Sans => "system-ui,sans-serif",
        Font::Mono => "ui-monospace,monospace",
    };
    format!(
        ":root{{color-scheme:light dark;--paper:{bg};--ink:{fg};--accent:{accent}}}body{{font:{size}px/{line} {font}}}main{{max-width:{width}px}}pre{{white-space:{wrap}}}",
        size = p.text_size.clamp(12, 28),
        line = p.line_height.clamp(120, 220) as f32 / 100.0,
        width = p.width.clamp(520, 1600),
        wrap = if p.wrap { "pre-wrap" } else { "pre" },
    )
}

// Keep layout separate from the live typography and palette stylesheet.
const LAYOUT: &str = r#"
*{box-sizing:border-box}
html{background:var(--paper);color:var(--ink);--rule:color-mix(in srgb,var(--ink) 16%,var(--paper));--tint:color-mix(in srgb,var(--accent) 12%,var(--paper))}
body{margin:0}
main{margin:auto;padding:28px clamp(16px,4vw,48px) 80px;overflow-wrap:anywhere}
header{border-bottom:1px solid var(--rule);padding-bottom:18px;margin-bottom:30px;font:12px/1.6 system-ui,sans-serif}
header h1{font-size:16px;margin:4px 0}
header p{margin:0;opacity:.7}
a{color:var(--accent)}
:focus-visible{outline:2px solid var(--accent);outline-offset:3px}
h1,h2,h3,h4,h5,h6{line-height:1.2;scroll-margin-top:24px}
article :is(h1,h2,h3,h4,h5,h6):target{box-shadow:-.25em 0 var(--accent);padding-left:.25em}
h1{font-size:2.1em}
h2{margin-top:1.7em}
img{max-width:100%;height:auto}
pre,code{font-family:ui-monospace,monospace;font-size:.85em}
pre{overflow:auto;padding:18px;background:color-mix(in srgb,var(--ink) 5%,var(--paper));border:1px solid var(--rule);border-radius:4px}
pre code{font-size:1em}
blockquote{border-left:3px solid var(--accent);margin:24px 0;padding:0 20px}
hr{border:0;border-top:1px solid var(--accent)}
details{margin:12px 0}
summary{cursor:pointer;color:var(--accent);font:500 .9em/1.6 system-ui,sans-serif}
.contents{font-size:.9em}
.contents ul{list-style:none;padding:0 1em}
.contents a{text-decoration:none}
.contents a:hover{text-decoration:underline}
dl{margin:4px 0 4px .4em;border-left:1px solid var(--rule);padding-left:.85em}
dt{font:600 .8em/1.6 ui-monospace,monospace;white-space:pre-wrap}
dd{margin:0 0 .45em .8em;min-width:0}
dd details{margin:0}
.value{white-space:pre-wrap}
@media(min-width:580px){
  article>details>dl{display:grid;grid-template-columns:fit-content(36%) minmax(0,1fr);column-gap:1em}
  article>details>dl>dt{padding-top:.16em}
  article>details>dl>dd{margin-left:0}
}
.table-stats,.tree-limit{font:500 .8em/1.5 system-ui,sans-serif}
.table-scroll{overflow:auto;max-height:75vh;scroll-padding-top:4em;border:1px solid var(--rule);border-radius:4px}
table{border-spacing:0;width:max-content;min-width:100%;font:.85em/1.5 system-ui,sans-serif;font-variant-numeric:tabular-nums}
th,td{border-bottom:1px solid var(--rule);max-width:clamp(18ch,50vw,52ch);text-align:left;vertical-align:top;padding:9px 13px;white-space:pre-wrap}
thead th{position:sticky;top:0;background:var(--paper);z-index:1}
tr:nth-child(even){background:color-mix(in srgb,var(--ink) 4%,var(--paper))}
.row-num{user-select:none;position:sticky;left:0;background:var(--paper);text-align:right;border-right:1px solid var(--rule)}
thead .row-num{z-index:2}
.uneven .row-num,.line.error{box-shadow:inset 3px 0 var(--accent);font-weight:bold}
.uneven .row-num::after{content:" !"}
.text{padding:12px 8px}
.text:has(.line){padding-left:7.5ch;background-image:linear-gradient(to right,transparent 6.5ch,var(--rule) 6.5ch calc(6.5ch + 1px),transparent 0)}
.line{scroll-margin-top:2em}
.line a{display:inline-block;margin-left:-6.5ch;margin-right:1ch;width:5.5ch;text-align:right;user-select:none;padding-right:.8ch}
.line a::before{content:attr(data-line)}
.row-num a,.line a{color:inherit;opacity:.6;text-decoration:none}
.row-num a:hover,.line a:hover,:target a{opacity:1;color:var(--accent);text-decoration:underline}
.line:target,.line.error,tr:target,tbody tr:hover{background:var(--tint)}
@media print{
  header,.contents{display:none}
  main{max-width:none}
  .table-scroll,pre{overflow:visible;max-height:none}
  table{width:100%}
}
"#;

fn document(path: &Path, kind: Kind, body: &str, config: &Config) -> String {
    let p = &config.prefs;
    let images = format!(
        "{} {}",
        if p.local_images { "file:" } else { "" },
        if p.remote_images { "https: http:" } else { "" }
    );
    let images = if images.trim().is_empty() {
        "'none'"
    } else {
        images.trim()
    };
    let title = escape(&path.file_name().unwrap_or_default().to_string_lossy());
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src {images}; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; object-src 'none'"><title>{title}</title><style id="nus-document-style">{style}</style><style>{LAYOUT}</style></head><body><main><header><span>{kind} · FILE VIEWER</span><h1>{title}</h1><p>Right-click to edit source · Customize in Settings → File viewers</p></header><article>{body}</article></main></body></html>"#,
        style = document_style(config),
        kind = kind.label()
    )
}
/// Called on CEF's resource thread. Size limits are applied before allocation.
pub fn load(url: &str, config: &Config) -> Option<Vec<u8>> {
    let url = url::Url::parse(url).ok()?;
    let path = url.to_file_path().ok()?;
    let kind = Kind::of(&path)?;
    if !config.prefs.allows(kind) {
        return None;
    }
    let result = (|| -> Result<String, String> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // A named pipe with a .md/.txt suffix must not block the CEF I/O
            // thread waiting for a writer before we can check its file type.
            options.custom_flags(libc::O_NONBLOCK);
        }
        let file = options.open(&path).map_err(|e| e.to_string())?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Err(
                "File exceeds the 8 MiB viewer limit. Open the source in the editor.".into(),
            );
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("File grew beyond the viewer limit.".into());
        }
        String::from_utf8(bytes).map_err(|_| {
            "This file is not UTF-8 text. Open it in an external editor to choose its encoding."
                .into()
        })
    })();
    Some(
        match result {
            Ok(source) => render(&path, &source, config),
            Err(e) => document(
                &path,
                kind,
                &format!("<p role='alert'>{}</p>", escape(&e)),
                config,
            ),
        }
        .into_bytes(),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn named_pipes_are_rejected_without_waiting_for_a_writer() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipe.md");
        let cpath = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(cpath.as_ptr(), 0o600) }, 0);
        let url = url::Url::from_file_path(&path).unwrap();
        let html = load(url.as_str(), &Config::default()).unwrap();
        assert!(String::from_utf8(html).unwrap().contains("role='alert'"));
    }
    #[test]
    fn markdown_preserves_relative_assets_and_anchors_without_active_html() {
        let h=render(Path::new("a.md"),"# Hello world\n[Jump](#hello-world)\n![Local](images/a%20b.png)\n[Next](../next.md)\n<script>alert(1)</script>\n[bad](javascript:alert)\n![Remote](https://example.test/a.png)",&Config::default());
        assert!(h.contains("id=\"hello-world\""));
        assert!(h.contains("src=\"images/a%20b.png\""));
        assert!(h.contains("href=\"../next.md\""));
        assert!(!h.contains("<script>"));
        assert!(!h.contains("javascript:"));
        assert!(!h.contains("src=\"https:"));
    }
    #[test]
    fn quoted_csv_and_json_are_safe() {
        let h = csv_table("name,note\nAda,\"line one\nline two, yes\"\n", false, true).unwrap();
        assert!(h.contains("line one\nline two, yes"));
        assert!(h.contains("scope='col'"));
        let h = render(
            Path::new("x.json"),
            "{\"x\":\"<img src=x onerror=evil()>\"}",
            &Config::default(),
        );
        assert!(h.contains("&lt;img"));
        assert!(!h.contains("<img src=x"));
        assert!(h.contains("<details open>"));
    }
    #[test]
    fn contents_links_remain_unique_and_wide_markdown_tables_scroll() {
        let h = markdown(
            "# Résumé\n## Résumé-1\n## Résumé\n## Résumé\n\n| Name | Note |\n|---|---|\n|Ada|**A**|",
            &Preferences::default(),
        );
        for id in ["résumé", "résumé-1", "résumé-2", "résumé-3"] {
            assert_eq!(h.matches(&format!("id=\"{id}\"")).count(), 1);
            assert_eq!(h.matches(&format!("href='#{id}'")).count(), 1);
        }
        assert!(h.contains("aria-label='Markdown table'"));
        assert!(h.contains("<strong>A</strong>"));
        assert!(h.find("</table>").unwrap() < h.find("</div>").unwrap());
        let h = markdown(
            "# Foot\n\nCitation[^foot]\n\n[^foot]: Note",
            &Preferences::default(),
        );
        assert_eq!(h.matches("id=\"foot\"").count(), 1);
        assert!(h.contains("href='#foot-1'"));
    }

    #[test]
    fn file_url_json_preserves_order_duplicates_precision_and_original_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raw #1.JSON");
        let source =
            r#" { "z":18446744073709551619, "a":1.2300000e+1000, "z":["a\",b",false,null,{}] } "#;
        std::fs::write(&path, format!("\u{feff}{source}")).unwrap();
        let url = url::Url::from_file_path(path).unwrap();
        let h = String::from_utf8(load(url.as_str(), &Config::default()).unwrap()).unwrap();
        assert!(!h.contains("Invalid JSON"));
        let (tree, raw) = h.split_once("<summary>Source</summary>").unwrap();
        assert_eq!(tree.matches("<dt>&quot;z&quot;</dt>").count(), 2);
        assert!(tree.find("18446744073709551619").unwrap() < tree.find("1.2300000e+1000").unwrap());
        assert!(tree.contains("Array · 4 items"));
        assert!(tree.contains("Object · 3 keys"));
        assert!(raw.contains(&format!("<code>{}</code>", escape(source))));
    }

    #[test]
    fn json_limits_the_tree_but_validates_and_keeps_the_entire_source() {
        let source = format!("[{}42]", "0,".repeat(20_000));
        let html = json_document(&source);
        assert_eq!(html.matches("<code class='value'>").count(), 19_999);
        assert_eq!(html.matches("Tree limit reached").count(), 1);
        assert!(html.contains(&source));
        let deep = format!("{}1{}", "[".repeat(1_000), "]".repeat(1_000));
        let html = json_document(&deep);
        assert!(html.contains("Tree limit reached"));
        assert!(html.contains(&deep));
        assert!(json_document(&format!("{source},")).contains("Invalid JSON"));
    }

    #[test]
    fn malformed_json_marks_the_reported_line_and_keeps_literal_text() {
        let h = json_document("{\n  \"x\": true,\n  <bad>\n}");
        assert!(h.contains("Invalid JSON"));
        assert!(h.contains("class='line error' id='L3'"));
        assert!(h.contains("&lt;bad&gt;"));
    }

    #[test]
    fn line_links_keep_leading_blanks_and_do_not_add_digits_to_text() {
        let html = text_document("\r\nsecond\r\n<txt>\r", None);
        assert!(html.contains("data-line='1'></a>\n</span>"));
        assert!(html.contains("data-line='2'></a>second\n</span>"));
        assert!(html.contains("href='#L3'"));
        assert!(html.contains("&lt;txt&gt;\n</span>"));
        assert!(!html.contains("L4"));
        let many = "\n".repeat(20_001);
        let plain = text_document(&many, None);
        assert!(plain.contains(&many));
        assert!(!plain.contains("<span"));
    }

    #[test]
    fn tsv_row_links_count_records_and_flag_missing_fields() {
        let h = csv_table("id\tnote\n1\t\"two\nlines\"\n2\n3\t\n", true, true).unwrap();
        assert!(h.contains("3 rows · 2 columns · 1 row with a different field count"));
        assert!(h.contains("<td>two\nlines</td>"));
        assert!(h.contains("id='R2' title='Expected 2 fields, found 1' class='uneven'"));
        assert!(h.contains("href='#R3'"));
        assert!(!h.contains("id='R4'"));
        let h = csv_table("x,y\n", false, false).unwrap();
        assert!(h.contains("1 row · 2 columns"));
        assert!(h.contains("id='R1'"));
        assert!(!h.contains("<thead>"));
        let h = csv_table("x,y\n", false, true).unwrap();
        assert!(h.contains("0 rows · 2 columns"));
        assert!(!h.contains("</tbody>"));
        assert!(csv_table("", false, true).unwrap().contains("empty"));
    }

    #[test]
    fn initial_and_live_styles_use_the_same_reading_preferences() {
        let mut config = Config::default();
        config.prefs.set(Setting::Width(1100));
        config.prefs.set(Setting::Wrap(false));
        config.prefs.set(Setting::Size(24));
        let style = document_style(&config);
        assert!(style.contains("max-width:1100px"));
        assert!(style.contains("white-space:pre}"));
        assert!(style.contains("font:24px/1.7"));
        let html = render(Path::new("notes.md"), "Example", &config);
        assert!(html.contains(&format!(
            r#"<style id="nus-document-style">{style}</style>"#
        )));
    }

    #[test]
    fn toggles_and_theme_roundtrip() {
        let mut c = Config::default();
        c.prefs.set(Setting::Format(Kind::Markdown, false));
        assert!(!c.prefs.allows(Kind::Markdown));
        assert!(c.prefs.allows(Kind::Json));
        c.prefs.set(Setting::Theme(Theme::Ink));
        let c2: Preferences =
            serde_json::from_str(&serde_json::to_string(&c.prefs).unwrap()).unwrap();
        assert_eq!(c.prefs, c2);
        assert!(render(Path::new("a.txt"), "<hello>", &c).contains("#1d2025"));
    }
    #[test]
    fn missing_and_non_utf8_files_produce_readable_errors() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("missing.md");
        assert!(String::from_utf8(
            load(
                url::Url::from_file_path(&p).unwrap().as_str(),
                &Config::default()
            )
            .unwrap()
        )
        .unwrap()
        .contains("role='alert'"));
        std::fs::write(&p, [255]).unwrap();
        assert!(String::from_utf8(
            load(
                url::Url::from_file_path(&p).unwrap().as_str(),
                &Config::default()
            )
            .unwrap()
        )
        .unwrap()
        .contains("not UTF-8"));
    }
}
