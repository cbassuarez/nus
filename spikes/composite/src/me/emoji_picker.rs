//! The avatar chooser is part of the profile card. Its search field has
//! the same text editing and IME handling as the other fields. A query
//! never changes the profile until a result is chosen.
use super::*;

fn single_emoji(text: &str) -> bool {
    // Unicode's Emoji property includes plain ASCII digits for keycaps.
    static EMOJI: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^\p{Emoji}").unwrap());
    text.graphemes(true).count() == 1
        && EMOJI.is_match(text)
        && (!text.starts_with(|c: char| c.is_ascii()) || text.ends_with('\u{20e3}'))
}

struct Group {
    title: &'static str,
    entries: &'static [(&'static str, &'static str)],
}

const GROUPS: &[Group] = &[
    Group {
        title: "Faces",
        entries: &[
            ("🙂", "Smile"),
            ("😀", "Grin"),
            ("😂", "Laughing tears"),
            ("🥹", "Happy tears"),
            ("😍", "Heart eyes"),
            ("😎", "Sunglasses"),
            ("🥳", "Party face"),
            ("🤩", "Star eyes"),
            ("😇", "Angel"),
            ("🥰", "In love"),
            ("😉", "Wink"),
            ("😘", "Kiss"),
            ("🤗", "Hug"),
            ("🤔", "Thinking"),
            ("🤓", "Nerd glasses"),
            ("😴", "Sleeping"),
            ("😬", "Grimace"),
            ("🥺", "Pleading"),
            ("😱", "Scream"),
            ("🤯", "Mind blown"),
            ("🫠", "Melting"),
            ("😈", "Devil"),
            ("👻", "Ghost"),
            ("🤖", "Robot"),
        ],
    },
    Group {
        title: "People",
        entries: &[
            ("👋", "Wave"),
            ("✌️", "Peace"),
            ("👍", "Thumbs up"),
            ("🫶", "Heart hands"),
            ("🙌", "Celebrate"),
            ("👏", "Applause"),
            ("💪", "Strong"),
            ("🤝", "Handshake"),
            ("🧑‍💻", "Developer"),
            ("👩🏾‍💻", "Woman developer"),
            ("👨🏻‍💻", "Man developer"),
            ("🧑🏿‍🚀", "Astronaut"),
            ("👩‍🎨", "Artist"),
            ("👩🏽‍🔬", "Scientist"),
            ("👨‍🍳", "Chef"),
            ("🧑‍🎤", "Singer"),
            ("🥷", "Ninja"),
            ("🧙", "Wizard"),
            ("🧚", "Fairy"),
            ("🧜‍♀️", "Mermaid"),
            ("🦸", "Superhero"),
            ("👑", "Crown"),
            ("👩‍👧‍👧", "Family"),
            ("🕵️", "Detective"),
        ],
    },
    Group {
        title: "Animals",
        entries: &[
            ("🦊", "Fox"),
            ("🐱", "Cat"),
            ("🐶", "Dog"),
            ("🐼", "Panda"),
            ("🐸", "Frog"),
            ("🐻", "Bear"),
            ("🐨", "Koala"),
            ("🐰", "Rabbit"),
            ("🦁", "Lion"),
            ("🐯", "Tiger"),
            ("🐮", "Cow"),
            ("🐷", "Pig"),
            ("🦄", "Unicorn"),
            ("🦉", "Owl"),
            ("🐧", "Penguin"),
            ("🦋", "Butterfly"),
            ("🐝", "Bee"),
            ("🐙", "Octopus"),
            ("🐳", "Whale"),
            ("🦈", "Shark"),
            ("🐢", "Turtle"),
            ("🦖", "Dinosaur"),
            ("🐉", "Dragon"),
            ("🦝", "Raccoon"),
        ],
    },
    Group {
        title: "Nature",
        entries: &[
            ("🌱", "Seedling"),
            ("🌿", "Herb"),
            ("🌵", "Cactus"),
            ("🌲", "Pine tree"),
            ("🌴", "Palm tree"),
            ("🍁", "Maple leaf"),
            ("🌷", "Tulip"),
            ("🌻", "Sunflower"),
            ("🌹", "Rose"),
            ("🌸", "Cherry blossom"),
            ("🍄", "Mushroom"),
            ("🍀", "Clover"),
            ("🌎", "Earth"),
            ("🌙", "Crescent moon"),
            ("☀️", "Sun"),
            ("⭐", "Star"),
            ("✨", "Sparkles"),
            ("☁️", "Cloud"),
            ("⚡", "Lightning"),
            ("🔥", "Fire"),
            ("❄️", "Snow"),
            ("🌈", "Rainbow"),
            ("🌊", "Wave"),
            ("🪐", "Saturn"),
        ],
    },
    Group {
        title: "Food",
        entries: &[
            ("🍎", "Apple"),
            ("🍓", "Strawberry"),
            ("🍑", "Peach"),
            ("🍒", "Cherries"),
            ("🍊", "Orange"),
            ("🍋", "Lemon"),
            ("🍉", "Watermelon"),
            ("🍌", "Banana"),
            ("🥑", "Avocado"),
            ("🥕", "Carrot"),
            ("🥐", "Croissant"),
            ("🍞", "Bread"),
            ("🍕", "Pizza"),
            ("🍔", "Burger"),
            ("🍟", "Fries"),
            ("🌮", "Taco"),
            ("🍣", "Sushi"),
            ("🍜", "Ramen"),
            ("🍩", "Donut"),
            ("🍪", "Cookie"),
            ("🍰", "Cake"),
            ("🍦", "Ice cream"),
            ("☕", "Coffee"),
            ("🧋", "Bubble tea"),
        ],
    },
    Group {
        title: "Travel",
        entries: &[
            ("🚀", "Rocket"),
            ("🛸", "Flying saucer"),
            ("✈️", "Airplane"),
            ("🚲", "Bicycle"),
            ("🛵", "Scooter"),
            ("🚗", "Car"),
            ("🚂", "Train"),
            ("⛵", "Sailboat"),
            ("🚁", "Helicopter"),
            ("🛶", "Canoe"),
            ("🎢", "Roller coaster"),
            ("🚦", "Traffic light"),
            ("🏠", "House"),
            ("🏰", "Castle"),
            ("🏙️", "City"),
            ("🏔️", "Mountains"),
            ("🌋", "Volcano"),
            ("🏖️", "Beach"),
            ("⛺", "Tent"),
            ("🌉", "Bridge"),
            ("🌌", "Milky way"),
            ("🧭", "Compass"),
            ("🗺️", "Map"),
            ("🛰️", "Satellite"),
        ],
    },
    Group {
        title: "Play",
        entries: &[
            ("⚽", "Soccer"),
            ("🏀", "Basketball"),
            ("🏈", "Football"),
            ("⚾", "Baseball"),
            ("🎾", "Tennis"),
            ("🎱", "Eight ball"),
            ("🛹", "Skateboard"),
            ("🏄", "Surfing"),
            ("🎿", "Skis"),
            ("🎯", "Target"),
            ("🎲", "Dice"),
            ("🧩", "Puzzle"),
            ("🎮", "Video games"),
            ("👾", "Alien"),
            ("🎨", "Paint palette"),
            ("🎬", "Movies"),
            ("📷", "Camera"),
            ("🎧", "Headphones"),
            ("🎤", "Microphone"),
            ("🎸", "Guitar"),
            ("🎹", "Piano"),
            ("🥁", "Drum"),
            ("🎵", "Music"),
            ("🏆", "Trophy"),
        ],
    },
    Group {
        title: "Things",
        entries: &[
            ("💡", "Light bulb"),
            ("💻", "Laptop"),
            ("⌨️", "Keyboard"),
            ("💾", "Floppy disk"),
            ("📚", "Books"),
            ("✏️", "Pencil"),
            ("📝", "Note"),
            ("📌", "Pin"),
            ("✉️", "Letter"),
            ("🔑", "Key"),
            ("🔒", "Lock"),
            ("🛠️", "Tools"),
            ("🔭", "Telescope"),
            ("🔬", "Microscope"),
            ("💎", "Diamond"),
            ("🔮", "Crystal ball"),
            ("🎁", "Gift"),
            ("🎈", "Balloon"),
            ("🧸", "Teddy bear"),
            ("❤️", "Red heart"),
            ("🧡", "Orange heart"),
            ("💛", "Yellow heart"),
            ("💚", "Green heart"),
            ("💙", "Blue heart"),
        ],
    },
];
const COLS: usize = 8;
const PAGE: usize = COLS * 3;

#[derive(Default)]
pub(crate) struct Picker {
    group: usize,
    current: usize,
    pub(super) hovering: bool,
    pub(crate) results: Vec<(String, &'static str)>,
}

impl Picker {
    fn new(previous: &str) -> Self {
        let mut picker = Self::default();
        picker.group = GROUPS
            .iter()
            .position(|g| g.entries.iter().any(|(e, _)| *e == previous))
            .unwrap_or(0);
        picker.search("");
        picker.current = picker
            .results
            .iter()
            .position(|(e, _)| e == previous)
            .unwrap_or(0);
        picker
    }

    pub(super) fn search(&mut self, input: &str) {
        self.current = 0;
        self.results.clear();
        let query = input.trim();
        let lower = query.to_lowercase();
        for (i, group) in GROUPS.iter().enumerate() {
            if query.is_empty() && self.group != i {
                continue;
            }
            for &(emoji, name) in group.entries {
                if query.is_empty()
                    || emoji == query
                    || name.to_lowercase().contains(&lower)
                    || group.title.to_lowercase().contains(&lower)
                {
                    self.results.push((emoji.into(), name));
                }
            }
        }
        // Preserve a pasted flag, family, skin tone or ZWJ sequence even if
        // the curated list does not have that particular variant.
        if self.results.is_empty() && single_emoji(query) {
            self.results.push((query.into(), "Custom emoji"));
        }
    }

    fn shift(&mut self, delta: isize) {
        self.current = self
            .current
            .saturating_add_signed(delta)
            .min(self.results.len().saturating_sub(1));
    }

    pub(crate) fn group_label(group: usize) -> &'static str {
        GROUPS[group].title
    }
    pub(crate) fn selected(&self, hit: CardHit, query: &str) -> bool {
        match hit {
            CardHit::Emoji(i) => self.current == i,
            CardHit::EmojiGroup(i) => query.trim().is_empty() && i == self.group,
            _ => false,
        }
    }
}

impl MeCard {
    pub(super) fn open_emoji(&mut self) {
        self.seed(String::new());
        self.hits.clear();
        let picker = Picker::new(&self.draft_emoji);
        let custom = !picker.results.iter().any(|(e, _)| e == &self.draft_emoji)
            && single_emoji(&self.draft_emoji);
        self.picker = Some(picker);
        if custom {
            self.seed(self.draft_emoji.clone());
        }
    }

    pub(super) fn picker_hit(&mut self, hit: CardHit) {
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        match hit {
            CardHit::Emoji(i) => {
                let Some((value, _)) = picker.results.get(i).cloned() else {
                    return;
                };
                self.picker = None;
                self.choose_emoji(value);
            }
            CardHit::CancelEmoji => {
                self.picker = None;
                self.seed(self.draft_emoji.clone());
            }
            CardHit::EmojiGroup(group) => {
                picker.group = group;
                self.seed(String::new());
            }
            CardHit::EmojiPage(next) => picker.shift(if next {
                PAGE as isize
            } else {
                -(PAGE as isize)
            }),
            _ => return,
        }
        self.hits.clear();
    }

    pub(super) fn picker_key(
        &mut self,
        ev: &crate::app::KeyIn,
        mods: winit::keyboard::ModifiersState,
    ) {
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        picker.hovering = false;
        let index = picker.current;
        let group = picker.group;
        match ev.logical_key {
            WKey::Named(NamedKey::Escape) => self.picker_hit(CardHit::CancelEmoji),
            WKey::Named(NamedKey::Enter) => self.picker_hit(CardHit::Emoji(index)),
            WKey::Named(NamedKey::Tab) => {
                let delta = if mods.shift_key() {
                    GROUPS.len() - 1
                } else {
                    1
                };
                self.picker_hit(CardHit::EmojiGroup((group + delta) % GROUPS.len()));
            }
            WKey::Named(NamedKey::ArrowUp) => picker.shift(-(COLS as isize)),
            WKey::Named(NamedKey::ArrowDown) => picker.shift(COLS as isize),
            WKey::Named(NamedKey::ArrowLeft) if mods.is_empty() => picker.shift(-1),
            WKey::Named(NamedKey::ArrowRight) if mods.is_empty() => picker.shift(1),
            WKey::Named(NamedKey::PageDown) => picker.shift(PAGE as isize),
            WKey::Named(NamedKey::PageUp) => picker.shift(-(PAGE as isize)),
            _ => {
                self.edit(ev, mods);
            }
        }
    }
}

impl App {
    pub(super) fn draw_emoji_picker(&mut self, scene: &mut Scene, r: Rect, pad: f32) {
        let t = self.theme.clone();
        let compact = r.h < self.px(350.0);
        let width = (r.w - pad * 2.0).min(self.px(560.0));
        let x = r.x + (r.w - width) * 0.5;
        let title = Style {
            font: self.f.serif,
            px: self.px(if compact || width < self.px(330.0) {
                20.0
            } else {
                26.0
            }),
            color: t.ink,
            tracking: 0.0,
        };
        let baseline = r.y + self.px(if compact { 29.0 } else { 40.0 });
        let label = self.label_strong();
        let cancel = self.fonts.measure(label, "CANCEL") + self.px(24.0);
        self.me_button(
            scene,
            x + width - cancel,
            baseline,
            "CANCEL",
            false,
            CardHit::CancelEmoji,
        );
        let title_text = self.fit(title, "Choose an emoji", width - cancel - self.px(8.0));
        self.fonts.draw(scene, title, x, baseline, &title_text);
        let mut y = self.me_input(
            scene,
            x,
            baseline + self.px(if compact { 12.0 } else { 18.0 }),
            width,
            "Search emoji",
        );
        y += self.px(if compact { 4.0 } else { 10.0 });
        let gap = self.px(3.0);
        let cw = (width + gap) / COLS as f32;
        let bar = self.px(if compact { 30.0 } else { 40.0 });
        let picker = self.me_card.picker.as_ref().unwrap();
        let group = picker.group;
        let selected = picker.current;
        let start = selected / PAGE * PAGE;
        let count = picker.results.len();
        let end = (start + PAGE).min(count);
        let searching = !self.me_card.input.trim().is_empty();
        let category = if searching {
            "Results"
        } else {
            GROUPS[group].title
        };
        let hovering = picker.hovering;
        let hover = |rect: Rect, mouse: (f32, f32)| hovering && rect.contains(mouse.0, mouse.1);
        for (i, g) in GROUPS.iter().enumerate() {
            let cell = Rect::new(x + cw * i as f32, y, cw - gap, bar);
            let on = i == group && !searching;
            if on || hover(cell, self.mouse) {
                scene.rect(cell, t.tint);
            }
            if on {
                scene.hline(
                    cell.x,
                    cell.bottom() - self.px(3.0),
                    cell.w,
                    self.px(3.0),
                    self.surface.signal,
                );
            }
            let size = (bar - self.px(10.0)).min(cell.w);
            let icon = Rect::new(
                cell.x + (cell.w - size) * 0.5,
                cell.y + (cell.h - size) * 0.5,
                size,
                size,
            );
            self.draw_face(scene, icon, &Face::Emoji(g.entries[0].0.into()), "");
            self.me_card.hits.push((cell, CardHit::EmojiGroup(i)));
        }
        y += bar + self.px(if compact { 17.0 } else { 24.0 });
        let dim = Style {
            color: t.dim,
            ..self.label()
        };
        let mut detail = self
            .me_card
            .picker
            .as_ref()
            .unwrap()
            .results
            .get(selected)
            .map(|e| e.1)
            .unwrap_or("");
        let heading = if count > PAGE {
            format!("{category}  {}–{end} / {count}", start + 1)
        } else {
            category.to_owned()
        };
        self.fonts.draw(scene, label, x, y, &heading);
        let grid_top = y + self.px(if compact { 5.0 } else { 10.0 });
        let grid_bottom = r.bottom() - self.px(if compact && count <= PAGE { 8.0 } else { 48.0 });
        let ch = ((grid_bottom - grid_top) / 3.0).min(cw + self.px(4.0));
        let size = (ch.min(cw) - self.px(8.0)).min(self.px(46.0)).max(1.0);
        if count == 0 {
            let ui = self.ui();
            let message = self.fit(ui, "No matches. Try another search.", width);
            self.fonts
                .draw(scene, ui, x, grid_top + self.px(24.0), &message);
        }
        for i in start..end {
            let (emoji, name) = self.me_card.picker.as_ref().unwrap().results[i].clone();
            let cell = Rect::new(
                x + cw * ((i - start) % COLS) as f32,
                grid_top + ch * ((i - start) / COLS) as f32,
                cw - gap,
                ch - gap,
            );
            if hover(cell, self.mouse) {
                scene.rect(cell, t.tint);
                detail = name;
            }
            if i == selected {
                scene.outline(cell, self.px(m::STRUCTURE), t.ink);
            }
            let icon = Rect::new(
                cell.x + (cell.w - size) * 0.5,
                cell.y + (cell.h - size) * 0.5,
                size,
                size,
            );
            self.draw_face(scene, icon, &Face::Emoji(emoji), "");
            self.me_card.hits.push((cell, CardHit::Emoji(i)));
        }
        let name = self.fit(
            dim,
            detail,
            width - self.fonts.measure(label, &heading) - self.px(14.0),
        );
        self.fonts.draw(
            scene,
            dim,
            x + width - self.fonts.measure(dim, &name),
            y,
            &name,
        );
        let foot = r.bottom() - self.px(18.0);
        if count > PAGE {
            if start > 0 {
                self.me_button(scene, x, foot, "PREVIOUS", false, CardHit::EmojiPage(false));
            }
            if end < count {
                let next = self.fonts.measure(label, "NEXT") + self.px(24.0);
                self.me_button(
                    scene,
                    x + width - next,
                    foot,
                    "NEXT",
                    false,
                    CardHit::EmojiPage(true),
                );
            }
        } else if !compact {
            let hints = [
                "Tab for groups · Arrows to move · Enter to choose",
                "Tab for groups · Enter to choose",
                "Enter to choose",
            ];
            if let Some(hint) = hints
                .into_iter()
                .find(|s| self.fonts.measure(dim, s) <= width)
            {
                self.fonts.draw(scene, dim, x, foot, hint);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_search_accepts_complete_sequences_and_respects_categories() {
        for item in ["🇨🇦", "🏳️‍🌈", "1️⃣", "👨🏼‍🦯"] {
            assert!(single_emoji(item));
        }
        for query in ["", "1", "ず", "🍎🍒", "📕 book"] {
            assert!(!single_emoji(query));
        }
        let mut picker = Picker::new("🌙");
        assert_eq!(picker.results[picker.current].0, "🌙");
        for g in GROUPS {
            assert_eq!(g.entries.len(), PAGE);
            for &(glyph, _) in g.entries {
                assert!(single_emoji(glyph), "{glyph}");
            }
        }
        picker.search("A");
        assert!(picker.results.len() > PAGE);
        picker.shift(PAGE as isize);
        assert_eq!(picker.current, PAGE);
        picker.shift(-1000);
        assert_eq!(picker.current, 0);
    }

    #[test]
    fn custom_choice_survives_reopening_and_confirming() {
        let mut c = MeCard {
            step: Some(Step::Face),
            ..Default::default()
        };
        c.choose_emoji("🇨🇦".into());
        c.open_emoji();
        c.picker_hit(CardHit::Emoji(0));
        assert_eq!(c.face, Face::Emoji("🇨🇦".into()));
    }
}
