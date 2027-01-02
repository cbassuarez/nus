//! A preview and a persistent On / Off pair share a row, even with sound off.
use super::*;
use crate::sound::{waveform, EVENTS};

pub(super) struct CueLayout {
    pub(super) height: f32,
    notes: Vec<String>,
    text_width: f32,
    play_width: f32,
    option_width: f32,
    gap: f32,
    button_height: f32,
    stacked: bool,
}

impl App {
    pub(super) fn sound_settings(&self) -> Vec<(String, Control)> {
        let prefs = &self.sound.prefs;
        let mut rows = vec![
            (
                "AGENT SOUNDS".into(),
                Control::Choice(vec![
                    ("ON".into(), Hit::SoundOn(true), prefs.enabled),
                    ("OFF".into(), Hit::SoundOn(false), !prefs.enabled),
                ]),
            ),
            (
                "VOLUME".into(),
                Control::Slider(Slider::Volume, prefs.volume, format!("{:.0}%", prefs.volume * 100.0)),
            ),
            ("RESONANCE".into(), Control::Section),
            (
                "".into(),
                Control::Info("Marimba, bells and percussion from amplifications by Seb S. Press Play to preview a cue even when agent sounds are off.".into()),
            ),
        ];
        if self.sound.unavailable() {
            rows.push((
                "".into(),
                Control::Info(
                    "Audio unavailable. Check your output device and press Play to try again."
                        .into(),
                ),
            ));
        }
        for (i, &(_, title, note)) in EVENTS.iter().enumerate() {
            rows.push((title.into(), Control::Cue(i, prefs.listens(i), note.into())));
        }
        rows
    }

    // A smaller window keeps the same targets. Move them below the description
    // before shrinking the waveform, then drop just the waveform if necessary.
    pub(super) fn cue_layout(&self, width: f32, note: &str) -> CueLayout {
        let label = self.label();
        let gap = self.px(8.0).min(width * 0.04);
        let option_width = (self
            .fonts
            .measure(label, "OFF")
            .max(self.fonts.measure(label, "ON"))
            + self.px(22.0))
        .min(width * 0.25);
        let play_min = self.fonts.measure(label, "PLAY") + self.px(42.0);
        let play_full = play_min + self.px(130.0);
        let reserve = 2.0 * option_width + gap * 3.0;
        let stacked = width < reserve + play_full + self.px(236.0);
        let play_width = play_full.min((width - reserve).max(1.0));
        let text_width = if stacked {
            width
        } else {
            width - reserve - play_width - gap * 2.0
        };
        let notes = crate::reader::wrap(&self.fonts, self.ui(), note, text_width);
        let button_height = self.px(32.0).max(label.px + self.px(14.0));
        let height = self.px(24.0)
            + self.label_strong().px
            + notes.len() as f32 * self.ui().px * 1.4
            + if stacked { button_height + gap } else { 0.0 };
        CueLayout {
            height,
            notes,
            text_width,
            play_width,
            option_width,
            gap,
            button_height,
            stacked,
        }
    }

    pub(super) fn draw_sound_cue(
        &mut self,
        scene: &mut Scene,
        row: Rect,
        layout: CueLayout,
        i: usize,
        title: &str,
        enabled: bool,
    ) {
        let ink = self.theme.ink;
        let strong = self.label_strong();
        let note = Style {
            color: self.theme.dim,
            ..self.ui()
        };
        let mut y = row.y + self.px(10.0) + strong.px;
        let title = self.fit(strong, title, layout.text_width);
        self.fonts.draw(scene, strong, row.x, y, &title);
        for line in layout.notes {
            y += note.px * 1.4;
            let text = self.fit(note, &line, layout.text_width);
            self.fonts.draw(scene, note, row.x, y, &text);
        }

        let h = layout.button_height;
        let top = if layout.stacked {
            row.bottom() - self.px(10.0) - h
        } else {
            row.y + (row.h - h) * 0.5
        };
        let right = row.right() - layout.option_width;
        let left = right - layout.gap - layout.option_width;
        let x = if layout.stacked {
            row.x
        } else {
            left - 2.0 * layout.gap - layout.play_width
        };
        let play = Rect::new(x, top, layout.play_width, h);
        let label = self.label();
        let mid = top + h * 0.5;
        let base = (mid + label.px * 0.35).round();
        let hot = play.contains(self.mouse.0, self.mouse.1);
        scene.rect(play, fade(ink, if hot { 0.1 } else { 0.025 }));
        scene.outline(play, self.px(1.0), fade(ink, if hot { 0.9 } else { 0.4 }));
        let icon = self.px(14.0);
        self.fonts.draw_icon(
            scene,
            icons::PLAY,
            icon,
            x + self.px(10.0),
            mid - icon * 0.5,
            ink,
        );
        let text_x = x + self.px(30.0);
        let text_w = self.fonts.measure(label, "PLAY");
        if text_x + text_w + self.px(6.0) < play.right() {
            self.fonts.draw(scene, label, text_x, base, "PLAY");
            let x0 = text_x + text_w + self.px(12.0);
            let width = play.right() - x0 - self.px(10.0);
            let peaks = waveform(i);
            if width >= peaks.len() as f32 * self.px(1.5) && !peaks.is_empty() {
                let step = width / peaks.len() as f32;
                let color = if hot {
                    ink
                } else {
                    surface::mix(ink, self.surface.signal, 0.55)
                };
                for (j, peak) in peaks.iter().enumerate() {
                    let a = (peak * self.px(10.0)).max(self.px(0.5));
                    scene.vline(x0 + step * j as f32, mid - a, a * 2.0, step * 0.66, color);
                }
            }
        }
        self.settings_hits.push((play, Hit::Play(i)));

        for (x, text, value) in [(left, "ON", true), (right, "OFF", false)] {
            let r = Rect::new(x, top, layout.option_width, h);
            let selected = enabled == value;
            if selected {
                scene.rect(r, ink);
            } else {
                if r.contains(self.mouse.0, self.mouse.1) {
                    scene.rect(r, fade(ink, 0.08));
                }
                scene.outline(r, self.px(1.0), fade(ink, 0.45));
            }
            let style = Style {
                color: if selected { self.on_fill(ink) } else { ink },
                ..label
            };
            let x = r.x + (r.w - self.fonts.measure(style, text)) * 0.5;
            self.fonts.draw(scene, style, x.round(), base, text);
            self.settings_hits.push((r, Hit::SoundEvent(i, value)));
        }
    }
}
