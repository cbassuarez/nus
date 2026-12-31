//! Pick a destination without sending the draft or changing the terminal.
use super::*;
use winit::keyboard::{Key, NamedKey};

pub(super) struct Chooser {
    // Freeze both order and configuration for the lifetime of the menu.
    choices: Vec<Backend>,
    index: usize,
    prior_scroll: f32,
    reveal: bool,
}

impl Chooser {
    fn new(choices: Vec<Backend>, selected: &str, prior_scroll: f32) -> Self {
        let index = choices
            .iter()
            .position(|b| b.name == selected)
            .map_or(0, |i| i + 1);
        Self {
            choices,
            index,
            prior_scroll,
            reveal: true,
        }
    }

    fn resolve(&self, index: usize, available: &[Backend]) -> Option<String> {
        if index == 0 {
            let first = self.choices.iter().find(|b| b.automatic())?;
            return (available.iter().find(|b| b.automatic()) == Some(first)).then(String::new);
        }
        let choice = self.choices.get(index - 1)?;
        (available.iter().find(|b| b.name == choice.name) == Some(choice))
            .then(|| choice.name.clone())
    }

    fn first(&self) -> usize {
        usize::from(!self.choices.iter().any(Backend::automatic))
    }
}

impl Backend {
    fn picker_detail(&self) -> String {
        if let Some(c) = &self.connection {
            if !c.url.is_empty() {
                let target = if c.local() { "Loopback" } else { "Remote" };
                let host = url::Url::parse(&c.url)
                    .ok()
                    .map(|u| u[url::Position::BeforeHost..url::Position::AfterPort].to_string())
                    .unwrap_or_default();
                return format!("{target} · {host}");
            }
            return if c.legacy {
                "Command · assistants.json"
            } else {
                "Saved command"
            }
            .into();
        }
        match self.name.as_str() {
            "ollama" if is_local(self) => "Ollama · local server",
            "custom" => "Command · NUS_ASK_CMD",
            "anthropic api" => "Remote · Anthropic API",
            _ => "Command line · provider account",
        }
        .into()
    }
}

impl Ask {
    pub(super) fn close_chooser(&mut self) {
        if let Some(c) = self.chooser.take() {
            self.scroll = c.prior_scroll;
            self.hits.clear();
            self.focus = true;
        }
    }
}

impl App {
    pub(super) fn open_ask_picker(&mut self) {
        let all = backends_for(&self.behavior.assistants);
        if all.is_empty() {
            self.open_connections();
            return;
        }
        let selected = self.behavior.ask_backend.clone();
        let Some(ask) = self.ask_term().and_then(|t| t.ask.as_mut()) else {
            return;
        };
        let mut picker = Chooser::new(all, &selected, ask.scroll);
        picker.index = picker.index.max(picker.first());
        ask.chooser = Some(picker);
        ask.focus = true;
        ask.hits.clear();
        ask.scroll = 0.;
        self.dirty = true;
    }

    pub(super) fn select_ask_backend(&mut self, i: usize) {
        let available = backends_for(&self.behavior.assistants);
        let Some(ask) = self.ask_term().and_then(|t| t.ask.as_mut()) else {
            return;
        };
        let selection = ask.chooser.as_ref().and_then(|c| c.resolve(i, &available));
        ask.close_chooser();
        if let Some(destination) = selection {
            if self.behavior.ask_backend != destination {
                self.set_ask_destination(destination);
                self.save_prefs();
            }
        } else {
            self.notice_problem(
                "Connections changed",
                "Open the list to choose again. Your draft is still here.",
            );
        }
        self.dirty = true;
    }

    pub(super) fn ask_picker_key(&mut self, key: &crate::app::KeyIn) {
        let Some(ask) = self.ask_term().and_then(|t| t.ask.as_mut()) else {
            return;
        };
        let Some(c) = ask.chooser.as_mut() else {
            return;
        };
        let first = c.first();
        let last = c.choices.len();
        c.reveal = true;
        match key.logical_key {
            Key::Named(NamedKey::ArrowUp) => c.index = c.index.saturating_sub(1).max(first),
            Key::Named(NamedKey::ArrowDown) => c.index = (c.index + 1).min(last),
            Key::Named(NamedKey::Home) => c.index = first,
            Key::Named(NamedKey::End) => c.index = last,
            Key::Named(NamedKey::Enter) if !key.repeat => {
                let index = c.index;
                self.select_ask_backend(index);
                return;
            }
            Key::Named(NamedKey::Escape) => ask.close_chooser(),
            _ => return,
        }
        self.dirty = true;
    }

    pub(super) fn draw_ask_picker(&mut self, scene: &mut Scene, ask: &mut Ask, pr: Rect) {
        let c = ask.chooser.as_mut().unwrap();
        let ink = self.theme.ink;
        let pad = self.px(12.);
        let x = pr.x + pad;
        let width = (pr.w - 2. * pad).max(1.);
        let heading = Style {
            font: self.f.wordmark,
            px: self.px(20.),
            color: ink,
            tracking: 0.,
        };
        self.fonts
            .draw(scene, heading, x, pr.y + self.px(25.), "ask with");
        let top = pr.y + self.px(38.);
        let h = self.px(49.);
        let button_y = pr.bottom() - self.px(39.);
        let gap = self.px(6.);
        let w = (width - gap) / 2.;
        self.delivery_button(
            scene,
            &mut ask.hits,
            Rect::new(x, button_y, w, self.px(27.)),
            "Back",
            "Keep the current default · Esc",
            AskHit::CancelBackend,
            false,
        );
        self.delivery_button(
            scene,
            &mut ask.hits,
            Rect::new(x + w + gap, button_y, w, self.px(27.)),
            "Setup",
            "Manage connections",
            AskHit::Connections,
            false,
        );
        let view = Rect::new(x, top, width, (button_y - gap - top).max(0.));
        let first = c.first();
        let count = c.choices.len() + 1 - first;
        let total = count as f32 * h;
        if c.reveal {
            let start = (c.index - first) as f32 * h;
            ask.scroll = ask.scroll.min(start).max(start + h - view.h);
            c.reveal = false;
        }
        ask.scroll = ask.scroll.clamp(0., (total - view.h).max(0.));
        let name_style = self.ui();
        let detail_style = Style {
            color: self.theme.dim,
            tracking: 0.,
            ..self.label()
        };
        let check = self.px(13.);
        let (mx, my) = self.mouse;
        scene.layer(Some(view));
        for i in first..=c.choices.len() {
            let y = top + (i - first) as f32 * h - ask.scroll;
            if y >= view.bottom() {
                break;
            }
            if y + h <= top {
                continue;
            }
            let (name, detail, current) = if i == 0 {
                let Some(auto) = c.choices.iter().find(|b| b.automatic()) else {
                    continue;
                };
                (
                    "Automatic".into(),
                    format!("Currently · {}", auto.display()),
                    self.behavior.ask_backend.is_empty(),
                )
            } else {
                let b = &c.choices[i - 1];
                (
                    b.display(),
                    b.picker_detail(),
                    self.behavior.ask_backend == b.name,
                )
            };
            let hit = Rect::new(
                x,
                y.max(top),
                width,
                (y + h).min(view.bottom()) - y.max(top),
            );
            if hit.contains(mx, my) || i == c.index {
                scene.rect(hit, self.theme.tint);
            }
            if i == c.index {
                scene.vline(x, y, h, self.px(2.), self.surface.signal);
            }
            let label_x = x + self.px(9.);
            let room = (width - self.px(36.)).max(0.);
            let label = self.fit_as_is(name_style, name.clone(), room);
            let sub = self.fit_as_is(detail_style, detail.clone(), room);
            self.fonts
                .draw_as_is(scene, name_style, label_x, y + self.px(19.), &label);
            self.fonts
                .draw_as_is(scene, detail_style, label_x, y + self.px(37.), &sub);
            if current {
                self.fonts.draw_icon(
                    scene,
                    nus_render::text::icons::CHECK,
                    check,
                    view.right() - check - self.px(6.),
                    y + (h - check) / 2.,
                    ink,
                );
            }
            if hit.contains(mx, my) {
                self.tip_words(hit, &format!("Use {name} for Ask · {detail}"));
            }
            scene.hline(x, y + h - self.px(1.), width, self.px(1.), fade(ink, 0.12));
            ask.hits.push((hit, AskHit::SelectBackend(i)));
        }
        if total > view.h {
            scene.vline(
                view.right() + self.px(4.),
                top + view.h * ask.scroll / total,
                view.h * view.h / total,
                self.px(2.),
                self.theme.dim,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn backend(name: &str) -> Backend {
        Backend {
            name: name.into(),
            how: "cmd".into(),
            program: None,
            model: "v1".into(),
            connection: None,
        }
    }
    #[test]
    fn stale_row_cannot_select_a_replacement_or_new_automatic_target() {
        let a = backend("one");
        let b = backend("two");
        let choice = Chooser::new(vec![a.clone(), b.clone()], "two", 15.);
        assert_eq!(choice.index, 2);
        assert_eq!(
            choice.resolve(2, &[b.clone(), a.clone()]),
            Some("two".into())
        );
        assert_eq!(choice.resolve(0, &[b.clone(), a.clone()]), None);
        assert_eq!(
            choice.resolve(
                2,
                &[Backend {
                    model: "changed".into(),
                    ..b
                }]
            ),
            None
        );
        assert_eq!(choice.resolve(1, &[]), None);
    }
}
