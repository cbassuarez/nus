//! A miniature Home, rendered inside Start settings. Use Home's artwork and
//! contrast tokens, but never open a pane or populate it with personal history.
use crate::app::{fade, App};
use crate::art::{Art, Backdrop, Cmd, Env};
use crate::home_contrast::{Palette, ART_FOOTER_WEIGHT};
use crate::prompt::{Config, Source};
use crate::settings::{art_preview_view_id, HomeLook};
use nus_render::text::icons;
use nus_render::{Rect, Scene, Style};

/// Reflect the configured Home sources without collecting real commands,
/// sessions, browser history or projects in a settings draw.
pub(super) fn sample_rows(config: &Config) -> impl Iterator<Item = &'static str> + '_ {
    config
        .sources
        .iter()
        .filter(|s| s.home)
        .flat_map(move |s| {
            let rows: &'static [&str] = match s.source {
                Source::Web => &["Search the web", "Visit a website"],
                Source::Saved if config.saved_library => &["Saved commands"],
                Source::Shell => &["New terminal"],
                Source::Assistants => &["Ask an assistant"],
                Source::Layouts => &["Saved layouts"],
                Source::Settings => &["Settings"],
                _ => &[],
            };
            rows.iter().copied().take(s.count.max(1) as usize)
        })
        .take(config.home_limit as usize)
}

/// The real Brain script needs a tree to draw. Opening a preview should
/// neither expose local process names nor start a background sampler.
fn sample_tree() -> crate::procs::Shared {
    use crate::procs::{Proc, Sample, Shared};
    use std::sync::{Arc, Mutex, OnceLock};
    static TREE: OnceLock<Shared> = OnceLock::new();
    TREE.get_or_init(|| {
        let mut procs = Vec::new();
        for (root, name) in [(1, "system"), (101, "nus"), (201, "explorer")] {
            for i in 0..24 {
                let name = if i == 0 {
                    name
                } else {
                    ["worker", "audio", "display", "render"][(i % 4) as usize]
                };
                procs.push(Proc {
                    pid: root + i,
                    ppid: if i == 0 { 0 } else { root + (i - 1) / 4 },
                    name: name.into(),
                    cpu: ((root + i * 7) % 23) as f32,
                    mem: (32 + 3 * i) as f32,
                    threads: 4,
                });
            }
        }
        Arc::new(Mutex::new(Sample {
            threads: 4 * procs.len() as u32,
            procs,
            taken: Some(crate::clock::now()),
            ..Default::default()
        }))
    })
    .clone()
}

impl App {
    fn start_icon(&mut self, scene: &mut Scene, rect: Rect, progress: f32) {
        // The live splash and plate share a single texture. Keep the smaller
        // preview in the settings icon cache so it cannot evict their frame.
        let bind = self.pic_icon((rect.w.round() as u32).clamp(32, 512), progress);
        let outer = scene.clip();
        scene.texture(
            rect,
            bind,
            Some(outer.map_or(rect, |clip| rect.intersect(&clip))),
        );
        scene.layer(outer);
    }

    pub(super) fn draw_start_logo(&mut self, scene: &mut Scene, r: Rect, progress: f32) {
        scene.rect(r, self.paper());
        let d = (r.h.min(r.w) * 0.26).round();
        let rect = Rect::new(
            (r.x + (r.w - d) * 0.5).round(),
            (r.y + (r.h - d) * 0.48).round(),
            d,
            d,
        );
        self.start_icon(
            scene,
            rect,
            if self.motion.reduced() {
                1.0
            } else {
                crate::plate::swoosh(progress)
            },
        );
    }

    fn start_art(&mut self, scene: &mut Scene, r: Rect, line: Rect, rows: f32) -> Palette {
        let key = &self.behavior.home_art;
        // Give the art the same logical canvas as a full-size Home. Supply
        // the actual prompt bounds so the artwork can flow around its rows.
        let scale = r.w / self.px(1280.0);
        let env = Env {
            view_id: art_preview_view_id(key),
            w: r.w / scale,
            h: r.h / scale,
            line: [
                (line.x - r.x) / scale,
                (line.y - r.y) / scale,
                line.w / scale,
                line.h / scale,
            ],
            rows: rows / scale,
            face: if self.theme.mode == nus_render::Mode::Ink {
                "ink".into()
            } else {
                "paper".into()
            },
            paper: self.paper(),
            ink: self.theme.ink,
            dim: self.theme.dim,
            tint: self.theme.tint,
            signal: self.surface.signal,
            signals: self.theme_edit.art,
            scale: self.scale,
            place: self.place(),
            // Use the illustrated sky. weather::sample also schedules refreshes.
            procs: (key == "brain").then(sample_tree),
            ..Default::default()
        };
        let reduced = self.motion.reduced();
        let art = self
            .art_previews
            .entry(key.clone())
            .or_insert_with(|| Art::open(key));
        art.tend();
        let mut commands = if reduced {
            art.frame_at(env, 8.0)
        } else {
            art.frame(env)
        };
        let backdrop = art.backdrop;
        let mut sky = false;
        let mut space = false;
        for cmd in &mut commands {
            match cmd {
                Cmd::Atmosphere(_, params, ..) => {
                    // Home applies one reading veil across all artwork.
                    params.reading_strength = 0.0;
                    sky = true;
                }
                Cmd::Space(..) => space = true,
                _ => {}
            }
        }
        let commands = self.draw_art_cmds_scaled(scene, r, commands, scale);
        let key = &self.behavior.home_art;
        self.art_previews
            .get_mut(key)
            .unwrap()
            .recycle_commands(commands);
        if !reduced && !space && key != "brain" {
            if sky {
                self.request_sky_frame();
            } else {
                self.request_art_frame();
            }
        }
        let seed = backdrop.foreground(self.theme.mode, self.theme.ink, self.paper());
        Palette::for_art(
            backdrop,
            self.paper(),
            seed,
            self.theme.dim,
            self.surface.signal,
        )
    }

    pub(super) fn draw_start_home(&mut self, scene: &mut Scene, r: Rect) {
        if r.w < 1.0 || r.h < 1.0 {
            return;
        }
        let paper = self.paper();
        scene.rect(r, paper);
        let look = self.behavior.home_look;
        let plate = look == HomeLook::Plate;
        let cfg = &self.behavior.prompt;
        let em = (r.w * 0.026).clamp(self.px(9.0), self.px(14.0)).round();
        let width = r.w * if cfg.wide { 0.84 } else { 0.64 };
        let x = (r.x + (r.w - width) * 0.5).round();
        let y = (r.y
            + r.h
                * if plate {
                    0.48
                } else if cfg.top {
                    0.20
                } else {
                    0.38
                })
        .round();
        let line = Rect::new(x, y - 1.2 * em, width, 1.8 * em);
        let step = em * if cfg.compact { 1.32 } else { 1.65 };
        let hints = cfg.hints && r.h > em * 10.0 && !crate::private::enabled();
        let foot = Rect::new(
            x,
            r.bottom() - em * 2.1,
            width,
            if hints { em * 1.3 } else { 0.0 },
        );
        let max_rows = if plate {
            0
        } else {
            (((foot.y - line.bottom()) / step).floor() as usize).min(4)
        };
        let rows = sample_rows(cfg).take(max_rows).count();
        let row_extent = rows as f32 * step;
        let reading = Rect::new(x, line.y, width, line.h + row_extent).inset(-em * 0.5);
        let palette = if look == HomeLook::Art {
            self.start_art(scene, r, line, row_extent)
        } else {
            Palette::new(
                Backdrop::Theme,
                paper,
                self.theme.ink,
                self.theme.dim,
                self.surface.signal,
            )
        };
        if look == HomeLook::Art || palette.surface != paper {
            scene.reading_fields_weighted(
                [(reading, em * 2.8, 1.0), (foot, em, ART_FOOTER_WEIGHT)],
                palette.veil,
            );
        }
        if plate {
            let d = (r.h * 0.30).min(r.w * 0.4).min(y - r.y - 1.8 * em).round();
            if d > 0.0 {
                self.start_icon(
                    scene,
                    Rect::new((r.x + (r.w - d) * 0.5).round(), y - d - 1.8 * em, d, d),
                    1.0,
                );
            }
        }
        let hint = Style {
            font: self.f.ui,
            px: em,
            tracking: 0.0,
            color: palette.primary,
        };
        self.fonts
            .draw_icon(scene, icons::SEARCH, em, x, y - em * 0.85, hint.color);
        let text_x = x + em * 1.8;
        let room = (width - em * 1.8).max(0.0);
        let hint_text = self.fit(hint, "Search the web or enter a URL", room);
        self.fonts.draw(scene, hint, text_x, y, &hint_text);
        scene.hline(
            x,
            y + em * 0.45,
            width,
            (em * 0.075).max(1.0),
            fade(hint.color, 0.6),
        );
        let small = Style {
            px: (em * 0.84).round(),
            color: palette.secondary,
            ..hint
        };
        for (i, title) in sample_rows(&self.behavior.prompt).take(rows).enumerate() {
            let base = line.bottom() + (i as f32 + 0.84) * step;
            self.fonts.draw_icon(
                scene,
                icons::FORWARD,
                small.px,
                x,
                base - small.px * 0.86,
                small.color,
            );
            let shown = self.fit(small, title, room);
            self.fonts.draw(scene, small, text_x, base, &shown);
        }
        if hints {
            let icons = [
                icons::GLOBE,
                icons::TERMINAL,
                icons::ASSISTANT,
                icons::CARET_DOWN,
            ];
            let n = if rows > 0 { 4 } else { 3 };
            let gap = (em * 2.3).min(width / n as f32);
            let start = r.x + (r.w - gap * (n - 1) as f32 - em) * 0.5;
            for (i, icon) in icons.into_iter().take(n).enumerate() {
                self.fonts.draw_icon(
                    scene,
                    icon,
                    em,
                    start + gap * i as f32,
                    foot.y,
                    palette.secondary,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::Preset;

    #[test]
    fn preview_respects_prompt_visibility_without_echoing_history() {
        let mut cfg = Config::preset(Preset::Mixed);
        cfg.saved.push("private draft".into());
        cfg.saved_library = false;
        cfg.sources
            .iter_mut()
            .find(|s| s.source == Source::Web)
            .unwrap()
            .count = 1;
        assert_eq!(
            sample_rows(&cfg).collect::<Vec<_>>(),
            ["Search the web", "New terminal"]
        );
        cfg.home_limit = 1;
        assert_eq!(sample_rows(&cfg).collect::<Vec<_>>(), ["Search the web"]);
        assert_eq!(sample_rows(&Config::preset(Preset::Minimal)).count(), 0);
    }
}
