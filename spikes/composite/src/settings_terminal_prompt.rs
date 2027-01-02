//! Typing practice lives in Settings. Only fixed sample commands supply
//! suggestions and results. Nothing here starts a shell or a language server.
use super::*;
use crate::app::KeyIn;
use crate::field::{self, Cursor};
use winit::event::ElementState;
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

const SAMPLES: &[(&str, &str)] = &[
    ("git status --short", " M  src/player.rs"),
    ("git stash list", "stash@{0}  ·  Rough mix"),
    ("git switch main", "Switched to branch main"),
    ("git diff --stat", "src/player.rs  |  4 +++-"),
    ("npm run build", "Built in 3.6 s"),
    ("npm run dev", "Local   http://localhost:4173"),
    ("ls -la", "mix/   src/   stems/"),
    ("pwd", "/Users/demo/studio"),
    ("echo hello", "hello"),
    ("cargo test", "8 passed, 0 failed"),
    ("cd src", "Directory changed to src"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Focus,
    Accept,
    Choices,
    Choice(usize),
    Typo,
    Run,
    Reset,
    Save,
    Back,
    Try,
}

impl Action {
    pub fn label(self) -> String {
        match self {
            Self::Focus => "Edit sample command. No commands execute.",
            Self::Accept => "Accept inline suggestion",
            Self::Choices => "Toggle sample completions",
            Self::Choice(i) => return format!("Insert sample completion {}", i + 1),
            Self::Typo => "Try an unclosed quote",
            Self::Run => "Insert the selected completion or preview a command",
            Self::Reset => "Restore the sample command",
            Self::Save => "Simulate saving the sample file",
            Self::Back => "Return to the sample prompt",
            Self::Try => "Try the typing example",
        }
        .into()
    }
    fn hit(self) -> Hit {
        Hit::Terminal(super::Action::Prompt(self))
    }
}

#[derive(Clone)]
pub struct State {
    draft: String,
    cursor: Cursor,
    focused: bool,
    quiet: bool,
    menu: Option<usize>,
    last: String,
    editor: bool,
    saved: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            draft: "git sta".into(),
            cursor: Cursor::default(),
            focused: false,
            quiet: false,
            menu: None,
            last: String::new(),
            editor: false,
            saved: false,
        }
    }
}

impl State {
    pub fn focused(&self) -> bool {
        self.focused && !self.editor
    }
    pub fn blur(&mut self) {
        self.focused = false;
        self.menu = None;
    }

    pub fn changed(&mut self, hit: Hit) {
        if matches!(hit, Hit::Terminal(_)) {
            return;
        }
        self.blur();
        self.quiet = false;
        self.editor = matches!(hit, Hit::FormatOnSave(_));
        self.saved = false;
        if hit == Hit::PromptLsp(PromptLsp::Menu) && !self.draft.is_empty() && self.has_options() {
            self.menu = Some(0);
        }
    }

    fn options(&self) -> impl Iterator<Item = &'static str> + '_ {
        SAMPLES
            .iter()
            .map(|p| p.0)
            .filter(|cmd| cmd.starts_with(&self.draft) && *cmd != self.draft)
            .take(3)
    }

    fn has_options(&self) -> bool {
        self.options().next().is_some()
    }

    fn at_end(&self) -> bool {
        self.cursor.range(&self.draft).is_none()
            && self.cursor.at(&self.draft) == self.draft.chars().count()
    }

    fn suggestion(&self, b: &Behavior) -> Option<&'static str> {
        if !b.shell_integration
            || !b.predict
            || self.quiet
            || self.menu.is_some()
            || self.draft.is_empty()
            || !self.at_end()
        {
            return None;
        }
        self.options().next()
    }

    fn replace(&mut self, value: &str) {
        self.draft = value.to_owned();
        self.cursor = Cursor::default();
        self.menu = None;
        self.quiet = true;
    }

    fn act(&mut self, action: Action, b: &Behavior) {
        self.focused = true;
        match action {
            Action::Try if self.editor => self.act(Action::Save, b),
            Action::Try if self.draft.is_empty() => self.act(Action::Reset, b),
            Action::Try if self.suggestion(b).is_some() => self.act(Action::Accept, b),
            Action::Try => self.act(Action::Run, b),
            Action::Focus => self.cursor = Cursor::default(),
            Action::Reset => {
                *self = Self {
                    focused: true,
                    ..Self::default()
                }
            }
            Action::Choices => {
                self.menu =
                    (b.shell_integration && self.menu.is_none() && self.has_options()).then_some(0);
                self.cursor = Cursor::default();
            }
            Action::Choice(i) => {
                let candidate = self.options().nth(i);
                if let Some(cmd) = candidate {
                    self.replace(cmd)
                }
            }
            Action::Accept => {
                if let Some(cmd) = self.suggestion(b) {
                    self.replace(cmd)
                }
            }
            Action::Typo => self.replace("echo \"track"),
            Action::Run => {
                if let Some(i) = self.menu {
                    self.act(Action::Choice(i), b)
                } else if !self.draft.is_empty() {
                    self.last = std::mem::take(&mut self.draft);
                    self.cursor = Cursor::default();
                    self.quiet = false;
                }
            }
            Action::Save | Action::Back => {
                self.blur();
                self.editor = action != Action::Back;
                self.saved = action == Action::Save;
            }
        }
    }

    fn key(&mut self, ev: &KeyIn, mods: ModifiersState, b: &Behavior) -> bool {
        if !self.focused() || ev.state != ElementState::Pressed {
            return false;
        }
        let ctrl_f = mods == ModifiersState::CONTROL
            && (ev.physical_key == PhysicalKey::Code(KeyCode::KeyF)
                || matches!(&ev.logical_key, Key::Character(k) if k.eq_ignore_ascii_case("f")));
        if ctrl_f && self.suggestion(b).is_some() {
            self.act(Action::Accept, b);
            return true;
        }
        match ev.logical_key {
            Key::Named(NamedKey::Escape) => {
                if self.menu.is_none() && self.suggestion(b).is_none() {
                    self.blur()
                }
                self.menu = None;
                self.quiet = true;
            }
            Key::Named(NamedKey::Tab) => {
                if !mods.is_empty() || !b.shell_integration || !self.has_options() {
                    self.blur();
                    return false;
                }
                if !ev.repeat {
                    self.act(
                        if self.menu.is_some() {
                            Action::Run
                        } else {
                            Action::Choices
                        },
                        b,
                    )
                }
            }
            Key::Named(NamedKey::Enter) if mods.is_empty() => {
                // Holding Return after insertion must not also submit the draft.
                if !ev.repeat {
                    self.act(Action::Run, b)
                }
            }
            Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown) if self.menu.is_some() => {
                let down = matches!(ev.logical_key, Key::Named(NamedKey::ArrowDown));
                let n = self.options().count().max(1);
                self.menu = self.menu.map(|i| (i + if down { 1 } else { n - 1 }) % n);
            }
            Key::Named(NamedKey::ArrowRight)
                if (mods.is_empty() || mods == ModifiersState::ALT)
                    && self.suggestion(b).is_some() =>
            {
                let full = self.suggestion(b).unwrap();
                let end = if mods.alt_key() {
                    crate::prompt_code::next_token_end(full, self.draft.len())
                } else {
                    full.len()
                };
                self.replace(&full[..end]);
            }
            _ => {
                // Whitelist editing keys. field::edit_at also supports cut, copy
                // and paste, which must never reach the system clipboard here.
                if let Key::Character(k) = &ev.logical_key {
                    if field::command(mods) && !k.eq_ignore_ascii_case("a") {
                        return false;
                    }
                }
                let took = field::edit_at(&mut self.draft, &mut self.cursor, ev, mods, 80);
                if !took.taken() {
                    return false;
                }
                self.quiet = false;
                self.menu = (b.shell_integration
                    && b.prompt_lsp == PromptLsp::Menu
                    && took.changed()
                    && !self.draft.is_empty()
                    && self.at_end()
                    && self.has_options())
                .then_some(0);
            }
        }
        true
    }
}

impl App {
    pub(crate) fn terminal_prompt_key(&mut self, ev: &KeyIn) -> bool {
        if !self
            .settings_pane()
            .is_some_and(|p| p.section == SEC_TERMINAL && p.drill)
            || self.terminal_workspace.group != Group::Typing
        {
            return false;
        }
        let handled = self
            .terminal_workspace
            .prompt
            .key(ev, self.mods, &self.behavior);
        if ev.state == ElementState::Pressed && !self.terminal_workspace.prompt.focused() {
            // Leave the next Tab / Shift-Tab adjacent to the sample.
            self.settings_focus = self
                .settings_hits
                .iter()
                .position(|(_, h)| *h == Action::Focus.hit());
        }
        if handled {
            if matches!(
                ev.logical_key,
                Key::Named(NamedKey::Escape | NamedKey::Enter | NamedKey::Tab)
            ) {
                self.page_menu_keys.insert(ev.physical_key);
            }
            self.dirty = true;
        }
        handled
    }

    pub(super) fn prompt_trial_action(&mut self, a: Action) {
        self.terminal_workspace.prompt.act(a, &self.behavior);
        self.settings_focus = None;
        self.dirty = true;
    }
}

impl App {
    fn trial_command(
        &mut self,
        scene: &mut Scene,
        body: Rect,
        row: usize,
        col: usize,
        text: &str,
        colors: &TrialColors,
    ) {
        use crate::predict::Tok;
        use unicode_width::UnicodeWidthStr;
        if !self.behavior.shell_integration || !self.behavior.highlight {
            self.trial_text(scene, body, row, col, text, colors.fg);
            return;
        }
        // Run the terminal's own tokenizer. In particular, flags, quoted
        // strings and command boundaries must match a real prompt.
        let mut start = 0;
        for (i, n, tok) in crate::syntax::command_line("bash", text) {
            let end = field::byte_at(text, i + n);
            let a = field::byte_at(text, i).max(start);
            if a > start {
                self.trial_text(
                    scene,
                    body,
                    row,
                    col + text[..start].width(),
                    &text[start..a],
                    colors.fg,
                );
            }
            if end > a {
                let color = match tok {
                    Tok::Command => colors.green,
                    Tok::Flag | Tok::Op => colors.yellow,
                    Tok::Num | Tok::Str => colors.cyan,
                    Tok::Path | Tok::Plain => colors.fg,
                };
                self.trial_text(
                    scene,
                    body,
                    row,
                    col + text[..a].width(),
                    &text[a..end],
                    color,
                );
                start = end;
            }
        }
        if start < text.len() {
            self.trial_text(
                scene,
                body,
                row,
                col + text[..start].width(),
                &text[start..],
                colors.fg,
            );
        }
    }

    pub(super) fn draw_prompt_trial(&mut self, scene: &mut Scene, area: Rect) -> String {
        use unicode_width::UnicodeWidthStr;
        let p = self.terminal_workspace.prompt.clone();
        let c = self.trial_colors();
        if p.editor {
            let body = self.trial_window(scene, area, "mix.json · Editor sample", 4);
            let formatted = p.saved && self.behavior.format_on_save;
            if formatted {
                for (row, line) in ["{", "  \"take\": 4,", "  \"gain\": 0.8", "}"]
                    .into_iter()
                    .enumerate()
                {
                    self.trial_text(
                        scene,
                        body,
                        row,
                        0,
                        line,
                        if matches!(row, 1 | 2) { c.cyan } else { c.fg },
                    );
                }
            } else {
                self.trial_text(scene, body, 0, 0, "{ \"take\":4, \"gain\":0.8 }", c.fg);
            }
            let note = if formatted {
                "Formatted the sample. No file was written."
            } else if p.saved {
                "Formatting is off. The sample stays unchanged."
            } else {
                "Save the sample to try a JSON formatter."
            };
            self.trial_buttons(
                scene,
                area,
                body,
                &[
                    ("Save sample", Action::Save.hit(), p.saved),
                    ("Back to prompt", Action::Back.hit(), false),
                ],
                note,
            );
            return note.into();
        }

        let compact = area.h < self.px(300.) || area.w < self.px(380.);
        let rows: usize = if compact {
            4
        } else if area.h < self.px(400.) {
            6
        } else {
            9
        };
        let body = self.trial_window(scene, area, "zsh · Sample", rows);
        let cell = self.trial_cell(body, 0, 0);
        let cols = (body.w / cell.w.max(1.)) as usize;
        let integrated = self.behavior.shell_integration;
        let diagnostics = integrated && self.behavior.prompt_lsp != PromptLsp::Off;
        let typo =
            diagnostics && p.draft.starts_with("echo \"track") && p.draft.matches('"').count() == 1;
        let options = p.options().collect::<Vec<_>>();
        let menu = if p.menu.is_some() && integrated {
            options.as_slice()
        } else {
            &[]
        };
        let reserve = 1 + menu.len() + usize::from(typo);
        let prefix = if cols >= 40 { "~/studio  $ " } else { "$ " };
        let col = prefix.len();
        let mut row = 0;
        let mut log = Vec::new();
        if !p.last.is_empty() {
            let out = SAMPLES
                .iter()
                .find(|(cmd, _)| *cmd == p.last)
                .map(|x| x.1)
                .unwrap_or(match p.last.as_str() {
                    "ls" => "mix/   src/   stems/",
                    "git status" => " M  src/player.rs",
                    _ => "Example only · nothing ran",
                });
            log.push((p.last.as_str(), out));
        }
        if rows >= reserve + 2 * (1 + log.len()) {
            log.push(("ls stems/", "bells.wav  piano.wav  room.wav"))
        }
        if rows >= reserve + 2 * (1 + log.len()) {
            log.push(("git branch --show-current", "main"))
        }
        let gap = rows >= reserve + log.len() * 3;
        for (cmd, out) in log.into_iter().rev() {
            if row + 2 + reserve > rows {
                break;
            }
            let mark = if integrated && self.behavior.blocks {
                "• "
            } else {
                "  "
            };
            self.trial_text(scene, body, row, 0, mark, c.green);
            self.trial_text(scene, body, row, 2, prefix, c.cyan);
            self.trial_command(scene, body, row, 2 + col, cmd, &c);
            self.trial_text(scene, body, row + 1, 2, out, c.fg);
            row += 2 + usize::from(gap);
        }

        let line = self.trial_cell(body, row, 0);
        let target = Rect::new(body.x, line.y, body.w, line.h).intersect(&body);
        self.settings_hits.push((target, Action::Focus.hit()));
        let hot = target.contains(self.mouse.0, self.mouse.1);
        if p.focused() || hot {
            scene.rect(target, fade(c.cyan, 0.09));
        }
        self.trial_text(scene, body, row, 0, prefix, c.cyan);
        let before = field::byte_at(&p.draft, p.cursor.at(&p.draft));
        let mut first = 0;
        while first < before && p.draft[first..before].width() + col + 2 > cols {
            first += p.draft[first..].chars().next().unwrap().len_utf8();
        }
        let caret = col + p.draft[first..before].width();
        if p.focused() {
            if let Some((a, b)) = p.cursor.range(&p.draft) {
                let start = col + p.draft[first..field::byte_at(&p.draft, a).max(first)].width();
                let end = col + p.draft[first..field::byte_at(&p.draft, b).max(first)].width();
                let left = self.trial_cell(body, row, start);
                scene.rect(
                    Rect::new(left.x, left.y, cell.w * (end - start) as f32, cell.h)
                        .intersect(&body),
                    fade(c.cyan, 0.3),
                );
            }
        }
        self.trial_command(scene, body, row, col, &p.draft[first..], &c);
        let suggestion = p.suggestion(&self.behavior);
        if let Some(full) = suggestion {
            self.trial_text(scene, body, row, caret, &full[p.draft.len()..], c.dim)
        }
        let pos = self.trial_cell(body, row, caret);
        let bar = self.px(if p.focused() { 2.5 } else { 1.5 });
        scene.rect(
            Rect::new(pos.x, pos.bottom() - bar, pos.w, bar).intersect(&body),
            c.yellow,
        );
        if typo {
            self.trial_text(
                scene,
                body,
                row + 1,
                col.min(7),
                "Unclosed double quote",
                c.yellow,
            );
        }
        for (i, option) in menu.iter().enumerate() {
            let area = self.trial_cell(body, row + 1 + i, col);
            let rect =
                Rect::new(area.x, area.y, (body.right() - area.x).max(0.), area.h).intersect(&body);
            let selected = p.menu == Some(i);
            if selected {
                scene.rect(rect, c.cyan)
            } else if rect.contains(self.mouse.0, self.mouse.1) {
                scene.rect(rect, fade(c.cyan, 0.14))
            }
            self.trial_text(
                scene,
                body,
                row + 1 + i,
                col + 1,
                option,
                if selected { c.bg } else { c.fg },
            );
            self.settings_hits.push((rect, Action::Choice(i).hit()));
        }
        let mut buttons = Vec::new();
        if suggestion.is_some() {
            buttons.push(("Accept →", Action::Accept.hit(), false))
        }
        if integrated && !options.is_empty() {
            buttons.push(("Choices", Action::Choices.hit(), !menu.is_empty()))
        }
        if !p.draft.is_empty() || !menu.is_empty() {
            buttons.push((
                if menu.is_empty() {
                    "Run sample"
                } else {
                    "Insert"
                },
                Action::Run.hit(),
                false,
            ))
        }
        if diagnostics && !typo && (!compact || buttons.len() < 2) {
            buttons.push(("Try a typo", Action::Typo.hit(), false))
        }
        if !compact || buttons.len() < 3 {
            buttons.push(("New draft", Action::Reset.hit(), false))
        }
        let note = if !menu.is_empty() {
            if !p.focused() {
                "Click a completion to insert it, or click the prompt to type."
            } else if compact {
                "↑ ↓ choose. Return inserts."
            } else {
                "↑ and ↓ choose. Return inserts the selected text. Press Return again to preview it."
            }
        } else if !integrated {
            "Integration off. Only plain text is available."
        } else if typo {
            "Close the quote to clear the example. Real diagnostics require a language server."
        } else if p.quiet && p.at_end() && !options.is_empty() {
            "Draft kept. Tab reopens choices."
        } else if !p.focused() {
            "Click the last line to type. Nothing runs."
        } else if compact {
            "Tab for choices · Esc to leave"
        } else if suggestion.is_some() {
            "→ or Ctrl+F accepts. Alt/Option+→ takes one word. Tab lists choices."
        } else {
            "Return previews the draft. Escape exits the sample."
        };
        self.trial_buttons(scene, area, body, &buttons, note);
        let mut status = if !menu.is_empty() {
            format!(
                "{} completions. {}. ",
                menu.len(),
                menu.get(p.menu.unwrap_or(0)).unwrap_or(&"")
            )
        } else if suggestion.is_some() {
            "Inline suggestion available. ".to_owned()
        } else if !p.last.is_empty() {
            "Sample command previewed. ".to_owned()
        } else {
            String::new()
        };
        status.push_str(note);
        status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::NativeKeyCode;

    fn event(key: Key) -> KeyIn {
        KeyIn {
            physical_key: PhysicalKey::Unidentified(NativeKeyCode::Unidentified),
            logical_key: key,
            text: None,
            state: ElementState::Pressed,
            repeat: false,
        }
    }
    fn press(p: &mut State, key: NamedKey, b: &Behavior) -> bool {
        p.key(&event(Key::Named(key)), ModifiersState::empty(), b)
    }

    #[test]
    fn completion_and_preview_are_two_different_returns() {
        let b = Behavior::default();
        let mut p = State::default();
        assert!(!press(&mut p, NamedKey::Tab, &b));
        p.act(Action::Focus, &b);
        assert!(press(&mut p, NamedKey::Tab, &b));
        assert_eq!(p.menu, Some(0));
        assert!(press(&mut p, NamedKey::ArrowUp, &b));
        assert_eq!(p.menu, Some(1));
        assert!(press(&mut p, NamedKey::ArrowDown, &b));
        assert_eq!(p.menu, Some(0));
        assert!(press(&mut p, NamedKey::ArrowDown, &b));
        assert!(press(&mut p, NamedKey::Enter, &b));
        assert_eq!(p.draft, "git stash list");
        assert!(p.last.is_empty());
        let mut repeat = event(Key::Named(NamedKey::Enter));
        repeat.repeat = true;
        assert!(p.key(&repeat, ModifiersState::empty(), &b));
        assert!(p.last.is_empty());
        assert!(press(&mut p, NamedKey::Enter, &b));
        assert_eq!(p.last, "git stash list");
        assert!(p.draft.is_empty());
    }

    #[test]
    fn escape_preserves_the_draft_and_tab_can_restore_the_menu() {
        let b = Behavior::default();
        let mut p = State::default();
        p.act(Action::Choices, &b);
        assert!(press(&mut p, NamedKey::Escape, &b));
        assert_eq!(p.draft, "git sta");
        assert_eq!(p.suggestion(&b), None);
        assert_eq!(p.menu, None);
        assert!(press(&mut p, NamedKey::Tab, &b));
        assert_eq!(p.menu, Some(0));
        assert!(!p.key(&event(Key::Named(NamedKey::Tab)), ModifiersState::SHIFT, &b));
        assert!(!p.focused());
    }
    #[test]
    fn menu_mode_and_keyboard_chords_are_confined_to_the_sample() {
        let mut b = Behavior {
            prompt_lsp: PromptLsp::Menu,
            ..Default::default()
        };
        let mut p = State::default();
        p.act(Action::Focus, &b);
        let text = event(Key::Character("t".into()));
        assert!(p.key(&text, ModifiersState::empty(), &b));
        assert_eq!(p.menu, Some(0));
        p.changed(Hit::PromptLsp(PromptLsp::Off));
        b.prompt_lsp = PromptLsp::Off;
        assert!(!p.focused() && p.menu.is_none());
        p.act(Action::Focus, &b);
        let cmd = if cfg!(target_os = "macos") {
            ModifiersState::SUPER
        } else {
            ModifiersState::CONTROL
        };
        for k in ["c", "x", "v"] {
            assert!(!p.key(&event(Key::Character(k.into())), cmd, &b));
            assert_eq!(p.draft, "git stat");
        }
        assert!(p.key(&event(Key::Character("a".into())), cmd, &b));
        assert!(p.key(
            &event(Key::Character("l".into())),
            ModifiersState::empty(),
            &b
        ));
        assert_eq!(p.draft, "l");
        assert!(p.menu.is_none());
    }
    #[test]
    fn draft_has_local_editing_and_respects_assistance_gates() {
        let mut b = Behavior::default();
        let mut p = State::default();
        p.act(Action::Focus, &b);
        assert!(p.key(
            &event(Key::Named(NamedKey::ArrowRight)),
            ModifiersState::ALT,
            &b
        ));
        assert_eq!(p.draft, "git status");
        p.act(Action::Reset, &b);
        assert!(p.key(
            &event(Key::Character("f".into())),
            ModifiersState::CONTROL,
            &b
        ));
        assert_eq!(p.draft, "git status --short");
        p.act(Action::Reset, &b);
        b.predict = false;
        assert!(press(&mut p, NamedKey::ArrowRight, &b));
        assert_eq!(p.draft, "git sta");
        b.prompt_lsp = PromptLsp::Off;
        assert!(press(&mut p, NamedKey::Tab, &b));
        p.changed(Hit::ShellInt(false));
        b.shell_integration = false;
        b.predict = true;
        p.act(Action::Focus, &b);
        assert_eq!(p.menu, None);
        assert_eq!(p.suggestion(&b), None);
        assert!(press(&mut p, NamedKey::Space, &b));
        assert!(p.key(
            &event(Key::Character("é".into())),
            ModifiersState::empty(),
            &b
        ));
        assert_eq!(p.draft, "git sta é");
        assert!(!press(&mut p, NamedKey::Tab, &b));
    }
    #[test]
    fn editor_sample_is_transient_and_keeps_the_draft() {
        let b = Behavior::default();
        let mut p = State::default();
        p.act(Action::Focus, &b);
        p.changed(Hit::FormatOnSave(true));
        assert!(p.editor && !p.focused() && !p.saved);
        p.act(Action::Save, &b);
        assert!(p.saved);
        p.act(Action::Back, &b);
        assert_eq!(p.draft, "git sta");
        assert!(!p.editor);
        for a in [Action::Focus, Action::Choices, Action::Run, Action::Save] {
            assert!(!a.hit().saves_setting());
        }
    }
}
