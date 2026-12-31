//! An explicit, scrollable review in Hatch. An incoming update may change
//! the lamp or the review contents, but never opens a window or grabs input.

use super::*;
use crate::hatch_work::Status;
use crate::managed::{Phase, Task};
use crate::surface::mix;
use nus_render::theme::signal::{GREEN, RED};
use std::path::{Path, PathBuf};
use unicode_width::UnicodeWidthChar;

pub(super) const LINE: f32 = 19.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewAction {
    Changes,
    Output,
    Apply,
    Undo,
    Stop,
    Discard,
    ConfirmDiscard,
    Keep,
    Done,
}

impl ReviewAction {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Changes => "Changes",
            Self::Output => "Output",
            Self::Apply => "Apply",
            Self::Undo => "Undo",
            Self::Stop => "Stop",
            Self::Discard => "Discard",
            Self::ConfirmDiscard => "Discard copy",
            Self::Keep => "Keep",
            Self::Done => "Done",
        }
    }

    // Each window has its own AccessKit tree. Bind presses to the task
    // generation and command, even when the next button occupies the same row.
    pub(super) fn node_id(self, target: WorkTarget) -> accesskit::NodeId {
        accesskit::NodeId((1 << 63) | (target.tab << 4) | self as u64)
    }
}

fn actions(phase: Phase) -> &'static [ReviewAction] {
    use ReviewAction::*;
    match phase {
        Phase::Preparing | Phase::Running | Phase::Checking => &[Stop],
        Phase::Ready => &[Apply, Discard],
        Phase::Applied => &[Undo, Done],
        Phase::Failed => &[Discard],
        Phase::Stopped | Phase::Undone => &[Done],
        Phase::Applying | Phase::Undoing | Phase::Discarded => &[],
    }
}

fn summary(phase: Phase) -> (&'static str, Status) {
    match phase {
        Phase::Preparing => ("Preparing copy", Status::Running),
        Phase::Running => ("Working in a copy", Status::Running),
        Phase::Checking => ("Checking changes", Status::Running),
        Phase::Ready => ("Ready for review", Status::NeedsInput),
        Phase::Applying => ("Applying changes", Status::Running),
        Phase::Applied => ("Applied", Status::Finished),
        Phase::Undoing => ("Undoing changes", Status::Running),
        Phase::Undone => ("Changes undone", Status::Finished),
        Phase::Failed => ("Could not finish", Status::Failed),
        Phase::Stopped => ("Stopped", Status::Finished),
        Phase::Discarded => ("Closed", Status::Finished),
    }
}

#[derive(PartialEq)]
struct LayoutKey {
    columns: usize,
    output: bool,
    phase: Phase,
    message: String,
    log_len: usize,
    diff_len: usize,
}

#[derive(Default)]
pub(super) struct Review {
    pub(super) open: bool,
    pub(super) confirm_discard: bool,
    generation: u64,
    output: bool,
    last_press: Option<(Instant, f32, f32)>,
    offset: f32,
    shown: usize,
    lines: usize,
    key: Option<LayoutKey>,
    rows: Vec<(String, Tone)>,
    pub(super) visible_text: String,
}

impl Review {
    pub(super) fn repeated_press(
        &mut self,
        (x, y): (f32, f32),
        scale: f32,
        interval: std::time::Duration,
    ) -> bool {
        let now = Instant::now();
        self.last_press.replace((now, x, y)).is_some_and(|(at, u, v)| {
            now.duration_since(at) <= interval
                && (x - u).abs() <= 4.0 * scale
                && (y - v).abs() <= 4.0 * scale
        })
    }

    fn buttons(&self, phase: Phase) -> &'static [ReviewAction] {
        if self.output && matches!(phase, Phase::Ready | Phase::Applied) {
            &[]
        } else if self.confirm_discard && actions(phase).contains(&ReviewAction::Discard) {
            &[ReviewAction::Keep, ReviewAction::ConfirmDiscard]
        } else {
            actions(phase)
        }
    }

    pub(super) fn scroll(&mut self, rows: f32) {
        let end = self.lines.saturating_sub(self.shown) as f32;
        self.offset = (self.offset + rows).clamp(0.0, end);
    }

    pub(super) fn hint(&self) -> String {
        if self.confirm_discard {
            return "Delete this copy? Esc keeps it.".into();
        }
        let first = self.offset as usize;
        let last = (first + self.shown).min(self.lines);
        format!(
            "{}–{} of {} · ↑ ↓ scroll · Esc returns to Work",
            first + 1,
            last,
            self.lines
        )
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tone {
    Text,
    Header,
    Added,
    Removed,
    Dim,
}

// Use the editor's monospaced face and preserve code, indentation, case and
// empty lines. A long line must be reviewable on a narrow side drawer.
fn wrap(lines: &mut Vec<(String, Tone)>, text: &str, tone: Tone, columns: usize) {
    for line in text.split('\n') {
        let mut part = String::new();
        let mut size = 0;
        for c in line.chars() {
            let width = if c == '\t' { 4 } else { c.width().unwrap_or(0) };
            if !part.is_empty() && size + width > columns {
                lines.push((std::mem::take(&mut part), tone));
                size = 0;
            }
            if c == '\t' {
                part.push_str("    ");
            } else if !c.is_control() {
                part.push(c);
            }
            size += width;
        }
        lines.push((part, tone));
    }
}

fn evidence(task: &Task, output: bool, columns: usize) -> Vec<(String, Tone)> {
    let mut lines = Vec::new();
    let mut write = |text: &str, tone| wrap(&mut lines, text, tone, columns);
    write(&task.message, Tone::Header);
    write(&format!("Project  {}", task.cwd), Tone::Dim);
    write(&format!("Check    {}", task.check), Tone::Text);
    if output || task.diff.is_empty() {
        if let Some(copy) = &task.copy {
            write(&format!("Copy     {}", copy.display()), Tone::Dim);
        }
        if let Some(port) = task.port {
            write(&format!("Test port  {port}"), Tone::Dim);
        }
        if !task.log.is_empty() {
            write("", Tone::Text);
            write(&task.log, Tone::Text);
        }
    } else {
        for line in task.diff.lines() {
            let tone = if line.starts_with("diff --git ") {
                write("", Tone::Text);
                Tone::Header
            } else if line.starts_with("+++")
                || line.starts_with("---")
                || line.starts_with("@@")
                || line.starts_with("index ")
            {
                Tone::Dim
            } else if line.starts_with('+') {
                Tone::Added
            } else if line.starts_with('-') {
                Tone::Removed
            } else {
                Tone::Text
            };
            write(line, tone);
        }
    }
    lines
}

fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(target_os = "windows")]
    {
        // Buffer::from_path removes the verbatim prefix after canonicalization.
        a.to_string_lossy()
            .trim_start_matches(r"\\?\")
            .eq_ignore_ascii_case(b.to_string_lossy().trim_start_matches(r"\\?\"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        a == b
    }
}

// A clean buffer can overwrite the patch on its next save just as easily
// as a dirty one. Include inactive buffers and panes hidden under an anchor.
fn open_editor_conflict<'a>(
    affected: &[PathBuf],
    panes: impl IntoIterator<Item = &'a Pane>,
) -> Option<&'a Path> {
    panes.into_iter().find_map(|pane| {
        let Pane::Editor(editor) = pane else {
            return None;
        };
        editor
            .buffers
            .iter()
            .filter_map(|b| b.path.as_deref())
            .find(|path| affected.iter().any(|candidate| same_file(candidate, path)))
    })
}

impl App {
    /// Called at launch, before the task is replaced. Late clicks from the old
    /// drawer or accessibility tree must not apply the new task's results.
    pub(crate) fn reset_managed_review(&mut self) {
        let generation = self.hatch_state.review.generation.wrapping_add(1);
        self.hatch_state.review = Review {
            generation,
            ..Default::default()
        };
    }

    pub(crate) fn managed_target(&self) -> Option<WorkTarget> {
        let task = self.managed.as_ref()?;
        (task.phase != Phase::Discarded).then(|| {
            WorkTarget::managed(
                u64::from(self.window.id()),
                self.hatch_state.review.generation,
            )
        })
    }

    pub(crate) fn managed_item(&self) -> Option<Item> {
        let target = self.managed_target()?;
        let task = self.managed.as_ref()?;
        let (label, status) = summary(task.phase);
        // No model output, command or absolute path in notifications.
        let folder = std::path::Path::new(&task.cwd)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Project");
        Some(Item {
            target,
            title: format!("Assistant · {folder}"),
            command: label.into(),
            space: self.space_name.clone(),
            cwd: String::new(),
            status,
            exit: None,
            progress: None,
            unread: matches!(status, Status::NeedsInput | Status::Failed),
        })
    }

    pub(super) fn review_open(&self) -> bool {
        self.hatch_state.overview && self.hatch_state.review.open && self.managed_target().is_some()
    }

    pub(crate) fn show_managed_review(&mut self) {
        if self.managed_target().is_none() {
            return;
        }
        self.hatch_state.overview = true;
        let review = &mut self.hatch_state.review;
        review.open = true;
        review.confirm_discard = false;
        review.key = None;
        review.output = false;
        review.offset = 0.0;
        self.show_hatch();
    }

    pub(super) fn hatch_review_click(&mut self, target: WorkTarget, action: ReviewAction) {
        if !self.review_open() || self.managed_target() != Some(target) {
            return;
        }
        let Some(task) = &mut self.managed else {
            return;
        };
        let review = &mut self.hatch_state.review;
        match action {
            ReviewAction::Changes | ReviewAction::Output => {
                review.confirm_discard = false;
                review.output = action == ReviewAction::Output
            }
            _ if !review.buttons(task.phase).contains(&action) => return,
            ReviewAction::Stop => task.stop(),
            ReviewAction::Apply | ReviewAction::Undo => {
                // Only the host can check every open editor.
                let _ = self.proxy.send_event(crate::UserEvent::ManagedEdit(target, action));
                return;
            }
            ReviewAction::Discard => review.confirm_discard = true,
            ReviewAction::Keep => review.confirm_discard = false,
            ReviewAction::ConfirmDiscard | ReviewAction::Done => {
                task.discard();
                review.open = false;
                review.confirm_discard = false;
                review.key = None;
                review.rows.clear();
                review.visible_text.clear();
            }
        }
        review.offset = 0.0;
        self.dirty = true;
    }

    pub(crate) fn commit_review_edit(apps: &mut [Self], target: WorkTarget, action: ReviewAction) {
        // Revalidate after the event loop hop. A different window, task,
        // review tab or phase may be visible by the time this runs.
        let Some(index) = apps.iter().position(|app| app.managed_target() == Some(target)) else {
            return;
        };
        let owner = &apps[index];
        let Some(task) = &owner.managed else { return };
        if !matches!(action, ReviewAction::Apply | ReviewAction::Undo)
            || !owner.hatch_accepts_input()
            || !owner.review_open()
            || !owner.hatch_state.review.buttons(task.phase).contains(&action)
        {
            return;
        }
        let panes = apps.iter().flat_map(|app| {
            app.tabs
                .iter()
                .flat_map(|tab| {
                    std::iter::once(&tab.left)
                        .chain(&tab.right)
                        .chain(&tab.held_right)
                })
                .chain(app.anchor.as_ref().and_then(|anchor| anchor.parked.as_ref()))
        });
        let conflict = open_editor_conflict(task.affected_paths(), panes).map(|path| {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            format!("Close {file} in the editor before {}.", action.label())
        });
        if let Some(message) = conflict {
            if let Some(h) = &mut apps[index].hatch {
                h.notice = Some((message, crate::clock::now()));
            }
        } else {
            let task = apps[index].managed.as_mut().unwrap();
            if action == ReviewAction::Apply {
                task.apply();
            } else {
                task.undo();
            }
            apps[index].hatch_state.review.offset = 0.0;
        }
        apps[index].dirty = true;
    }

    pub(super) fn hatch_review_key(&mut self, key: &WKey) {
        let review = &mut self.hatch_state.review;
        match key {
            WKey::Named(NamedKey::Escape) if review.confirm_discard => review.confirm_discard = false,
            WKey::Named(NamedKey::Escape) => review.open = false,
            WKey::Named(NamedKey::ArrowUp) => review.scroll(-1.0),
            WKey::Named(NamedKey::ArrowDown) => review.scroll(1.0),
            WKey::Named(NamedKey::PageUp) => review.scroll(-(review.shown as f32)),
            WKey::Named(NamedKey::PageDown) => review.scroll(review.shown as f32),
            WKey::Named(NamedKey::Home) => review.offset = 0.0,
            WKey::Named(NamedKey::End) => review.scroll(review.lines as f32),
            WKey::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight) => {
                review.confirm_discard = false;
                review.output = matches!(key, WKey::Named(NamedKey::ArrowRight));
                review.offset = 0.0;
            }
            _ => return,
        }
        self.dirty = true;
    }

    pub(super) fn draw_hatch_review(&mut self, h: &mut Hatch, edge: f32, label: Style) {
        let Some(target) = self.managed_target() else {
            return;
        };
        let Some(task) = self.managed.as_ref() else {
            return;
        };
        let scale = h.window.scale_factor() as f32;
        let px = |n: f32| (n * scale).round();
        let w = h.target.size.0 as f32;
        let height = h.target.size.1 as f32;
        let (ink, paper, dim) = (self.theme.ink, self.theme.paper, self.theme.dim);
        let (title, _) = summary(task.phase);
        let start = edge + px(12.0);
        let compact = w - 2.0 * start < px(390.0);
        let gap = if compact { px(3.0) } else { px(8.0) };
        let pad = if compact { px(6.0) } else { px(12.0) };
        let review = &mut self.hatch_state.review;
        if let Some(key) = &review.key {
            if key.phase != task.phase {
                review.confirm_discard = false;
                review.offset = 0.0;
                // A click aimed at Stop must never turn into Apply as a check
                // finishes. If already watching, show the result in Output
                // and require selecting Changes before applying.
                if task.phase == Phase::Ready {
                    review.output = true;
                }
            }
        }
        let mut left = start;
        let mut right = w - start;
        let style = Style {
            px: px(if compact { 11.0 } else { 12.0 }),
            ..label
        };
        let mut button = |action: ReviewAction, active: bool, at_left: bool| {
            let text = action.label();
            let bw = self.fonts.measure(style, text) + 2.0 * pad;
            if left + bw > right {
                return;
            }
            let x = if at_left {
                let x = left;
                left += bw + gap;
                x
            } else {
                right -= bw + gap;
                right + gap
            };
            let r = Rect::new(x, px(90.0), bw, px(28.0));
            if active {
                h.scene.rect(r, ink);
            } else {
                if r.contains(h.pos.0, h.pos.1) {
                    h.scene.rect(r, mix(paper, ink, 0.09));
                }
                h.scene.outline(r, px(1.0), mix(paper, ink, 0.45));
            }
            self.fonts.draw(
                &mut h.scene,
                Style {
                    color: if active { paper } else { ink },
                    ..style
                },
                x + pad,
                px(109.0),
                text,
            );
            h.hits.push((r, Hit::Review(target, action)));
        };
        for &action in review.buttons(task.phase) {
            button(action, matches!(action, ReviewAction::Apply | ReviewAction::Keep), false);
        }
        button(ReviewAction::Changes, !review.output, true);
        button(ReviewAction::Output, review.output, true);
        if left + self.fonts.measure(label, title) + gap < right {
            self.fonts.draw(
                &mut h.scene,
                Style {
                    color: dim,
                    ..label
                },
                left + gap,
                px(109.0),
                title,
            );
        }
        let code = Style {
            font: self.f.editor,
            ..label
        };
        let line_h = px(LINE).max(1.0);
        let body = Rect::new(
            start,
            px(126.0),
            (w - start * 2.0).max(1.0),
            (height - px(160.0)).max(1.0),
        );
        let cell = self.fonts.measure_as_is(code, "0").max(1.0);
        let columns = ((body.w - px(24.0)) / cell).floor().max(1.0) as usize;
        // A visible Hatch gets a frame every tick, even without new events.
        // Model log entries only append and the reviewed diff is immutable.
        let key = LayoutKey {
            columns,
            output: review.output,
            phase: task.phase,
            message: task.message.clone(),
            log_len: task.log.len(),
            diff_len: task.diff.len(),
        };
        if review.key.as_ref() != Some(&key) {
            review.rows = evidence(task, review.output, columns);
            review.key = Some(key);
        }
        review.lines = review.rows.len();
        review.shown = (body.h / line_h).floor().max(1.0) as usize;
        review.scroll(0.0);
        review.visible_text.clear();
        h.scene.layer(Some(body));
        for (i, (line, tone)) in review
            .rows
            .iter()
            .skip(review.offset as usize)
            .take(review.shown)
            .enumerate()
        {
            let y = body.y + i as f32 * line_h;
            let mut text = code;
            match tone {
                Tone::Added | Tone::Removed => {
                    let color = if *tone == Tone::Added { GREEN } else { RED };
                    h.scene.rect(
                        Rect::new(start, y, body.w - px(6.0), line_h),
                        mix(paper, color, 0.16),
                    );
                    h.scene.rect(Rect::new(start, y, px(2.0), line_h), color);
                }
                Tone::Header => text.font = self.f.strong,
                Tone::Dim => text.color = dim,
                Tone::Text => {}
            }
            self.fonts
                .draw_as_is(&mut h.scene, text, start + px(7.0), y + px(14.0), line);
            review.visible_text.push_str(line);
            review.visible_text.push('\n');
        }
        if review.lines > review.shown {
            let thumb = (body.h * review.shown as f32 / review.lines as f32)
                .max(px(8.0))
                .min(body.h);
            let y = (body.h - thumb) * review.offset / (review.lines - review.shown) as f32;
            h.scene.rect(
                Rect::new(body.right() - px(3.0), body.y + y, px(3.0), thumb),
                dim,
            );
        }
        h.scene.layer(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_needs_a_checked_result_and_undo_needs_an_apply() {
        use ReviewAction::*;
        assert_eq!(actions(Phase::Ready), &[Apply, Discard]);
        assert_eq!(actions(Phase::Applied), &[Undo, Done]);
        for phase in [
            Phase::Preparing,
            Phase::Running,
            Phase::Checking,
            Phase::Applying,
            Phase::Undoing,
            Phase::Stopped,
            Phase::Failed,
            Phase::Discarded,
            Phase::Undone,
        ] {
            assert!(!actions(phase).contains(&Apply));
            assert!(!actions(phase).contains(&Undo));
        }
    }

    #[test]
    fn open_files_block_writes_across_panes_even_when_clean_or_inactive() {
        use crate::editor::{Buffer, EditorPane};

        let changed = PathBuf::from("project/src/price");
        let patch = [PathBuf::from("project/added"), changed.clone()];
        let mut first = EditorPane::new(Rect::new(0., 0., 80., 20.));
        let mut other = Buffer::empty();
        other.path = Some("project/doc/price".into());
        other.dirty = true;
        first.buffers.push(other);
        let owner = Pane::Editor(first);
        assert!(open_editor_conflict(&patch, [&owner]).is_none());

        for (dirty, saving) in [(false, false), (true, false), (false, true)] {
            let mut editor = EditorPane::new(Rect::new(0., 0., 80., 20.));
            let mut file = Buffer::empty();
            file.path = Some(changed.clone());
            file.dirty = dirty;
            file.save_pending = saving.then(Instant::now);
            editor.buffers.extend([Buffer::empty(), file]);
            let other_window = Pane::Editor(editor);
            assert_eq!(
                open_editor_conflict(&patch, [&owner, &other_window]),
                Some(changed.as_path())
            );
        }
    }

    #[test]
    fn a_review_action_belongs_to_one_command_and_one_task() {
        use ReviewAction::*;
        let first = WorkTarget::managed(1, 1);
        let second = WorkTarget::managed(1, 2);
        assert_ne!(Apply.node_id(first), Undo.node_id(first));
        assert_ne!(Apply.node_id(first), Apply.node_id(second));
        assert_ne!(Discard.node_id(first), ConfirmDiscard.node_id(first));
        let mut review = Review::default();
        let interval = std::time::Duration::from_secs(1);
        assert!(!review.repeated_press((110., 40.), 2., interval));
        assert!(review.repeated_press((113., 40.), 2., interval));
        assert!(!review.repeated_press((25., 40.), 2., interval));
        review.last_press = Some((Instant::now() - interval * 2, 25., 40.));
        assert!(!review.repeated_press((25., 40.), 2., interval));
    }

    #[test]
    fn discard_requires_confirmation_and_hides_edits_until_cancelled() {
        use ReviewAction::*;
        let mut review = Review::default();
        assert!(!review.buttons(Phase::Ready).contains(&ConfirmDiscard));
        review.confirm_discard = true;
        assert_eq!(review.buttons(Phase::Ready), &[Keep, ConfirmDiscard]);
        assert_eq!(review.buttons(Phase::Failed), &[Keep, ConfirmDiscard]);
        review.confirm_discard = false;
        assert_eq!(review.buttons(Phase::Ready), &[Apply, Discard]);
        review.output = true;
        assert!(review.buttons(Phase::Ready).is_empty());
        assert!(review.buttons(Phase::Applied).is_empty());
    }

    #[test]
    fn preserves_long_unicode_diff_lines_and_bounds_fractional_scroll() {
        let mut lines = Vec::new();
        wrap(&mut lines, "+a猫B\n\n-end", Tone::Added, 4);
        assert_eq!(
            lines.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(),
            ["+a猫", "B", "", "-end"]
        );
        let mut state = Review {
            shown: 2,
            lines: 8,
            ..Default::default()
        };
        state.scroll(0.5);
        state.scroll(0.5);
        assert_eq!(state.offset, 1.0);
        state.scroll(100.0);
        assert_eq!(state.offset, 6.0);
        state.scroll(-100.0);
        assert_eq!(state.offset, 0.0);
    }
}
