//! The welcome page: a full tab, not a PTY — the whole of nus laid out
//! as a ruled document you can act from. Every row has a chord you can
//! read and, where it makes sense, a TRY button that does the thing:
//! opens the palette, runs a demo in a shell, lights hints, opens
//! Look. The first section is a checklist that reads the real state
//! (shell integration per profile, default browser, login item, the
//! look). It opens on first launch, from F1, the palette, and settings.

use nus_render::text::Style;
use nus_render::{Rect, Scene};
use std::sync::Arc;

use crate::app::{Caps, fade, hover_key, App, Pane, PaletteMode};
use nus_render::theme::metric as m;

/// What a welcome-page control does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Palette(PaletteMode),
    NewShell,
    NewTab,
    Prompt,
    Split,
    Preferences,
    Look(usize),
    Settings(usize),
    Reader,
    Hints,
    Find,
    Demo(&'static str),
    Rules,
    DefaultBrowser,
    LoginItem,
    NewWindow,
    NewPrivateWindow,
    Report(crate::support::Kind),
    Rename,
    RenameTab,
    Close,
    ImportSettings,
    /// Terminal first, or browser first.
    Lead(crate::settings::Lead),
    /// The profile card.
    Me,
    Pins(crate::pins::Act),
    EditPins,
    Scroll(f32),
    /// GET or REMOVE an optional tool by id.
    Bundle(String),
    /// Slide the hover sidebar in, from the shape on its edge.
    Sidebar,
}

/// One visible action shared by pointer hit testing and accessibility.
#[derive(Clone)]
pub(crate) struct Control {
    pub bounds: Rect,
    pub act: Act,
    pub label: String,
}

impl Control {
    fn new(bounds: Rect, act: Act, label: impl Into<String>) -> Self {
        Self { bounds, act, label: label.into() }
    }
}

/// One row: chord (may be empty), title, what it does, an optional action.
struct Row {
    chord: String,
    title: String,
    what: String,
    act: Option<(&'static str, Act)>,
}

fn row(chord: impl Into<String>, title: impl Into<String>, what: impl Into<String>, act: Option<(&'static str, Act)>) -> Row {
    Row { chord: chord.into(), title: title.into(), what: what.into(), act }
}

/// The platform's chord prefix in words.
fn k(key: &str) -> String {
    if cfg!(target_os = "macos") { format!("⌘⇧{key}") } else { format!("CTRL+SHIFT+{key}") }
}

impl App {
    /// Open the welcome page as its own tab (or go to it).
    pub(crate) fn open_welcome(&mut self) {
        if crate::private::enabled() { self.open_home(); return; }
        if let Some(i) = self.tabs.iter().position(|t| matches!(t.left, Pane::Hints(_))) {
            return self.activate(i);
        }
        let tab = self.make_tab(Pane::Hints(crate::app::HintsPane { rect: Rect::new(0.0, 0.0, 1.0, 1.0), scroll: 0.0 }), None);
        let at = self.add_tab(tab);
        self.activate(at);
        self.layout();
    }

    /// Shared desktop/notice mark, made once per look.
    pub(crate) fn desktop_icon(&mut self) -> Option<Arc<wgpu::BindGroup>> {
        let signal = self.standard_icon_signal();
        let key = (self.theme.mode, signal);
        if let Some((k, b)) = &self.welcome_icon_tex {
            if *k == key {
                return Some(b.clone());
            }
        }
        let size = 96;
        let rgba = nus_render::dock_icon::render(size, signal, nus_render::dock_icon::Face::Newsreader);
        let bgra: Vec<u8> = rgba.chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("desktop icon"),
            size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &bgra,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size * 4), rows_per_image: Some(size) },
            wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
        );
        let b = (self.bind_texture)(&tex);
        self.welcome_icon_tex = Some((key, b.clone()));
        Some(b)
    }

    /// The sections, with live state folded in.
    fn welcome_sections(&self) -> Vec<(&'static str, &'static str, Vec<Row>)> {
        use crate::settings::{LOOK_PRESETS, LOOK_FONTS, LOOK_CURSOR, SEC_SOUND, SEC_STARTUP, SEC_TERMINAL, SEC_BROWSER};
        let ink = self.theme.mode == nus_render::Mode::Ink;
        let default_browser = crate::little::registered();
        let login = crate::little::login_item_registered();
        let lead = self.behavior.lead;
        let me_row = match &self.me {
            Some(me) => row("", "Your profile", format!("{} · {} with nus · a folder on this machine, no account, no telemetry", me.name, me.day_word()), Some(("OPEN", Act::Me))),
            None => row("", "Your profile", "not set up yet · a name, a face, this device's name · it lives in a folder here; no account, no server, nothing counted", Some(("SET UP", Act::Me))),
        };
        let mut start = vec![
            me_row,
            match lead {
                crate::settings::Lead::Terminal => row("", "Terminal first", "An empty prompt starts a shell. New tabs use the destination chosen in Start/New Tab.", Some(("BROWSER FIRST", Act::Lead(crate::settings::Lead::Browser)))),
                crate::settings::Lead::Browser => row("", "Browser first", "Press Enter at an empty prompt to search recent items. New tabs use the destination chosen in Start/New Tab.", Some(("TERMINAL FIRST", Act::Lead(crate::settings::Lead::Terminal)))),
            },
            row("", "Look", format!("{} · {} · {} frame", self.preset_name.to_lowercase(), if ink { "ink" } else { "paper" }, self.surface.shell.name()), Some(("OPEN LOOK", Act::Look(LOOK_PRESETS)))),
            row("", "Default browser", if default_browser { "nus is your default browser · links from other apps open in the little window".to_string() } else { "not yet · links from other apps would open here in a little window".to_string() }, if default_browser { None } else { Some(("MAKE DEFAULT", Act::DefaultBrowser)) }),
            row("", "Start on login", if login { "on · nus starts with the system".to_string() } else { "off".to_string() }, Some((if login { "TURN OFF" } else { "TURN ON" }, Act::LoginItem))),
        ];
        let shown: Vec<nus_pty::Profile> = self.shell_order(false).into_iter().filter(|&i| self.shell_group(i) != crate::shells::Group::Machine).filter_map(|i| self.profiles.get(i).cloned()).collect();
        for p in shown.iter().take(4) {
            let kind = crate::shell::kind_of(&p.program);
            let on = self.behavior.shell_integration && !matches!(kind, crate::shell::Kind::Other);
            start.push(row("", if on { "Shell integration" } else { "Shell integration · off" }, format!("{} · {}", p.name, crate::shell::describe(kind)), Some(("TERMINAL SETTINGS", Act::Settings(SEC_TERMINAL)))));
        }
        if self.previous_install.is_some() {
            start.insert(0, row("", "Previous installation", "This installation uses defaults. Import appearance, start-page and sidebar settings, or Get started to keep defaults. Browsing data stays in the previous installation.", Some(("IMPORT SETTINGS", Act::ImportSettings))));
        }
        start.push(row("", "Reading list", "One list for saved pages, local files and notes. Right-click to add or edit an item. The starting nus.dev link can be removed permanently.", None));
        let shell = vec![
            row("ENTER", "A URL at the prompt", "type a URL at a fresh prompt and Enter opens it beside; Ctrl+Enter runs it in the shell", Some(("TRY", Act::Demo("https://docs.rs/wgpu")))),
            row(k("↑ / ↓"), "Jump between prompts", "each command is a block: a hairline where it starts, an × code when it failed, DONE when a long one finishes", Some(("TRY", Act::Demo("git log --oneline -3")))),
            row(k("C"), "Copy the last output", "or the selection when there is one · right-click copies a selection, pastes otherwise", None),
            row(k("V"), "Paste, carefully", "bracketed when the program asks; many lines or control characters ask first", None),
            row(k("O"), "Hints", "labels over every URL, path and hash on screen · type one: URLs open, the rest copies", Some(("TRY", Act::Hints))),
            row(k("F"), "Find in scrollback", "a band; Enter next, Shift+Enter back; the scrollbar's ticks are the prompts", Some(("TRY", Act::Find))),
            row("→ / END", "Predictions", "the history entry that continues your line ghosts after the caret; Right or End accepts · tokens color as you type", Some(("TRY", Act::Demo("git st")))),
            row("CLICK", "Select and move", "double-click a word, triple a line, Ctrl+triple a command's output · at a prompt a click moves the caret", None),
            row("", "Hover a block", "a gutter rule and two chips: copy its output, run it again", None),
            row("", "Images", "Kitty and iTerm2 image protocols draw right in the shell (icat, timg, chafa)", None),
        ];
        let pages = vec![
            row(k("T"), "New tab", "opens the start page selected in Start/New Tab; hold or right-click NEW TAB to choose a shell or page", Some(("TRY", Act::NewTab))),
            row("", "Swipe back", "Go back through a page’s history. At the first page of a tab opened by a link, swipe back to close it and return to the original tab.", None),
            row(k("K"), "The palette", "tabs, ports, history, commands to run again, settings, ask an assistant", Some(("TRY", Act::Palette(PaletteMode::Go)))),
            row(if cfg!(target_os = "macos") { "⌘D" } else { "CTRL+D" }, "Keep a page", "the ribbon at the end of the address fills, and a slip says where it went: on the reading list, in a folder, with a copy for when the page won't load", None),
                        row(k("L"), "Address", "history ranked by visits and recency; a search when it isn't a URL", Some(("TRY", Act::Palette(PaletteMode::Url)))),
            row(k("D"), "Split", "a page beside the shell, or two of anything", Some(("TRY", Act::Split))),
            row(if cfg!(target_os = "macos") { "⌘⌥R" } else { "CTRL+ALT+R" }, "Reader", "the article, set in Newsreader on our paper; the page keeps living underneath", Some(("TRY", Act::Reader))),
            row(if cfg!(target_os = "macos") { "⌘R" } else { "CTRL+R · F5" }, "Reload", "the page again; with Shift, past the cache", None),
            row(k("F"), "Find in page", "the same band, on a page", None),
            row("", "Downloads", format!("straight to {} · the list rises from the footer; click one to reveal it", crate::browser::downloads_dir().to_string_lossy().replace(char::from(92), "/")), None),
            row("", "Permissions", "a page asking for the camera, location or notifications gets a band, not a dialog", None),
            row("", "Content blocking", format!("{} ad, tracker and analytics hosts refused · add yours to profile/blocklist.txt", crate::browser::blocklist_len()), Some(("BROWSER SETTINGS", Act::Settings(SEC_BROWSER)))),
            row("", "Sleep and archive", format!("idle pages sleep after {} minutes and archive after {} hours; pinned tabs and shells never", self.behavior.sleep_after_min, self.behavior.archive_after_h), None),
            row("ESC", "Little nus", "links from other apps open in a small floating window; Ctrl+Shift+O keeps one as a tab", None),
        ];
        let windows = vec![
            row(k("N"), "New incognito window", "Private browser tabs with temporary cookies and no saved history. Downloaded files stay on disk.", Some(("OPEN INCOGNITO", Act::NewPrivateWindow))),
            row("", "Report a bug", "Open a GitHub draft with the version and OS. Review it before posting; no pages, paths or logs are attached.", Some(("REPORT A BUG", Act::Report(crate::support::Kind::Bug)))),
            row("", "Request a feature", "Describe what you want to do and how nus could help. You review and submit the draft on GitHub.", Some(("REQUEST A FEATURE", Act::Report(crate::support::Kind::Feature)))),
            row("SHIFT+F2", "Name this window", format!("“{}” · auto-named from the git root or the host; the name is in the title bar and Alt-Tab", self.window_name()), Some(("RENAME", Act::Rename))),
            row("CTRL+N", "New window", "windows own their tabs; the rail or the header lists them", Some(("OPEN ONE", Act::NewWindow))),
            row("CTRL+1–9", "Tabs by number", "Ctrl+` goes back to the last one; Ctrl+PgUp / PgDn walk them", None),
            row("", "Containers", "named cookie jars: “container” in the palette lists them, switches this window's (its square wears the color; new windows inherit it), reopens a page in one, or makes a new one — sign-ins stay apart", None),
            row("CTRL+SHIFT+F11", "Focus", "the page (or shell) alone in the window: no strip, no sidebar, no rows · the same chord leaves", None),
            row(k("B"), "Compact", "a 48px column of icons; hover a row for its name", None),
            row(k("S"), "The sidebar", "pin it, or let it slide in from the edge · BAR or RAIL header under settings", None),
            row("", "Site panel", "the gear at the end of a page's URL row: zoom (remembered), autoplay, JavaScript, cookies, boosts, blocking and the permissions this site was given · per host", None),
            row("", "Folders", "under the tabs: GITHUB (open pull requests, via gh), PORTS (what's listening), lists from rules.luau, and your own — SAVE TO FOLDER in a page's menu; a saved page never archives", None),
            row(k("?"), "Ask", "a small panel beside the shell: one line in, a few commands out — INSERT at the prompt, RUN, or COPY; the shell, folder and last output go along · claude, codex, copilot, ollama or ANTHROPIC_API_KEY", None),
            row(k("K"), "Chains", "named lists of palette commands in rules.luau — open pages, run commands, tile — and every settings row, by name", None),
            row("ALT+CLICK", "Peek", "a link floats over the page instead of leaving it · Esc closes, Ctrl+Enter keeps it in the stack", None),
            row("", "Split panes", "near a pane's corner the controls bloom: move (drag it onto a sidebar row, or NEW TAB), swap, solo, to its own tab, close · the rule between the panes lights as you near it and drags", None),
            row(k("D"), "Tiles", "Ctrl+click rows, then tile them: side by side, an L, a grid, up to eight · drag a row onto the page to tile it there · every rule drags · Ctrl+Alt+arrows walk the tiles, with Shift they swap", None),
            row("CTRL+ALT+P", "Pane mode", "single keys: hjkl focus, HJKL swap, arrows resize, z zoom, s split, t to a tab, w to another window · Ctrl+Alt+Z undoes any layout change", None),
            row("F2", "Name a tab", "right-click a tab for its menu: rename, an emoji or short string as its icon, a color, pin, close", Some(("RENAME THIS TAB", Act::RenameTab))),
            row("", "Stacks", "pages a page opens sit under it, as deep as they go; fold with the caret, Ctrl+Shift+- folds all; drag a tab onto another to nest it", None),
            row("", "Rules", "profile/rules.luau colors new tabs and windows and boosts pages", Some(("OPEN RULES", Act::Rules))),
        ];
        let look = vec![
            row("", "Themes", "Choose a fixed theme or follow the system. Hold the preview button to see your workspace.", Some(("OPEN", Act::Look(LOOK_PRESETS)))),
            row("", "Fonts", "Choose a pairing or change fonts and sizes individually.", Some(("OPEN", Act::Look(LOOK_FONTS)))),
            row("", "Sound", "Resonance plays six cues for agent activity when enabled", Some(("OPEN", Act::Settings(SEC_SOUND)))),
            row("", "Start/New Tab", "Choose what opens at launch and in a new tab.", Some(("OPEN", Act::Settings(SEC_STARTUP)))),
            row("", "Cursor", "Adjust the text cursor and pointer.", Some(("OPEN", Act::Look(LOOK_CURSOR)))),
            row("F11", "Fullscreen", "the sidebar follows the rule you set for it", None),
        ];
        // Optional tools: what the machine could have, fetched on request.
        use crate::bundles::State;
        let tools: Vec<Row> = crate::bundles::list()
            .into_iter()
            .map(|b| {
                let state = self.bundle_state(&b);
                let (status, button): (String, Option<&'static str>) = match &state {
                    State::Installed => ("installed in this profile".into(), Some("REMOVE")),
                    State::External => ("available on this machine · managed outside nus".into(), None),
                    State::Fetching => ("fetching…".into(), None),
                    State::Failed(e) => (format!("failed · {e}"), Some("TRY AGAIN")),
                    State::Soon => ("managed installation unavailable".into(), None),
                    State::NoPlatform => ("not for this platform yet".into(), None),
                    State::Absent => (format!("about {} MB · profile/{}", b.size_mb, format!("tools/{}",b.id)), Some("GET")),
                };
                let what = format!("{} · {}", b.about, status);
                row(b.kind.caps(), b.name.clone(), what, button.map(|w| (w, Act::Bundle(b.id.clone()))))
            })
            .collect();
        vec![
            ("START HERE", "What's on, what isn't, and where to change it.", start),
            ("OPTIONAL TOOLS", "Do you want these? Nothing arrives unless you say; each is a folder under profile/ you can delete.", tools),
            ("THE SHELL", "Prompt marks make the shell legible: blocks, jumps, hints, predictions.", shell),
            ("PAGES", "A browser under the same carapace, with the same rules.", pages),
            ("WINDOWS AND TABS", "A window owns its tabs. Everyone knows what a window is.", windows),
            ("LOOK", "Customize the window, text and controls.", look),
        ]
    }

    /// Draw the page into `r`, scrolled by the pane's offset.
    pub(crate) fn draw_welcome(&mut self, scene: &mut Scene, r: Rect, scroll: f32) -> f32 {
        let t = self.theme.clone();
        let ink = t.ink;
        let signal = self.surface.signal;
        let label = self.label();
        let strong = self.label_strong();
        let ui = self.ui();
        let dim = Style { color: fade(ink, 0.76), ..ui };
        self.welcome_hits.clear();
        self.welcome_shapes.clear();
        let mut pieces:Vec<[f32;4]>=Vec::new();
        let sc=self.scale;
        let piece=|i:f32,cx:f32,cy:f32,size:f32| [i,(cx-r.x)/sc,(cy-r.y)/sc,size];
        scene.layer(Some(r));
        let pad = self.px(36.0).min(r.w * 0.06);
        let width = (r.w - pad * 2.0).min(self.px(900.0));
        let x = r.x + (r.w-width)*0.5;
        let mut y = r.y + self.px(30.0) - scroll;
        let narrow = width < self.px(540.0);
        let title = Style { font: self.f.wordmark, px: self.px(if narrow { 38.0 } else { 52.0 }), color: ink, tracking: 0.0 };
        self.fonts.draw(scene, title, x, y + title.px, "nus");
        // The renderer temporarily takes ownership of the tab list while painting panes.
        let close_text = if self.previous_install.is_some() {
            "GET STARTED"
        } else if self.registered_tabs == 1 {
            "OPEN HOME"
        } else {
            "CLOSE GUIDE"
        };
        let close_w=(self.fonts.measure(label,close_text)+self.px(20.0)).min(width*0.6);
        let close = Rect::new(x + width - close_w, y+self.px(20.0), close_w, self.px(28.0));
        let fill = if close.contains(self.mouse.0, self.mouse.1) { ink } else { signal };
        scene.rect(close, fill);
        scene.outline(close, self.px(1.0), ink);
        let text = self.fit(strong, close_text, close.w - self.px(16.0));
        self.fonts.draw(scene, Style { color: self.on_fill(fill), ..strong }, close.x+(close.w - self.fonts.measure(strong, &text)) * 0.5, close.y+self.px(19.0), &text);
        self.welcome_hits.push(Control::new(close, Act::Close, close_text));
        y += title.px + self.px(20.0);
        let headline = Style { font: self.f.serif, px: self.px(if narrow {24.0} else {32.0}), color: ink, tracking: 0.0 };
        for line in crate::reader::wrap(&self.fonts,headline,if self.previous_install.is_some() { "Welcome back." } else { "Make yourself at home." },if narrow {width} else {width*0.69}) {
            self.fonts.draw(scene,headline,x,y+headline.px,&line);y+=headline.px+self.px(3.0);
        }
        y += self.px(18.0);
        for text in crate::reader::wrap(&self.fonts, ui, if self.previous_install.is_some() { "This is a new installation. Start with defaults, or import your previous settings below." } else { "Open Home to browse, search or run a command. Press F1 to come back to this guide." }, if narrow {width} else {width * 0.66}) {
            self.fonts.draw(scene, dim, x, y, &text); y += self.px(21.0);
        }
        // Place the existing vector pieces in page whitespace, not one box.
        if !narrow {
            pieces.push(piece(3.0,x+width*0.48,r.y+self.px(54.0)-scroll,0.32));
            pieces.push(piece(5.0,x+width*0.8,r.y+self.px(115.0)-scroll,0.38));
            pieces.push(piece(4.0,x+width*0.91,r.y+self.px(175.0)-scroll,0.30));
            pieces.push(piece(1.0,x+width*0.75,r.y+self.px(160.0)-scroll,0.24));
        } else {
            y+=self.px(22.0);
            pieces.push(piece(3.0,x+width*0.3,y,0.25));
            pieces.push(piece(5.0,x+width*0.78,y,0.30));
            y+=self.px(36.0);
        }
        y += self.px(24.0);
        if !narrow {y=y.max(r.y+self.px(228.0)-scroll);}
        self.fonts.draw(scene,strong,x,y,"YOUR STARTING POINTS");
        y += self.px(18.0);
        let returning = self.previous_install.is_some();
        let cards = if returning { vec![
            ("IMPORT SETTINGS", "Use settings from your previous installation.", Act::ImportSettings),
            ("USE DEFAULTS", "Continue with this installation’s defaults.", Act::Close),
            ("STARTUP", "Review new tabs and windows.", Act::Settings(crate::settings::SEC_STARTUP)),
        ] } else { vec![
            ("YOUR PROFILE", "Name, picture and device.", Act::Me),
            ("HOME", "Open a page or run a command.", Act::Prompt),
            ("LOOK", "Choose a theme and adjust your fonts.", Act::Look(crate::settings::LOOK_PRESETS)),
            ("STARTUP", "Choose what opens in new tabs and windows.", Act::Settings(crate::settings::SEC_STARTUP)),
            ("SETTINGS", "Adjust your workspace preferences.", Act::Preferences),
            ("SHORTCUTS", "Learn the everyday keys.", Act::Settings(11)),
        ] };
        let columns = if width >= self.px(560.0) {3} else if width >= self.px(350.0) {2} else {1};
        let gap = self.px(16.0);
        let cw=(width-gap*(columns-1) as f32)/columns as f32;
        let note_width = cw - self.px(28.0);
        let cards: Vec<_> = cards.into_iter().map(|(name, note, act)| {
            (name, crate::reader::wrap(&self.fonts, ui, note, note_width), act)
        }).collect();
        let lines = cards.iter().map(|(_, lines, _)| lines.len()).max().unwrap_or(2).max(2);
        let ch=self.px(152.0 + (lines - 2) as f32 * 19.0);
        let card_count = cards.len();
        for (i,(name,note,act)) in cards.into_iter().enumerate() {
            let card=Rect::new(x+(i%columns) as f32*(cw+gap),y+(i/columns) as f32*(ch+gap),cw,ch);
            if card.bottom()<r.y || card.y>r.bottom() {continue;}
            let hot=card.contains(self.mouse.0,self.mouse.1);
            let duration=self.motion.dur(130.0);
            let lift_px=self.px(2.0);
            let hover=self.hovers.entry(hover_key("onboarding-card",i)).or_insert_with(|| crate::app::Hover {alpha:crate::anim::Anim::at(0.0),pulse:crate::anim::Anim::at(1.0),hot:false,since:crate::clock::now()});
            if hover.hot!=hot {hover.hot=hot;hover.alpha.go(if hot {1.0} else {0.0},duration);}
            let lift=lift_px*hover.alpha.value();
            if hover.alpha.active() {self.dirty=true;}
            let b=Rect::new(card.x-lift,card.y-lift,card.w,card.h);
            scene.rect(Rect::new(b.x+self.px(4.0),b.y+self.px(4.0),b.w,b.h),if hot {signal} else {ink});
            scene.rect(b,t.paper);scene.outline(b,self.px(2.0),ink);
            let picture=Rect::new(b.x+self.px(14.0),b.y+self.px(14.0),b.w-self.px(28.0),self.px(52.0));
            // The profile face, prompt thumbnail, preset card and Phosphor
            // icons are the same objects used by their destination pages.
            match if returning { if i == 0 { 4 } else { 3 } } else { i } {
                0 => {
                    let face=self.me.as_ref().map(|me|me.face.clone()).unwrap_or(crate::me::Face::Initial);
                    let name=self.me_name();
                    let d=picture.h;
                    self.draw_face(scene,Rect::new(picture.x+(picture.w-d)/2.0,picture.y,d,d),&face,&name);
                }
                1 => self.draw_pic(scene,picture,crate::settings::Pic::StartPrompt),
                2 => {
                    if let Some(theme)=crate::themes::all().into_iter().find(|theme|theme.name==self.preset_name).or_else(||crate::themes::all().into_iter().next()) {
                        let ramp=theme.surface.ramp(ink);
                        let outer=scene.clip();scene.layer(Some(picture.intersect(&r)));
                        self.draw_card(scene,picture,"",&ramp,theme.surface.signal,theme.surface.angle,false,Some((theme.paper.paper,theme.paper.ink,theme.ink.paper,theme.ink.ink)),hover_key("welcome-theme-preview",0));
                        scene.layer(outer);
                    }
                }
                3 => self.draw_pic(scene,picture,crate::settings::Pic::NewPrompt),
                _ => {
                    let icon=if i==4 {nus_render::text::icons::SLIDERS} else {nus_render::text::icons::KEYBOARD};
                    self.fonts.draw_icon(scene,icon,self.px(32.0),picture.x+(picture.w-self.px(32.0))/2.0,picture.y+self.px(10.0),ink);
                }
            }
            let title=self.fit(strong,name,note_width);
            self.fonts.draw(scene,strong,b.x+self.px(14.0),b.y+self.px(91.0),&title);
            for (j,line) in note.into_iter().enumerate() {self.fonts.draw(scene,dim,b.x+self.px(14.0),b.y+self.px(115.0)+j as f32*self.px(19.0),&line);}
            self.welcome_hits.push(Control::new(card, act, name));
        }
        y += card_count.div_ceil(columns) as f32*(ch+gap)+self.px(22.0);
        self.fonts.draw(scene,strong,x,y,"YOUR PINNED TABS");
        let edit_w=self.px(160.0).min(width);
        let edit=Rect::new(if narrow{x}else{x+width-edit_w},if narrow{y+self.px(8.0)}else{y-self.px(21.0)},edit_w,self.px(30.0));
        self.fonts.draw(scene,Style{color:signal,..label},edit.x+self.px(8.0),edit.y+self.px(20.0),"EDIT IN SIDEBAR →");
        self.welcome_hits.push(Control::new(edit, Act::EditPins, "Edit pinned tabs in sidebar"));
        y+=self.px(if narrow{58.0}else{28.0});
        for line in crate::reader::wrap(&self.fonts,ui,"Keep your everyday pages in the sidebar. They open when you click; closing a page keeps its pin.",width) {self.fonts.draw(scene,dim,x,y,&line);y+=self.px(21.0);}
        y+=self.px(12.0);
        let defaults=crate::pins::Pin::defaults();
        let pin_count=defaults.len();
        let pin_cols=if width>=self.px(820.0){4}else if width>=self.px(460.0){2}else{1};
        let pin_w=(width-self.px(12.0)*(pin_cols-1) as f32)/pin_cols as f32;
        for (i,pin) in defaults.into_iter().enumerate() {
            let chosen=self.pins.items.iter().any(|p|p.target==pin.target);
            let cell=Rect::new(x+(i%pin_cols) as f32*(pin_w+self.px(12.0)),y+(i/pin_cols) as f32*self.px(64.0),pin_w,self.px(52.0));
            let radius=self.px(self.surface.shell_radius).min(cell.h*0.5);
            scene.push(nus_render::Instance::rounded(cell,radius,if chosen{t.tint}else{t.paper}));scene.push(nus_render::Instance::stroke(cell,radius,self.px(1.0),if chosen{signal}else{t.dim},None,0.0));
            let icon=pin.icon();
            self.fonts.draw_icon(scene,icon,self.px(19.0),cell.x+self.px(12.0),cell.y+self.px(17.0),ink);
            self.fonts.draw(scene,strong,cell.x+self.px(40.0),cell.y+self.px(31.0),&self.fit(strong,&pin.title,cell.w-self.px(74.0)));
            let check=Rect::new(cell.right()-self.px(27.0),cell.y+self.px(18.0),self.px(15.0),self.px(15.0));
            scene.outline(check,self.px(1.0),if chosen{signal}else{ink});
            if chosen {self.fonts.draw_icon(scene,nus_render::text::icons::CHECK,self.px(14.0),check.x,check.y,signal);}
            self.welcome_hits.push(Control::new(cell, Act::Pins(crate::pins::Act::ToggleDefault(i)), format!("{} {}", if chosen { "Unpin" } else { "Pin" }, pin.title)));
        }
        y+=pin_count.div_ceil(pin_cols) as f32*self.px(64.0)+self.px(24.0);

        pieces.push(piece(6.0,x+width*0.28,y+self.px(8.0),0.34));
        pieces.push(piece(9.0,x+width*0.85,y+self.px(8.0),0.44));
        y+=self.px(48.0);
        let intro="Explore the guide below. Each button opens the feature it describes. You can return here any time with F1.";
        for line in crate::reader::wrap(&self.fonts,ui,intro,width) {self.fonts.draw(scene,dim,x,y,&line);y+=self.px(21.0);}
        y+=self.px(22.0);
        for (section,(name,lede,rows)) in self.welcome_sections().into_iter().enumerate() {
            scene.hline(x,y,width,self.px(m::STRUCTURE),ink);y+=self.px(36.0);
            let kind=[2.0,7.0,8.0,5.0,4.0,9.0][section%6];
            pieces.push(piece(kind,x+width-self.px(34.0),y-self.px(10.0),if kind==4.0 {0.20} else {0.25}));
            self.fonts.draw(scene,strong,x,y,name);y+=self.px(24.0);
            for line in crate::reader::wrap(&self.fonts,ui,lede,width) {self.fonts.draw(scene,dim,x,y,&line);y+=self.px(20.0);}
            y+=self.px(12.0);
            for row in rows {
                let title=self.fit(strong,row.title.caps(),width);
                self.fonts.draw(scene,strong,x,y,&title);y+=self.px(22.0);
                if !row.chord.is_empty() { self.fonts.draw(scene,Style{color:signal,..label},x,y,&row.chord); y+=self.px(21.0); }
                for line in crate::reader::wrap(&self.fonts,ui,&row.what,width) {self.fonts.draw(scene,dim,x,y,&line);y+=self.px(20.0);}
                if let Some((text,act))=row.act {
                    let b=Rect::new(x,y+self.px(4.0),(self.fonts.measure(strong,text)+self.px(24.0)).min(width),self.px(28.0));
                    let hot=b.contains(self.mouse.0,self.mouse.1);
                    scene.rect(b,if hot {ink} else {t.paper});scene.outline(b,self.px(1.0),ink);
                    self.fonts.draw(scene,Style{color:if hot {self.on_fill(ink)} else {ink},..strong},b.x+self.px(12.0),b.y+self.px(19.0),text);
                    self.welcome_hits.push(Control::new(b, act, format!("{} · {}", row.title, text)));y+=self.px(42.0);
                }
                y+=self.px(18.0);scene.hline(x,y,width,self.px(1.0),t.tint);y+=self.px(28.0);
            }
        }
        y+=self.px(24.0);
        // The hover sidebar's edge wears a half disc pointing at it. A pinned
        // sidebar is already in sight, and a pane away from its edge (the far
        // side of a split) has nothing to point at.
        let c=self.content_rect();
        let right=self.sidebar_right();
        let at_edge=if right {r.right()>=c.right()-1.0} else {r.x<=c.x+1.0};
        if at_edge && !self.sidebar_pinned() && self.sidebar_hoverable() {
            let gap=x-r.x;
            let radius=(gap-self.px(10.0)).min(self.px(48.0));
            if radius>=self.px(22.0) {
                let (ex,ey)=(if right {r.right()} else {r.x},r.y+r.h*0.5);
                pieces.push(piece(11.0,ex,ey,radius/(75.0*sc)));
                let hit=Rect::new(if right {ex-radius} else {ex},ey-radius,radius,radius*2.0);
                self.welcome_hits.push(Control::new(hit, Act::Sidebar, "Show sidebar"));
            }
        }
        let reduced=self.motion.reduced();
        let modal=self.me_card.open;
        let pointer=if !reduced && r.contains(self.mouse.0,self.mouse.1) {Some(((self.mouse.0-r.x)/sc,(self.mouse.1-r.y)/sc))} else {None};
        for p in &pieces {
            let (w,h)=match p[0] as usize {1=>(320.0,320.0),2=>(210.0,210.0),3=>(440.0,110.0),4=>(300.0,220.0),5=>(170.0,85.0),6=>(380.0,44.0),7=>(78.0,78.0),8=>(250.0,26.0),11=>(150.0,150.0),_=>(84.0,84.0)};
            let hit=Rect::new(r.x+(p[1]-w*p[3]*0.5)*sc,r.y+(p[2]-h*p[3]*0.5)*sc,w*p[3]*sc,h*p[3]*sc).intersect(&r);
            if hit.w>0.0 && hit.h>0.0 {self.welcome_shapes.push(hit);}
        }
        let taps=std::mem::take(&mut self.welcome_taps).into_iter().map(|(x,y)|((x-r.x)/sc,(y-r.y)/sc)).collect();
        let env=crate::art::Env {w:r.w/sc,h:r.h/sc,pieces,pointer,taps,face:if t.mode==nus_render::Mode::Ink {"ink".into()} else {"paper".into()},paper:t.paper,ink,signal,dim:t.dim,tint:t.tint,scale:sc,..Default::default()};
        let (started,art)=self.welcome_art.get_or_insert_with(|| (crate::clock::now(),crate::art::Art::open("memphis")));
        if modal {*started=crate::clock::now();}
        let elapsed=crate::clock::since(started).as_secs_f32();
        let cmds=art.frame_at(env,if reduced || modal {3.0} else {elapsed});
        let commands=self.draw_art_cmds_scaled(scene,r,cmds,sc);
        self.welcome_art.as_mut().unwrap().1.recycle_commands(commands);
        if !reduced && !modal && (elapsed<3.0 || self.welcome_anim_until.is_some_and(|until|until>crate::clock::now())) {self.dirty=true;}
        self.welcome_hits.iter_mut().for_each(|hit| hit.bounds=hit.bounds.intersect(&r));
        self.welcome_hits.retain(|hit|hit.bounds.w>0.0 && hit.bounds.h>0.0);
        scene.layer(None);
        y+scroll-r.y
    }

    /// A click on the page. Returns true when consumed.
    pub(crate) fn welcome_click(&mut self, x: f32, y: f32) -> bool {
        // The welcome tab can remain open behind any other tab. Its last
        // painted hit boxes must never intercept that tab's pointer events.
        let visible = self.tabs.get(self.active).is_some_and(|tab| {
            std::iter::once(&tab.left).chain(tab.right.as_ref()).any(|pane| {
                matches!(pane, crate::app::Pane::Hints(p) if p.rect.contains(x, y))
            })
        });
        if !visible { return false; }
        let Some(hit) = self.welcome_hits.iter().find(|hit| hit.bounds.contains(x, y)) else {
            if !self.motion.reduced() && self.welcome_shapes.iter().any(|r|r.contains(x,y)) {
                self.welcome_taps.push((x,y));self.welcome_anim_until=Some(crate::clock::now()+std::time::Duration::from_millis(700));self.dirty=true;return true;
            }
            return false;
        };
        self.welcome_act(hit.act.clone());
        true
    }

    pub(crate) fn welcome_act(&mut self, act: Act) {
        use crate::settings::Hit;
        self.play_event("control.press");
        match act {
            Act::ImportSettings => {
                if let Some(previous) = self.previous_install.clone() {
                    if let Err(error) = self.import_settings(&previous.join("settings.json")) {
                        self.notice_problem("Could Not Import Settings", error.to_string());
                        return;
                    }
                    let _ = std::fs::remove_file("profile/previous-install");
                    self.previous_install = None;
                    self.notice(nus_render::text::icons::CHECK, "Settings Imported", "browsing data stays in the previous installation");
                    self.layout();
                }
            }
            Act::Palette(m) => self.open_palette(m),
            Act::NewTab => self.open_start_page(false),
            Act::Prompt => self.open_home(),
            Act::NewShell => {
                let p = self.behavior.default_profile;
                self.new_tab(p);
            }
            Act::Split => {
                // A shell with a page beside it, so the split shows.
                let p = self.behavior.default_profile;
                self.new_tab(p);
                if let Some(w) = self.new_web_pane("https://docs.rs/wgpu/latest/wgpu/") {
                    if let Some(tab) = self.tabs.get_mut(self.active) {
                        tab.right = Some(Pane::Web(w));
                    }
                    self.layout();
                }
            }
            Act::Preferences => self.open_settings(),
            Act::Look(tab) => self.open_settings_at(crate::settings::SEC_LOOK, Some(tab)),
            Act::Settings(k) => self.open_settings_at(k, None),
            Act::Reader => {
                self.open_url("https://en.wikipedia.org/wiki/Monterey_Bay_Aquarium", true);
                self.welcome_pending = Some((Act::Reader, crate::clock::now()));
            }
            Act::Hints => {
                self.run_in_shell("echo https://docs.rs/wgpu ./src/main.rs 9058fca1");
                self.welcome_pending = Some((Act::Hints, crate::clock::now()));
            }
            Act::Find => {
                self.run_in_shell("git log --oneline -8");
                self.welcome_pending = Some((Act::Find, crate::clock::now()));
            }
            Act::Demo(cmd) => self.run_in_shell(cmd),
            Act::Rules => self.apply_setting(Hit::OpenRules, 0.0),
            Act::DefaultBrowser => self.apply_setting(Hit::MakeDefault, 0.0),
            Act::LoginItem => {
                let on = !crate::little::login_item_registered();
                self.apply_setting(Hit::LoginItem(on), 0.0);
            }
            Act::NewWindow => self.new_window_request = true,
            Act::NewPrivateWindow => self.run(crate::app::Action::NewPrivateWindow),
            Act::Report(kind) => self.run(crate::app::Action::Report(kind)),
            Act::Me => self.open_me_card(),
            Act::Pins(act)=>self.pin_action(act),
            Act::EditPins=>{self.sidebar=true;self.sidebar_hover=true;self.sidebar_leave=None;self.side_page=crate::files::SidePage::Tabs;self.pins.editing=true;self.sidebar_rules.compact=false;self.sidebar_rules.width=self.sidebar_rules.width.max(248.0);self.layout();},
            Act::Lead(l) => {
                self.apply_setting(Hit::Lead(l), 0.0);
                match l {
                    crate::settings::Lead::Terminal => self.notice(nus_render::text::icons::TERMINAL, "Empty Prompt Starts A Shell", ""),
                    crate::settings::Lead::Browser => self.notice(nus_render::text::icons::GLOBE, "Empty Prompt Opens Recent Items", ""),
                }
            }
            Act::Rename => self.open_palette(PaletteMode::Rename),
            Act::RenameTab => self.open_palette(PaletteMode::RenameTab(self.active)),
            Act::Close => self.dismiss_hints(),
            Act::Bundle(id) => self.bundle_toggle(&id),
            Act::Scroll(_) => {}
            Act::Sidebar => {
                self.sidebar_hover = true;
                self.sidebar_leave = None;
                self.play_event("sidebar.reveal");
            }
        }
        self.save_prefs();
        self.dirty = true;
    }
}

impl App {
    /// Demos that need a moment: hints and find once the shell is back at
    /// a prompt, reader once the page has loaded.
    pub(crate) fn welcome_tick(&mut self) {
        let Some((act, since)) = self.welcome_pending.clone() else { return };
        if crate::clock::since(since).as_secs_f32() > 12.0 {
            self.welcome_pending = None;
            return;
        }
        match act {
            Act::Hints | Act::Find => {
                let ready = self.tabs.get_mut(self.active).map(|t| matches!(t.focused(), Pane::Term(p) if p.term.at_prompt() && p.running_since.is_none())).unwrap_or(false);
                if ready && crate::clock::since(since).as_millis() > 700 {
                    self.welcome_pending = None;
                    if act == Act::Hints {
                        self.term_hints_open();
                    } else {
                        self.term_search_open();
                    }
                }
            }
            Act::Reader => {
                let loaded = self.tabs.get(self.active).and_then(|t| match (&t.left, &t.right) {
                    (Pane::Web(w), _) | (_, Some(Pane::Web(w))) => Some(!w.tab.shared.borrow().loading && w.reader.is_none()),
                    _ => None,
                }).unwrap_or(false);
                if loaded && crate::clock::since(since).as_millis() > 900 {
                    self.welcome_pending = None;
                    self.toggle_reader();
                }
            }
            _ => self.welcome_pending = None,
        }
    }
}
