//! One theme gallery. The destination changes the action and checkmarks,
//! never the order or IDs of saved themes.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeTarget {
    Current,
    Light,
    Dark,
    Footer,
}

impl ThemeTarget {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Current => "APPLY NOW",
            Self::Light => "SYSTEM LIGHT",
            Self::Dark => "SYSTEM DARK",
            Self::Footer => "FOOTER",
        }
    }
}

impl App {
    pub(super) fn theme_settings(&self) -> Vec<(String, Control)> {
        use Control::*;
        use ThemeTarget::*;
        let target = self.theme_target;
        let follow = self.behavior.follow_os_theme;
        let light = self.system_themes.choice(false).name;
        let dark = self.system_themes.choice(true).name;
        let themes = crate::themes::all();
        let footer = if target == Footer {
            self.footer_theme_names()
        } else {
            Vec::new()
        };
        let mut rows = vec![
            (
                "APPEARANCE".into(),
                Choice(vec![
                    ("FIXED".into(), Hit::ThemePinned, !follow),
                    ("FOLLOW SYSTEM".into(), Hit::Theme(None), follow),
                ]),
            ),
            (
                "".into(),
                Info(if follow {
                    format!("Light uses {light} and dark uses {dark}.")
                } else {
                    format!("Keep this theme when the system changes appearance.")
                }),
            ),
            (
                "".into(),
                Choice(
                    [Current, Light, Dark, Footer]
                        .map(|t| (t.label().into(), Hit::ThemeTarget(t), target == t))
                        .to_vec(),
                ),
            ),
        ];
        let hint = match target {
            Current => "Select a theme to apply its colors, fonts, frame and motion in Fixed mode.".into(),
            Light | Dark => {
                let (mode, name) = if target == Dark { ("dark", &dark) } else { ("light", &light) };
                if follow { format!("Choose the theme for {mode} mode. Currently set to {name}.") } else { format!("System {mode} is set to {name}. Enable Follow system to use this choice.") }
            }
            Footer => "Select the themes you want in the footer. This leaves your current theme unchanged.".into(),
        };
        rows.push(("".into(), Info(hint)));
        let mut cards = Vec::new();
        for (index, mut theme) in themes.into_iter().enumerate() {
            let (hit, selected) = match target {
                Current => {
                    let selected = theme.name == self.preset_name;
                    if theme.port && selected {
                        let ink =
                            self.theme_edit.source_mode(self.theme.mode) == nus_render::Mode::Ink;
                        theme.prefers_ink = ink;
                        rows.push((
                            "COLOR VARIANT".into(),
                            Choice(vec![
                                ("LIGHT".into(), Hit::ThemeVariant(false), !ink),
                                ("DARK".into(), Hit::ThemeVariant(true), ink),
                            ]),
                        ));
                    }
                    (Hit::Preset(index), selected)
                }
                Light | Dark => {
                    let ink = target == Dark;
                    if theme.port {
                        theme.prefers_ink = ink;
                    }
                    if (theme.resolved().mode == nus_render::Mode::Ink) != ink {
                        continue;
                    }
                    let assigned = if ink { &dark } else { &light };
                    (Hit::SystemTheme(ink, index), &theme.name == assigned)
                }
                Footer => (Hit::FooterTheme(index), footer.contains(&theme.name)),
            };
            let t = theme.resolved();
            cards.push(studio::Sample {
                name: theme.name,
                paper: t.paper,
                ink: t.ink,
                accent: theme.surface.signal,
                palette: studio::palette(&t),
                hit,
                selected,
            });
        }
        if target == Footer {
            rows.push((
                "".into(),
                Buttons(vec![(
                    "RESET FOOTER SHORTCUTS".into(),
                    icons::UNDO,
                    Hit::FooterDefaults,
                )]),
            ));
        }
        rows.push(("".into(), Cards(cards)));
        let imports = crate::theme_edit::imports();
        rows.push((
            "THEME FILES".into(),
            Buttons(vec![
                (
                    "SAVE CURRENT AS A COPY".into(),
                    icons::PLUS,
                    Hit::SavePreset,
                ),
                ("OPEN THEMES FOLDER".into(), icons::FOLDER, Hit::OpenThemes),
            ]),
        ));
        rows.push(("".into(), Info("Add a Ghostty, Windows Terminal, VS Code or Base16 palette to the themes folder to import its colors.".into())));
        if !imports.is_empty() {
            rows.push((
                "IMPORT COLORS".into(),
                Choice(
                    imports
                        .into_iter()
                        .enumerate()
                        .map(|(k, i)| (format!("{} · {}", i.name, i.format), Hit::Import(k), false))
                        .collect(),
                ),
            ));
        }
        rows
    }
}
