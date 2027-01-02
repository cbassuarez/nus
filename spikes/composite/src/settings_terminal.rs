//! Native Terminal settings. The inspector emits existing preference hits.
//! The terminal on the left is an isolated example, never a live pane.
use super::*;

#[path = "settings_terminal_display.rs"]
pub(crate) mod display;
#[path = "settings_terminal_fields.rs"]
mod fields;
#[path = "settings_terminal_prompt.rs"]
pub(crate) mod prompt;
#[path = "settings_terminal_trial.rs"]
mod trial;
use self::trial::TrialColors;
#[path = "settings_terminal_examples.rs"]
mod examples;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Group {
    #[default]
    Typing,
    Shells,
    Output,
    Access,
    History,
    Colors,
}
impl Group {
    const ALL: [Self; 6] = [
        Self::Typing,
        Self::Shells,
        Self::Output,
        Self::Access,
        Self::History,
        Self::Colors,
    ];
    fn title(self) -> &'static str {
        match self {
            Self::Typing => "Typing",
            Self::Shells => "Shells",
            Self::Output => "Output",
            Self::Access => "Clipboard & links",
            Self::History => "History & recovery",
            Self::Colors => "Colors & progress",
        }
    }
    fn short(self) -> &'static str {
        match self {
            Self::Access => "Clipboard",
            Self::History => "History",
            Self::Colors => "Colors",
            _ => self.title(),
        }
    }
    fn icon(self) -> (&'static str, &'static str) {
        match self {
            Self::Typing => icons::KEYBOARD,
            Self::Shells => icons::TERMINAL,
            Self::Output => icons::STACK,
            Self::Access => icons::COPY,
            Self::History => icons::HISTORY,
            Self::Colors => icons::PALETTE,
        }
    }
    fn scene(self) -> &'static str {
        match self {
            Self::Typing => "At the prompt",
            Self::Shells => "Open a terminal",
            Self::Output => "Read the output",
            Self::Access => "Copy, paste & follow",
            Self::History => "After a restart",
            Self::Colors => "Program output",
        }
    }
    pub(super) fn adjacent(self, forward: bool) -> Self {
        let n = Self::ALL.len();
        let index = Self::ALL
            .iter()
            .position(|g| *g == self)
            .unwrap_or_default();
        Self::ALL[(index + if forward { 1 } else { n - 1 }) % n]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Group(Group),
    Manage,
    Prompt(prompt::Action),
    Display(display::Action),
    Shell(Option<usize>),
    Ssh,
    Access(Clipboard),
    Restore(Restore),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Clipboard {
    #[default]
    Ready,
    Read,
    Write,
    Select,
    Middle,
    Link,
    Confirm,
    Cancel,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Restore {
    #[default]
    Quit,
    Lost,
    Idle,
    Again,
}

#[derive(Default)]
pub(crate) struct Workspace {
    group: Group,
    pub(crate) manage: bool,
    pub(super) scroll_to: Option<f32>,
    jump: Option<Hit>,
    highlight: Option<(Hit, std::time::Instant)>,
    pub(crate) prompt: prompt::State,
    display: display::State,
    shell: Option<usize>,
    ssh: bool,
    clipboard: Clipboard,
    clip: Option<&'static str>,
    restore: Restore,
    cell: (f32, f32, f32),
    screen: Option<Rect>,
    pub(crate) status: String,
}
impl Workspace {
    pub(super) fn states(&self, out: &mut Vec<(Hit, bool)>) {
        self.display.states(out);
        out.extend(Group::ALL.map(|g| (Hit::Terminal(Action::Group(g)), g == self.group)));
        out.extend(
            [Restore::Quit, Restore::Lost, Restore::Idle]
                .map(|r| (Hit::Terminal(Action::Restore(r)), r == self.restore)),
        );
    }
    pub(super) fn label(&self, action: Action) -> String {
        match action {
            Action::Group(g) => return format!("Terminal · {}", g.title()),
            Action::Manage => {
                if self.manage {
                    "Close shell manager"
                } else {
                    "Manage shells"
                }
            }
            Action::Prompt(a) => return a.label(),
            Action::Display(a) => return a.label(),
            Action::Shell(None) => "Preview default shell",
            Action::Shell(Some(_)) => "Preview next shell",
            Action::Ssh => "Preview SSH session",
            Action::Access(c) => match c {
                Clipboard::Ready => "Clear example",
                Clipboard::Read => "Request sample clipboard read",
                Clipboard::Write => "Request sample clipboard write",
                Clipboard::Select => "Select sample filename",
                Clipboard::Middle => "Try middle click",
                Clipboard::Link => "Try opening a sample link",
                Clipboard::Confirm => "Confirm sample link",
                Clipboard::Cancel => "Cancel sample link",
            },
            Action::Restore(r) => match r {
                Restore::Quit => "Simulate quitting with a running job",
                Restore::Lost => "Simulate losing the process",
                Restore::Idle => "Simulate an idle prompt",
                Restore::Again => "Simulate running again",
            },
        }
        .into()
    }
}

fn control_hit(c: &Control) -> Option<Hit> {
    match c {
        Control::Choice(a) | Control::Strip(a) => a.first().map(|i| i.1),
        Control::Pics(a) => a.first().map(|i| i.3),
        Control::Buttons(a) => a.first().map(|i| i.2),
        Control::Actions(a) => a.first().map(|i| i.3),
        Control::ShellList => Some(Hit::ShellAdd),
        _ => None,
    }
}
pub(super) fn search_title(c: &Control) -> Option<&'static str> {
    match control_hit(c)? {
        Hit::ShellAdd => Some("Manage shells"),
        h => fields::title_for(h),
    }
}
impl App {
    pub(super) fn terminal_changed(&mut self, hit: Hit) {
        if matches!(hit, Hit::Terminal(_)) {
            return;
        }
        self.display_changed(hit);
        let ws = &mut self.terminal_workspace;
        ws.prompt.changed(hit);
        match hit {
            Hit::DefaultProfile(_) | Hit::ShellHide(_) | Hit::ShellRescan | Hit::ShellRemove(_) => {
                ws.shell = None;
                ws.ssh = false;
            }
            Hit::SshIntegration(_) | Hit::Selvedge(_) => ws.ssh = true,
            Hit::CutOffMode(_) => ws.restore = Restore::Lost,
            Hit::KeepAlive(_) => ws.restore = Restore::Quit,
            Hit::Osc52(_) => ws.clipboard = Clipboard::Read,
            Hit::CopyOnSelect(_) => ws.clipboard = Clipboard::Select,
            Hit::MiddlePaste(_) => ws.clipboard = Clipboard::Middle,
            Hit::LinkClick(_) => ws.clipboard = Clipboard::Link,
            _ => {}
        }
        if hit == Hit::CopyOnSelect(true) {
            ws.clip = Some("mix-04.wav");
        }
    }
    pub(super) fn terminal_action(&mut self, action: Action) {
        self.dirty = true;
        if !matches!(action, Action::Prompt(_)) {
            self.terminal_workspace.prompt.blur();
        }
        let ws = &mut self.terminal_workspace;
        match action {
            Action::Group(group) => {
                ws.group = group;
                ws.jump = None;
                ws.scroll_to = None;
                self.settings_focus = None;
                self.glide_stop(crate::scrolling::Glider::Settings(0));
                if let Some(p) = self.settings_pane_mut() {
                    p.scroll = 0.;
                }
            }
            Action::Manage => {
                ws.manage = !ws.manage;
                ws.jump = Some(Hit::ShellAdd);
            }
            Action::Prompt(a) => self.prompt_trial_action(a),
            Action::Display(a) => self.display_trial_action(a),
            Action::Shell(i) => {
                ws.ssh = false;
                ws.shell = i;
            }
            Action::Ssh => ws.ssh = true,
            Action::Access(op) => {
                ws.clipboard = op;
                match op {
                    Clipboard::Select if self.behavior.copy_on_select => {
                        ws.clip = Some("mix-04.wav")
                    }
                    Clipboard::Write if self.behavior.osc52 != Osc52::Off => {
                        ws.clip = Some("render.wav")
                    }
                    _ => {}
                }
            }
            Action::Restore(r) => ws.restore = r,
        }
    }
    pub(crate) fn terminal_trial_wheel(
        &mut self,
        x: f32,
        y: f32,
        delta: winit::event::MouseScrollDelta,
    ) -> bool {
        self.settings_pane()
            .is_some_and(|p| p.section == SEC_TERMINAL && p.drill)
            && self.terminal_workspace.group == Group::Output
            && self
                .terminal_workspace
                .screen
                .is_some_and(|r| r.contains(x, y))
            && self.display_wheel(delta)
    }
    fn terminal_search(&mut self, p: &mut SettingsPane) {
        let Some((SEC_TERMINAL, tab, row)) = self.settings_target else {
            return;
        };
        self.settings_target = None;
        let rows = self.rows_for_at(SEC_TERMINAL, tab);
        let Some(hit) = rows.get(row).and_then(|(_, control)| control_hit(control)) else {
            return;
        };
        let reveal = fields::reveal(&self.behavior, hit);
        let Some(group) = fields::group_for(reveal) else {
            return;
        };
        let ws = &mut self.terminal_workspace;
        ws.group = group;
        ws.jump = Some(reveal);
        ws.highlight = Some((reveal, crate::clock::now()));
        ws.manage = reveal == Hit::ShellAdd;
        ws.ssh = matches!(reveal, Hit::SshIntegration(_) | Hit::Selvedge(_));
        if matches!(reveal, Hit::CutOffMode(_)) {
            ws.restore = Restore::Lost;
        }
        if matches!(reveal, Hit::FormatOnSave(_)) {
            ws.prompt.changed(reveal);
        }
        p.scroll = 0.;
        self.settings_highlight = Some((SEC_TERMINAL, tab, row, crate::clock::now()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn group_navigation_wraps_without_saving() {
        for g in Group::ALL {
            assert_eq!(g.adjacent(true).adjacent(false), g);
            assert!(!Hit::Terminal(Action::Group(g)).saves_setting());
        }
        for a in [
            Action::Ssh,
            Action::Manage,
            Action::Access(Clipboard::Write),
            Action::Restore(Restore::Again),
            Action::Prompt(prompt::Action::Run),
            Action::Display(display::Action::Request),
        ] {
            assert!(!Hit::Terminal(a).saves_setting())
        }
        assert!(Hit::Osc52(Osc52::Off).saves_setting());
    }
}
