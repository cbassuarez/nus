//! No PTY, URL activation, clipboard calls, session mutations or real command data.
use super::*;
use crate::shells::Level;

fn outcome(op: Clipboard, b: &Behavior) -> &'static str {
    match op {
        Clipboard::Ready => "Try a clipboard request or a link.",
        Clipboard::Read if b.osc52 == Osc52::ReadWrite => "Read allowed",
        Clipboard::Read => "Read blocked",
        Clipboard::Write if b.osc52 == Osc52::Off => "Write blocked",
        Clipboard::Write => "Write allowed",
        Clipboard::Select if b.copy_on_select => "Selection copied",
        Clipboard::Select => "Selection kept · no copy",
        Clipboard::Middle if b.middle_paste => "Pasted into sample prompt",
        Clipboard::Middle => "Middle paste is off",
        Clipboard::Link => match b.link_click {
            LinkClick::Ask => "Open this link?",
            LinkClick::Open => "Would open immediately",
            LinkClick::HintsOnly => "Click ignored · use hints",
        },
        Clipboard::Confirm => "Confirmed · sample only",
        Clipboard::Cancel => "Cancelled",
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ResultingJob {
    Continued,
    Released,
    Offer,
    Restarted,
    Empty,
}
fn restore(event: Restore, b: &Behavior, helper: bool) -> ResultingJob {
    match event {
        Restore::Idle => ResultingJob::Released,
        Restore::Again => ResultingJob::Restarted,
        Restore::Quit if helper && b.keep_alive == KeepAlive::On => ResultingJob::Continued,
        _ => match b.cutoff {
            CutOff::Chip => ResultingJob::Offer,
            CutOff::RunAgain => ResultingJob::Restarted,
            CutOff::Off => ResultingJob::Empty,
        },
    }
}

impl App {
    pub(super) fn draw_shell_trial(&mut self, scene: &mut Scene, area: Rect) -> String {
        let compact = area.h < self.px(300.);
        let rows = if compact { 4 } else { 8 };
        let ws = &self.terminal_workspace;
        let i = ws.shell.unwrap_or(self.behavior.default_profile);
        let profile = self.profiles.get(i);
        let name = if ws.ssh {
            "studio-prod".to_string()
        } else {
            profile
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "Login".into())
        };
        let remote =
            ws.ssh || profile.is_some_and(|p| nus_pty::discover::base(&p.program) == "ssh");
        let integration = self.behavior.shell_integration;
        let ssh = self.behavior.ssh_integration;
        let level = if !integration {
            Level::None
        } else if ws.ssh && ssh {
            Level::Remote
        } else {
            profile
                .filter(|_| !ws.ssh)
                .map(|p| crate::shells::level(p, ssh))
                .unwrap_or(Level::None)
        };
        let place = if ws.ssh {
            name.clone()
        } else {
            profile
                .and_then(|p| crate::ssh::host_of(&p.args))
                .unwrap_or_else(|| name.clone())
        };
        let banner = remote && self.behavior.selvedge;
        let guarded = banner
            && self
                .behavior
                .guarded_places
                .iter()
                .any(|pat| crate::selvedge::matches(pat.trim(), &place));
        let c = self.trial_colors();
        let body = self.trial_window(scene, area, &name, rows);
        if banner {
            let cell = self.trial_cell(body, 0, 0);
            let r = Rect::new(body.x, cell.y, body.w, cell.h);
            let bg = if guarded { c.red } else { c.fg };
            scene.rect(r, bg);
            let label = if guarded {
                format!("*** GUARDED *** {} (SSH)", place.to_uppercase())
            } else {
                format!("{} (SSH)", place.to_uppercase())
            };
            self.start_word(
                scene,
                r,
                Style {
                    color: c.bg,
                    ..self.start_bold()
                },
                &label,
                0.5,
            );
        } else {
            self.trial_text(scene, body, 0, 0, &format!("New shell · {name}"), c.cyan);
        }
        self.trial_text(
            scene,
            body,
            1,
            0,
            &format!("Integration  ·  {}", level.word()),
            c.dim,
        );
        let first = if compact { 2 } else { 3 };
        self.trial_text(scene, body, first, 0, "$ pwd", c.green);
        self.trial_text(
            scene,
            body,
            first + 1,
            0,
            if remote { "/srv/studio" } else { "~/studio" },
            c.fg,
        );
        let (menu, more) = self.menu_shells();
        let next = menu
            .iter()
            .position(|&idx| idx == i)
            .and_then(|pos| menu.get((pos + 1) % menu.len()))
            .copied();
        if !compact {
            self.trial_text(scene, body, 6, 0, "New Tab · visible shells", c.dim);
            let mut names = menu
                .iter()
                .filter_map(|&idx| self.profiles.get(idx))
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join("  ·  ");
            if more > 0 {
                names.push_str(&format!(" + {more}"));
            }
            self.trial_text(scene, body, 7, 0, &names, c.cyan);
        }
        let ws = &self.terminal_workspace;
        let mut actions = vec![(
            "Default",
            Hit::Terminal(Action::Shell(None)),
            !ws.ssh && i == self.behavior.default_profile,
        )];
        if let Some(next) = next.filter(|&n| n != i) {
            actions.push((
                "Next shell",
                Hit::Terminal(Action::Shell(Some(next))),
                false,
            ));
        }
        actions.push(("Try SSH", Hit::Terminal(Action::Ssh), ws.ssh));
        let note = match level {
            Level::Full => {
                "Tracks commands, folders and exit codes. This example never starts a shell."
            }
            Level::Partial => "Tracks prompts and folders without exit codes.",
            Level::Remote => {
                "A new SSH session would copy hooks to the remote. This example stays local."
            }
            Level::None => "Plain shell. NUS adds no prompt hooks in this example.",
        };
        self.trial_buttons(scene, area, body, &actions, note);
        format!("{name}. {note}")
    }
    pub(super) fn draw_access_trial(&mut self, scene: &mut Scene, area: Rect) -> String {
        let compact = area.h < self.px(300.);
        let rows = if compact { 4 } else { 9 };
        let op = self.terminal_workspace.clipboard;
        let clip = self.terminal_workspace.clip.unwrap_or("notes.txt");
        let outcome = outcome(op, &self.behavior);
        let confirm = op == Clipboard::Link && self.behavior.link_click == LinkClick::Ask;
        let c = self.trial_colors();
        let body = self.trial_window(scene, area, "zsh · Clipboard", rows);
        let hit = |op| Hit::Terminal(Action::Access(op));
        if !compact {
            self.trial_text(scene, body, 0, 0, "~/studio $ ls mix/", c.green);
            self.trial_text(scene, body, 3, 0, "~/studio $ npm run dev", c.green);
        }
        for (row, text, action) in [
            (if compact { 0 } else { 1 }, "mix-04.wav", Clipboard::Select),
            (
                if compact { 1 } else { 4 },
                "http://localhost:4173",
                Clipboard::Link,
            ),
        ] {
            let cell = self.trial_cell(body, row, 0);
            let r = Rect::new(
                body.x,
                cell.y,
                (cell.w * text.len() as f32).min(body.w),
                cell.h,
            );
            if op == action || r.contains(self.mouse.0, self.mouse.1) {
                scene.rect(r, fade(c.cyan, 0.15));
            }
            self.trial_text(scene, body, row, 0, text, c.cyan);
            scene.hline(
                r.x,
                r.bottom() - self.px(1.),
                r.w,
                self.px(1.),
                fade(c.cyan, 0.65),
            );
            self.settings_hits.push((r, hit(action)));
        }
        self.trial_text(
            scene,
            body,
            rows - 2,
            0,
            outcome,
            if outcome.contains("blocked") {
                c.red
            } else {
                c.yellow
            },
        );
        self.trial_text(
            scene,
            body,
            rows - 1,
            0,
            &format!("Clipboard  ·  {clip}"),
            c.fg,
        );
        if !compact && op == Clipboard::Middle && self.behavior.middle_paste {
            self.trial_text(scene, body, 6, 0, &format!("$ {clip}"), c.green)
        }
        let actions = if confirm {
            vec![
                ("Open sample", hit(Clipboard::Confirm), true),
                ("Cancel", hit(Clipboard::Cancel), false),
            ]
        } else {
            vec![
                ("Read", hit(Clipboard::Read), op == Clipboard::Read),
                ("Write", hit(Clipboard::Write), op == Clipboard::Write),
                ("Select", hit(Clipboard::Select), op == Clipboard::Select),
                (
                    "Middle click",
                    hit(Clipboard::Middle),
                    op == Clipboard::Middle,
                ),
                ("Click link", hit(Clipboard::Link), op == Clipboard::Link),
            ]
        };
        let note = match op {
            Clipboard::Read if self.behavior.osc52 == Osc52::ReadWrite => {
                "The program reads the sample clipboard. Your real clipboard stays untouched."
            }
            Clipboard::Read | Clipboard::Write => {
                "OSC 52 controls programs. Manual copy and paste still work."
            }
            Clipboard::Select | Clipboard::Middle => {
                "Selection and middle click use their own settings, independently of OSC 52."
            }
            _ => "Click the filename or link above. This example uses a private sample clipboard.",
        };
        self.trial_buttons(scene, area, body, &actions, note);
        format!("{outcome}. Sample clipboard contains {clip}.")
    }

    pub(super) fn draw_history_trial(&mut self, scene: &mut Scene, area: Rect) -> String {
        let compact = area.h < self.px(300.);
        let rows = if compact { 4 } else { 9 };
        let event = self.terminal_workspace.restore;
        let holder = nus_pty::hold::holder_exe().is_some();
        let job = restore(event, &self.behavior, holder);
        let (result,note)=match job{
     ResultingJob::Released=>("Idle prompt released","Only busy shells need to stay alive. An idle prompt is released."),
     ResultingJob::Continued=>("Same process reconnected","The job survived the quit. The interrupted-command setting only applies if that process is gone."),
     ResultingJob::Offer=>("Offer to run again","The old process is gone. NUS offers to start the command again and waits for you."),
     ResultingJob::Restarted if event==Restore::Again=>("New process started","You chose Run again. The example started a fresh job."),
     ResultingJob::Restarted=>("Automatically run again","The original process is gone. A fresh command would run without confirmation."),
     ResultingJob::Empty=>("Fresh prompt","The old process is gone. Nothing runs automatically."),
    };
        let c = self.trial_colors();
        let body = self.trial_window(scene, area, "zsh · Session restore", rows);
        let journal = if self.behavior.journal {
            format!("command · {} days", self.behavior.journal_keep)
        } else {
            "no new records".into()
        };
        let replay = match self.behavior.replay.days() {
            None => "no new recordings",
            Some(1) => "output · 1 day",
            _ => "output · 7 days",
        };
        if !compact {
            self.trial_text(scene, body, 0, 0, "~/studio $ npm run render", c.green);
            self.trial_text(scene, body, 1, 0, "mix.wav saved · exit 0", c.fg);
            self.trial_text(
                scene,
                body,
                5,
                0,
                if event == Restore::Idle {
                    "~/studio $"
                } else {
                    "~/studio $ npm run dev"
                },
                c.green,
            );
        }
        let i = if compact { 0 } else { 2 };
        self.trial_text(scene, body, i, 0, &format!("Journal   {journal}"), c.cyan);
        self.trial_text(
            scene,
            body,
            i + 1,
            0,
            &format!("Replay    {replay}"),
            c.cyan,
        );
        let transition = match event {
            Restore::Idle => "Quit while idle",
            Restore::Quit => "Quit & reopen",
            _ => "Process lost",
        };
        self.trial_text(scene, body, rows - 2, 0, transition, c.dim);
        self.trial_text(scene, body, rows - 1, 0, result, c.yellow);
        let mut actions = vec![
            (
                "Quit & reopen",
                Hit::Terminal(Action::Restore(Restore::Quit)),
                event == Restore::Quit,
            ),
            (
                "Process lost",
                Hit::Terminal(Action::Restore(Restore::Lost)),
                event == Restore::Lost,
            ),
            (
                "Idle",
                Hit::Terminal(Action::Restore(Restore::Idle)),
                event == Restore::Idle,
            ),
        ];
        if job == ResultingJob::Offer {
            actions.push((
                "Run again",
                Hit::Terminal(Action::Restore(Restore::Again)),
                false,
            ));
        }
        let note = if !holder && self.behavior.keep_alive == KeepAlive::On && event == Restore::Quit
        {
            "The nus-hold helper is unavailable. NUS uses the interrupted-command setting."
        } else {
            note
        };
        self.trial_buttons(scene, area, body, &actions, note);
        format!("{transition}. {result}. Journal {journal}. Replay {replay}.")
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_falls_back_only_if_the_job_is_gone() {
        let mut b = Behavior::default();
        for (mode, expected) in [
            (CutOff::Chip, ResultingJob::Offer),
            (CutOff::RunAgain, ResultingJob::Restarted),
            (CutOff::Off, ResultingJob::Empty),
        ] {
            b.cutoff = mode;
            assert_eq!(restore(Restore::Lost, &b, true), expected);
            assert_eq!(restore(Restore::Quit, &b, false), expected);
            assert_eq!(restore(Restore::Quit, &b, true), ResultingJob::Continued);
            assert_eq!(restore(Restore::Idle, &b, true), ResultingJob::Released);
        }
    }
    #[test]
    fn program_permissions_are_independent_of_manual_paste() {
        let mut b = Behavior::default();
        for (mode, read, write) in [
            (Osc52::Off, false, false),
            (Osc52::Write, false, true),
            (Osc52::ReadWrite, true, true),
        ] {
            b.osc52 = mode;
            for on in [true, false] {
                b.copy_on_select = on;
                b.middle_paste = on;
                assert_eq!(outcome(Clipboard::Read, &b) == "Read allowed", read);
                assert_eq!(outcome(Clipboard::Write, &b) == "Write allowed", write);
            }
        }
    }
}
