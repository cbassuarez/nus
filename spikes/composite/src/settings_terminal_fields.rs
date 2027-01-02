//! Native Terminal inspector. Keep the values and checked states from the
//! settings catalog so search, accessibility and the inspector agree.
use super::*;
use crate::shells::{self, Line};

type Options = Vec<(String, Hit, bool)>;

/// A row's position in the workspace is independent of the search index.
fn placement(hit: Hit) -> Option<(Group, u8, &'static str)> {
    use Group::*;
    Some(match hit {
        Hit::ShellInt(_) => (Typing, 0, "Shell integration"),
        Hit::Highlight(_) => (Typing, 1, "Syntax highlighting"),
        Hit::Predict(_) => (Typing, 2, "Inline suggestions"),
        Hit::PromptLsp(_) => (Typing, 3, "Completions & diagnostics"),
        Hit::LspTool(_) => (Typing, 4, "Language servers"),
        Hit::FormatOnSave(_) => (Typing, 5, "Format files on save"),
        Hit::ShellOpen(_)
        | Hit::DefaultProfile(_)
        | Hit::ShellHide(_)
        | Hit::ShellRemove(_)
        | Hit::ShellGet(_)
        | Hit::ShellAdd
        | Hit::ShellEdit
        | Hit::ShellRescan => (Shells, 0, "Default shell"),
        Hit::SshIntegration(_) => (Shells, 1, "Bring integration over SSH"),
        Hit::Selvedge(_) => (Shells, 2, "Label remote panes"),
        Hit::Blocks(_) => (Output, 0, "Command lamps"),
        Hit::FoldOver(_) => (Output, 1, "Fold long output"),
        Hit::ScrollEasing(_) => (Output, 2, "Scroll animation"),
        Hit::WheelLines(_) => (Output, 3, "Lines per wheel tick"),
        Hit::Scrollback(_) => (Output, 4, "Scrollback lines"),
        Hit::CopyOnSelect(_) => (Access, 0, "Copy on selection"),
        Hit::MiddlePaste(_) => (Access, 1, "Paste on middle click"),
        Hit::Osc52(_) => (Access, 2, "Program clipboard access"),
        Hit::LinkClick(_) => (Access, 3, "Clicking a link"),
        Hit::Journal(_) => (History, 0, "Command journal"),
        Hit::JournalKeep(_) => (History, 1, "Keep journal entries"),
        Hit::Replay(_) => (History, 2, "Replay recording"),
        Hit::KeepAlive(_) => (History, 3, "Keep running jobs alive"),
        Hit::CutOffMode(_) => (History, 4, "If a job was interrupted"),
        Hit::Grade(_) => (Colors, 0, "Minimum contrast"),
        Hit::Truecolour(_) => (Colors, 1, "Truecolor"),
        Hit::ShellColours(_) => (Colors, 2, "Shell color requests"),
        Hit::ProgressSidebar(_) => (Colors, 3, "Show progress in sidebar"),
        Hit::ProgressTaskbar(_) => (Colors, 4, "Show progress in taskbar"),
        Hit::ApplyBlueprint => (Colors, 5, "Blueprint preset"),
        _ => return None,
    })
}

pub(super) fn group_for(hit: Hit) -> Option<Group> {
    placement(hit).map(|p| p.0)
}

pub(super) fn title_for(hit: Hit) -> Option<&'static str> {
    placement(hit).map(|p| p.2)
}

/// A search for a paused feature takes the user to its controlling choice.
/// This does not change any preferences.
pub(super) fn reveal(b: &Behavior, hit: Hit) -> Hit {
    match hit {
        Hit::Highlight(_)
        | Hit::Predict(_)
        | Hit::PromptLsp(_)
        | Hit::LspTool(_)
        | Hit::SshIntegration(_)
        | Hit::Blocks(_)
        | Hit::FoldOver(_)
            if !b.shell_integration =>
        {
            Hit::ShellInt(true)
        }
        Hit::LspTool(_) if b.prompt_lsp == PromptLsp::Off => Hit::PromptLsp(PromptLsp::Quiet),
        Hit::JournalKeep(_) if !b.journal => Hit::Journal(true),
        Hit::DefaultProfile(_)
        | Hit::ShellHide(_)
        | Hit::ShellRemove(_)
        | Hit::ShellOpen(_)
        | Hit::ShellGet(_)
        | Hit::ShellRescan
        | Hit::ShellEdit => Hit::ShellAdd,
        _ => hit,
    }
}

fn note(b: &Behavior, hit: Hit) -> &'static str {
    match hit {
        Hit::ShellInt(_) if !b.shell_integration => "Turn on integration for suggestions, highlighting and command blocks. Your choices are kept.",
        Hit::ShellInt(_) => "Track folders, commands and exit status in new shells.",
        Hit::Highlight(_) => "Color commands, arguments and flags.",
        Hit::Predict(_) => "Suggest the rest of a command from history, Git or a language server.",
        Hit::PromptLsp(_) if b.prompt_lsp == PromptLsp::Off => "Language tools are off. Tab still offers history and Git choices.",
        Hit::PromptLsp(_) => "Quiet underlines problems. Menu also lists completions as you type. Both need a matching server.",
        Hit::LspTool(_) => "Manage servers for this profile. Changes take effect immediately.",
        Hit::FormatOnSave(_) => "Format in the editor when a formatter is available.",
        Hit::ShellAdd => "Used for new terminals. Start / New Tab decides when to open one.",
        Hit::SshIntegration(_) => "New SSH sessions copy Bash and Zsh hooks to ~/.cache/nus on the remote machine.",
        Hit::Selvedge(_) => "Mark remote panes with the host and folder. Guarded hosts get a warning.",
        Hit::Blocks(_) => "Click a command’s lamp to fold its output.",
        Hit::FoldOver(_) => "Collapse completed blocks longer than this, even with lamps off.",
        Hit::ScrollEasing(_) => "Ease wheel ticks and page jumps. Reduced motion skips animation.",
        Hit::WheelLines(_) => "Trackpads follow your fingers.",
        Hit::Scrollback(_) => "Lines retained above a new terminal. Existing panes keep their limit.",
        Hit::CopyOnSelect(_) => "Copy text when you finish selecting it.",
        Hit::MiddlePaste(_) => "Paste with the middle mouse button.",
        Hit::Osc52(_) if b.osc52 == Osc52::ReadWrite => "Programs, including remote ones, can read sensitive clipboard contents through OSC 52.",
        Hit::Osc52(_) => "OSC 52 controls access by programs, including remote ones. Manual copy and paste are separate.",
        Hit::LinkClick(_) => "Ask confirms first. Hints only ignores plain clicks. Keyboard hints always work.",
        Hit::Journal(_) if !b.journal => "New commands stay out of the journal. Previous entries remain. Replay has its own setting.",
        Hit::Journal(_) => "Save command text, folder, time, duration and exit status locally. Arguments can contain secrets.",
        Hit::JournalKeep(_) => "Limit the age of saved command records.",
        Hit::Replay(_) if b.replay == ReplayKeep::Off => "No new recordings. Existing recordings remain available.",
        Hit::Replay(_) => "Record output and nearby page snapshots at command checkpoints. Size limits may expire recordings sooner.",
        Hit::KeepAlive(_) if nus_pty::hold::holder_exe().is_none() => "The nus-hold helper is missing. Running jobs cannot survive quitting.",
        Hit::KeepAlive(_) if b.keep_alive == KeepAlive::Off => "New shells stop on quit. Existing terminals keep their original setting.",
        Hit::KeepAlive(_) => "New shells can reconnect after quitting. Idle prompts are released.",
        Hit::CutOffMode(_) if b.cutoff == CutOff::RunAgain => "If the process is gone, NUS runs the command again without asking. This can repeat changes.",
        Hit::CutOffMode(_) => "Applies when the original process is gone. Offer waits for you.",
        Hit::Grade(_) if b.grade == Grade::Off => "Keep the program’s original contrast, even for faint text.",
        Hit::Grade(_) => "Lift text below the chosen ratio. 4.5:1 is AA and 7:1 is AAA for normal text.",
        Hit::Truecolour(_) => "Map program colors to the nearest of the theme’s sixteen before adjusting contrast.",
        Hit::ShellColours(_) => "OSC 10/11 changes the pane. Choose whether to extend it to the whole window.",
        Hit::ProgressSidebar(_) => "Programs that report progress still show it in the pane.",
        Hit::ProgressTaskbar(_) => "Show reported progress on the Windows taskbar button.",
        Hit::ApplyBlueprint => "Changes the whole look, including Terminal and Notes typography, shell tint and cursor. Enables highlighting and lamps.",
        _ => "",
    }
}

fn button_text(name: &str, hit: Hit) -> String {
    match hit {
        Hit::Osc52(Osc52::ReadWrite) => "Read & write".into(),
        Hit::Osc52(Osc52::Write) => "Write only".into(),
        Hit::Truecolour(Truecolour::Snapped) => "Theme’s 16".into(),
        Hit::Grade(Grade::Off) => "Original".into(),
        Hit::Grade(g) => format!("{}:1", g.ratio()),
        Hit::CutOffMode(CutOff::Chip) => "Offer".into(),
        Hit::FoldOver(0) => "Never".into(),
        Hit::WheelLines(n) => n.to_string(),
        Hit::Scrollback(n) => format!("{}k", n / 1000),
        Hit::Replay(ReplayKeep::Days7) => "7 days".into(),
        Hit::Journal(on) => if on { "On" } else { "Off" }.into(),
        Hit::ApplyBlueprint => "Apply Blueprint".into(),
        Hit::LspTool(_) => name.to_owned(),
        _ => {
            let mut s = name.to_ascii_lowercase();
            if let Some(c) = s.get_mut(..1) {
                c.make_ascii_uppercase();
            }
            s
        }
    }
}

struct Row {
    hit: Hit,
    rank: u8,
    title: &'static str,
    options: Options,
    action: bool,
}

fn row(group: Group, b: &Behavior, control: Control) -> Option<Row> {
    let action = matches!(control, Control::Buttons(_) | Control::ShellList);
    let options: Options = match control {
        Control::Choice(items) => items,
        Control::Pics(items) => items.into_iter().map(|(n, _, _, h, v)| (n, h, v)).collect(),
        Control::Buttons(items) => items.into_iter().map(|(n, _, h)| (n, h, false)).collect(),
        // The list combines the default and the rest of the profiles.
        Control::ShellList => vec![("Manage shells".into(), Hit::Terminal(Action::Manage), false)],
        _ => return None,
    };
    let hit = match options.first()?.1 {
        Hit::Terminal(Action::Manage) => Hit::ShellAdd,
        h => h,
    };
    let (tab, rank, title) = placement(hit)?;
    if group != tab || reveal(b, hit) != hit {
        return None;
    }
    let mut options: Options = options
        .into_iter()
        .map(|(n, h, v)| (button_text(&n, h), h, v))
        .collect();
    if options
        .iter()
        .any(|(_, h, _)| matches!(h, Hit::PromptLsp(_) | Hit::Replay(_)))
    {
        options.sort_by_key(|(_, h, _)| match h {
            Hit::PromptLsp(PromptLsp::Off) | Hit::Replay(ReplayKeep::Off) => 0,
            Hit::PromptLsp(PromptLsp::Quiet) | Hit::Replay(ReplayKeep::Day1) => 1,
            _ => 2,
        });
    }
    Some(Row {
        hit,
        rank,
        title,
        options,
        action,
    })
}

impl App {
    pub(in crate::settings) fn draw_terminal_fields(
        &mut self,
        scene: &mut Scene,
        content: Rect,
        scroll: f32,
    ) -> f32 {
        let group = self.terminal_workspace.group;
        let mut rows: Vec<_> = self
            .rows_for(SEC_TERMINAL)
            .into_iter()
            .filter_map(|(_, c)| row(group, &self.behavior, c))
            .collect();
        rows.sort_by_key(|r| r.rank);
        let jump = self.terminal_workspace.jump.take().and_then(placement);
        let title = match group {
            Group::Typing => "Compose a command",
            Group::Shells => "Choose a shell",
            Group::Output => "Blocks & scrolling",
            Group::Access => "Clipboard & links",
            Group::History => "What survives?",
            Group::Colors => "Colors & progress",
        };
        let mut r = Rect::new(
            content.x,
            content.y - scroll,
            (content.w - self.px(6.)).max(1.),
            self.px(48.),
        );
        let ink = self.theme.ink;
        self.start_word(scene, r, self.start_title(24.), title, 0.);
        r.y += r.h;
        for (index, mut f) in rows.into_iter().enumerate() {
            let section = match f.hit {
                Hit::FormatOnSave(_) => Some("Editor"),
                Hit::KeepAlive(_) => Some("On restart"),
                Hit::ScrollEasing(_) if self.behavior.shell_integration => Some("Scrolling"),
                Hit::SshIntegration(_) => Some("Remote machines"),
                Hit::Selvedge(_) if !self.behavior.shell_integration => Some("Remote machines"),
                Hit::ApplyBlueprint => Some("Appearance"),
                _ => None,
            };
            if let Some(section) = section {
                r.h = self.px(43.);
                self.start_word(scene, r, self.start_title(20.), section, 0.);
                r.y += r.h;
            }
            let y0 = r.y;
            scene.hline(r.x, r.y, r.w, self.px(1.), fade(ink, 0.18));
            r.y += self.px(6.);
            if f.hit == Hit::ShellAdd {
                let name = self
                    .profiles
                    .get(self.behavior.default_profile)
                    .map(|p| p.name.as_str())
                    .unwrap_or("Login");
                let action = if self.terminal_workspace.manage {
                    "Close"
                } else {
                    "Manage"
                };
                f.options[0].0 = format!("{action}  ·  {name}");
            }
            self.terminal_strip(scene, &mut r, f.title, &f.options, f.action);
            self.terminal_note(scene, &mut r, note(&self.behavior, f.hit));
            if let Some((_, at)) = self
                .terminal_workspace
                .highlight
                .filter(|(h, _)| placement(*h) == placement(f.hit))
            {
                let alpha = 1. - crate::clock::since(at).as_secs_f32() / 1.15;
                if alpha > 0. {
                    scene.rect(Rect::new(r.x, y0, r.w, r.y - y0), fade(ink, 0.12 * alpha));
                    self.dirty = true;
                }
            }
            if f.hit == Hit::ShellAdd && self.terminal_workspace.manage {
                self.terminal_manager(scene, &mut r);
            }
            if matches!(f.hit, Hit::ShellAdd | Hit::Scrollback(_))
                && !self.behavior.shell_integration
            {
                self.terminal_note(
                    scene,
                    &mut r,
                    if f.hit == Hit::ShellAdd {
                        "To bring hooks over SSH, turn on shell integration in Typing."
                    } else {
                        "To group command output, turn on shell integration in Typing."
                    },
                );
            }
            r.y += self.px(10.);
            if jump.is_some_and(|(g, n, _)| g == group && n == f.rank) {
                // Keep the heading intact when opening the first field in a short inspector.
                self.terminal_workspace.scroll_to = Some(if index == 0 {
                    0.
                } else {
                    (y0 + scroll - content.y - content.h * 0.13).max(0.)
                });
                self.dirty = true;
            }
        }
        r.y
    }

    fn terminal_note(&mut self, scene: &mut Scene, r: &mut Rect, words: &str) {
        let dim = self.start_dim();
        r.h = dim.px * 1.52;
        for text in crate::reader::wrap_article(&self.fonts, dim, words, r.w) {
            self.start_word(scene, *r, dim, &text, 0.);
            r.y += r.h;
        }
    }

    // Keep short rows on a single baseline. Wrap the controls in their own
    // space at narrow widths or when the interface text is enlarged.
    fn terminal_strip(
        &mut self,
        scene: &mut Scene,
        r: &mut Rect,
        label: &str,
        items: &[(String, Hit, bool)],
        action: bool,
    ) {
        let st = self.start_bold();
        let h = self.px(36.).max(st.px * 2.65);
        let pad = self.px(9.);
        let gap = if action { self.px(6.) } else { 0. };
        let widths: Vec<_> = items
            .iter()
            .map(|(text, _, _)| {
                (self.fonts.measure_as_is(st, text) + 2. * pad)
                    .max(self.px(31.))
                    .min(r.w)
            })
            .collect();
        let total = widths.iter().sum::<f32>() + gap * items.len().saturating_sub(1) as f32;
        let stack = !label.is_empty() && self.fonts.measure_as_is(st, label) + pad + total > r.w;
        r.h = if stack { st.px * 1.65 } else { h };
        if !label.is_empty() {
            self.start_word(scene, *r, st, label, 0.);
            if stack {
                r.y += r.h;
            }
        }
        let mut x = if label.is_empty() || total > r.w {
            r.x
        } else {
            r.right() - total
        };
        let inset = self.px(4.);
        for ((text, hit, on), width) in items.iter().zip(widths) {
            if x > r.x && x + width > r.right() + 0.5 {
                x = r.x;
                r.y += h;
            }
            let area = Rect::new(x, r.y + inset, width, h - 2. * inset);
            if action {
                scene.outline(area, self.px(1.), fade(self.theme.ink, 0.35));
            } else {
                scene.rect(area, fade(self.theme.ink, 0.07));
            }
            self.start_button(scene, area, text, *hit, *on, None);
            let anchor = scene.clip().map_or(area, |clip| area.intersect(&clip));
            if matches!(hit, Hit::LspTool(_)) && anchor.contains(self.mouse.0, self.mouse.1) {
                self.offer_tip(
                    hover_key("terminal-server", x as usize),
                    anchor,
                    self.setting_label(*hit),
                );
            }
            x += width + gap;
        }
        r.y += h;
    }

    fn terminal_manager(&mut self, scene: &mut Scene, r: &mut Rect) {
        let bold = self.start_bold();
        let dim = self.start_dim();
        self.terminal_note(
            scene,
            r,
            "Open starts a real terminal. Hidden entries remain in the palette.",
        );
        for line in self.shell_lines() {
            match line {
                Line::Head => {}
                Line::Caption(text) => {
                    r.h = self.px(34.).max(bold.px * 2.);
                    self.start_word(scene, *r, bold, text, 0.);
                    r.y += r.h;
                }
                Line::OfferCaption => {
                    r.y += self.px(10.);
                    self.terminal_note(scene,r,"Get opens a shell with the install command typed. Review it before pressing Return.");
                }
                Line::Row(i) => {
                    let Some(p) = self.profiles.get(i) else {
                        continue;
                    };
                    let hidden = self.shell_hidden(i);
                    let default = i == self.behavior.default_profile;
                    let source = self.shell_source(i);
                    let level = if self.behavior.shell_integration {
                        shells::level(p, self.behavior.ssh_integration)
                    } else {
                        shells::Level::None
                    };
                    let name = p.name.clone();
                    let command = format!("{} {}", p.program, p.args.join(" "));
                    r.h = bold.px * 1.8;
                    scene.hline(r.x, r.y, r.w, self.px(1.), fade(self.theme.ink, 0.13));
                    let state = if default {
                        " · Default"
                    } else if hidden {
                        " · Hidden"
                    } else {
                        ""
                    };
                    self.start_word(scene, *r, bold, &format!("{name}{state}"), 0.);
                    self.offer_tip(
                        hover_key("shell-path", i),
                        scene.clip().map_or(*r, |c| r.intersect(&c)),
                        command,
                    );
                    r.y += r.h;
                    r.h = dim.px * 1.45;
                    self.start_word(scene, *r, dim, &format!("{source} · {}", level.word()), 0.);
                    self.offer_tip(
                        hover_key("shell-level", i),
                        scene.clip().map_or(*r, |c| r.intersect(&c)),
                        level.says().into(),
                    );
                    r.y += r.h;
                    let mut actions = vec![("Open".into(), Hit::ShellOpen(i), false)];
                    if !default {
                        actions.push(("Make default".into(), Hit::DefaultProfile(i), false));
                        actions.push((
                            if hidden { "Show" } else { "Hide" }.into(),
                            Hit::ShellHide(i),
                            false,
                        ));
                    }
                    if self.shell_group(i) == shells::Group::Yours {
                        actions.push(("Remove".into(), Hit::ShellRemove(i), false));
                    }
                    self.terminal_strip(scene, r, "", &actions, true);
                    r.y += self.px(4.);
                }
                Line::More(n) => {
                    self.terminal_note(scene, r, &format!("{n} more in the command palette."))
                }
                Line::Buttons => self.terminal_strip(
                    scene,
                    r,
                    "",
                    &[
                        ("Add shell".into(), Hit::ShellAdd, false),
                        ("Edit shells.json".into(), Hit::ShellEdit, false),
                        ("Look again".into(), Hit::ShellRescan, false),
                    ],
                    true,
                ),
                Line::Offer(i, o) => {
                    self.terminal_strip(
                        scene,
                        r,
                        o.shell,
                        &[("Get".into(), Hit::ShellGet(i), false)],
                        true,
                    );
                    self.terminal_note(scene, r, o.why);
                    self.terminal_note(scene, r, &o.command);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_the_control_that_can_enable_a_paused_setting() {
        let mut b = Behavior::default();
        b.shell_integration = false;
        b.prompt_lsp = PromptLsp::Off;
        for hit in [
            Hit::Highlight(true),
            Hit::Predict(true),
            Hit::PromptLsp(PromptLsp::Off),
            Hit::LspTool(0),
            Hit::Blocks(true),
            Hit::FoldOver(50),
            Hit::SshIntegration(true),
        ] {
            assert_eq!(reveal(&b, hit), Hit::ShellInt(true));
        }
        for hit in [
            Hit::FormatOnSave(true),
            Hit::Selvedge(true),
            Hit::WheelLines(3),
            Hit::Osc52(Osc52::Off),
        ] {
            assert_eq!(reveal(&b, hit), hit);
        }
        b.shell_integration = true;
        b.blocks = false;
        assert_eq!(reveal(&b, Hit::FoldOver(50)), Hit::FoldOver(50));
        assert_eq!(
            reveal(&b, Hit::LspTool(0)),
            Hit::PromptLsp(PromptLsp::Quiet)
        );
        b.prompt_lsp = PromptLsp::Menu;
        assert_eq!(reveal(&b, Hit::LspTool(0)), Hit::LspTool(0));
    }

    #[test]
    fn journal_preserves_its_limit_and_does_not_control_recording_or_recovery() {
        let mut b = Behavior::default();
        b.journal = false;
        b.journal_keep = 90;
        let days = || Control::Choice(vec![("90 DAYS".into(), Hit::JournalKeep(90), true)]);
        assert!(row(Group::History, &b, days()).is_none());
        assert_eq!(reveal(&b, Hit::JournalKeep(90)), Hit::Journal(true));
        for hit in [
            Hit::Replay(ReplayKeep::Off),
            Hit::CutOffMode(CutOff::Chip),
            Hit::KeepAlive(KeepAlive::On),
        ] {
            assert_eq!(reveal(&b, hit), hit);
        }
        b.journal = true;
        let visible = row(Group::History, &b, days()).unwrap();
        assert_eq!(
            visible.options,
            vec![("90 days".into(), Hit::JournalKeep(90), true)]
        );
        assert_eq!(b.journal_keep, 90);
    }

    #[test]
    fn one_manager_handles_shell_choice_and_management_actions() {
        let b = Behavior::default();
        let default = Control::Choice(vec![("ZSH".into(), Hit::DefaultProfile(0), true)]);
        assert!(row(Group::Shells, &b, default).is_none());
        let manager = row(Group::Shells, &b, Control::ShellList).unwrap();
        assert_eq!(manager.options[0].1, Hit::Terminal(Action::Manage));
        for h in [
            Hit::ShellOpen(0),
            Hit::DefaultProfile(0),
            Hit::ShellHide(0),
            Hit::ShellRescan,
            Hit::ShellGet(0),
        ] {
            assert_eq!(reveal(&b, h), manager.hit);
            assert_eq!(group_for(h), Some(Group::Shells));
        }
    }
}
