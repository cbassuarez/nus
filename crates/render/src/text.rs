//! Fonts, shaping and the glyph atlas. Bundled faces (IBM Plex Mono,
//! Newsreader Italic) plus any system font by family name; every
//! (font, size) pair shares one R8 atlas.

use std::collections::HashMap;

use anyhow::{anyhow, Result};
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::Format;
use swash::FontRef;

use crate::scene::{Color, Instance, Scene};

pub const ATLAS_SIZE: u32 = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FontId(u16);

pub mod bundled {
    pub const PLEX_MONO: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexMono-Regular.ttf");
    pub const PLEX_MONO_MEDIUM: &[u8] =
        include_bytes!("../../../assets/fonts/IBMPlexMono-Medium.ttf");
    pub const PLEX_MONO_SEMIBOLD: &[u8] =
        include_bytes!("../../../assets/fonts/IBMPlexMono-SemiBold.ttf");
    pub const PLEX_MONO_BOLD: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexMono-Bold.ttf");
    pub const PLEX_MONO_ITALIC: &[u8] =
        include_bytes!("../../../assets/fonts/IBMPlexMono-Italic.ttf");
    pub const NEWSREADER_ITALIC: &[u8] =
        include_bytes!("../../../assets/fonts/Newsreader-Italic.ttf");
    pub const NEWSREADER: &[u8] = include_bytes!("../../../assets/fonts/Newsreader.ttf");
}

#[derive(Clone, Copy, Debug)]
pub struct Metrics {
    /// Advance of '0'; the terminal cell width.
    pub advance: f32,
    /// ascent + descent + leading, rounded; the terminal cell height.
    pub line_height: f32,
    pub ascent: f32,
    pub descent: f32,
    /// Baseline offset from the top of a line box.
    pub baseline: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct AtlasGlyph {
    pub uv: [f32; 4],
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

/// How to draw a run of UI text.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub font: FontId,
    pub px: f32,
    pub color: Color,
    /// Extra advance per glyph, in px (caps labels use 0.08em).
    pub tracking: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct ShapedGlyph {
    pub id: u16,
    /// The face that has this glyph: the requested one, or a fallback.
    pub font: FontId,
    /// Byte offset into the shaped text.
    pub cluster: u32,
    pub x_advance: f32,
    pub x_offset: f32,
    pub y_offset: f32,
}

type FontBytes = std::sync::Arc<dyn AsRef<[u8]> + Send + Sync>;
type FontDb = std::rc::Rc<std::cell::RefCell<fontdb::Database>>;
/// A file's bytes while someone still holds them: the cache lends them out
/// and forgets them once the last face is dropped.
type WeakFontBytes = std::sync::Weak<dyn AsRef<[u8]> + Send + Sync>;
type FontFiles = HashMap<std::path::PathBuf, WeakFontBytes>;
thread_local! {
    /// Font files added beside the installed ones (`FontSystem::add_font_dir`).
    static ADDED_FILES: std::cell::RefCell<std::collections::HashSet<std::path::PathBuf>> = Default::default();
    static FONT_DB: std::cell::RefCell<std::rc::Weak<std::cell::RefCell<fontdb::Database>>> = Default::default();
    static FONT_DATA: std::cell::RefCell<FontFiles> = Default::default();
}
fn system_database() -> FontDb {
    FONT_DB.with(|cache| {
        if let Some(db) = cache.borrow().upgrade() {
            return db;
        }
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let db = std::rc::Rc::new(std::cell::RefCell::new(db));
        *cache.borrow_mut() = std::rc::Rc::downgrade(&db);
        db
    })
}
fn face_bytes(db: &mut fontdb::Database, id: fontdb::ID) -> Option<(FontBytes, u32)> {
    let face = db.face(id)?;
    let index = face.index;
    let path = match &face.source {
        fontdb::Source::Binary(data) | fontdb::Source::SharedFile(_, data) => {
            return Some((data.clone(), index))
        }
        fontdb::Source::File(path) => path.clone(),
    };
    // macOS's sealed, read-only system fonts cannot be modified in-place.
    // Mapping these avoids copying the 180 MB Apple Color Emoji collection.
    // Mutable user/third-party files are copied once and shared by weak cache.
    #[cfg(target_os = "macos")]
    if path.starts_with("/System/Library/Fonts") {
        // SAFETY: only immutable files on macOS's sealed system volume above.
        return unsafe { db.make_shared_face_data(id) };
    }
    FONT_DATA.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.retain(|_, v| v.strong_count() > 0);
        if let Some(data) = cache.get(&path).and_then(std::sync::Weak::upgrade) {
            return Some((data, index));
        }
        let data: FontBytes = std::sync::Arc::new(std::fs::read(&path).ok()?);
        cache.insert(path, std::sync::Arc::downgrade(&data));
        Some((data, index))
    })
}

struct Face {
    data: FontBytes,
    index: u32,
    units_per_em: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    font: FontId,
    px_x64: u32,
    id: u16,
}

pub struct FontSystem {
    faces: Vec<Face>,
    scale: ScaleContext,
    glyphs: HashMap<GlyphKey, Option<AtlasGlyph>>,
    shelf_x: u32,
    shelf_y: u32,
    shelf_h: u32,
    /// The atlas ran out of room since the last `reset_atlas_if_full`.
    overflowed: bool,
    /// Bumped each time the atlas starts over: anything holding atlas
    /// coordinates (the grid's row cache) rebuilds when it changes.
    generation: u64,
    /// Pending atlas uploads: (x, y, w, h, data).
    pub uploads: Vec<(u32, u32, u32, u32, Vec<u8>)>,
    db: std::cell::RefCell<Option<FontDb>>,
    icons: HashMap<IconKey, Option<AtlasGlyph>>,
    /// System faces for what the bundled fonts lack — symbols, emoji,
    /// other scripts — loaded the first time a glyph is missing. They
    /// live behind a RefCell so shaping (and measuring) stays `&self`.
    extra: std::cell::RefCell<Vec<Face>>,
    fallbacks: std::cell::RefCell<HashMap<&'static str, FontId>>,
    fallback_chars: std::cell::RefCell<HashMap<char, Option<FontId>>>,
    /// Measured widths by (font, px, tracking, text): the sidebar measures
    /// the same strings every frame. Cold entries are evicted incrementally.
    widths: std::cell::RefCell<crate::cache::Cache<TextKey<std::rc::Rc<str>>, f32>>,
    shaped: std::cell::RefCell<ShapedCache>,
    // Static tracked labels share their case-transformed text across measure/draw.
    labels: std::cell::RefCell<crate::cache::Cache<std::rc::Rc<str>, std::rc::Rc<str>>>,
}

type ShapedCache = crate::cache::Cache<TextKey<std::rc::Rc<str>>, std::sync::Arc<[ShapedGlyph]>>;

// Borrow a compound key without allocating its text. Both forms hash/compare
// the complete font, size, tracking and text identity; eviction stays bounded.
#[derive(Clone, PartialEq, Eq, Hash)]
struct TextKey<S> {
    style: [u32; 3],
    text: S,
}
trait TextIdentity {
    fn parts(&self) -> ([u32; 3], &str);
}
impl<S: AsRef<str>> TextIdentity for TextKey<S> {
    fn parts(&self) -> ([u32; 3], &str) {
        (self.style, self.text.as_ref())
    }
}
impl std::hash::Hash for dyn TextIdentity + '_ {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&self.parts(), state);
    }
}
impl PartialEq for dyn TextIdentity + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}
impl Eq for dyn TextIdentity + '_ {}
impl<'a> std::borrow::Borrow<dyn TextIdentity + 'a> for TextKey<std::rc::Rc<str>> {
    fn borrow(&self) -> &(dyn TextIdentity + 'a) {
        self
    }
}
impl TextKey<&str> {
    fn owned(&self) -> TextKey<std::rc::Rc<str>> {
        TextKey {
            style: self.style,
            text: self.text.into(),
        }
    }
}

enum LabelText {
    Shared(std::rc::Rc<str>),
    Uncached(String),
}
impl AsRef<str> for LabelText {
    fn as_ref(&self) -> &str {
        match self {
            Self::Shared(s) => s,
            Self::Uncached(s) => s,
        }
    }
}

/// Font ids at or above this index the `extra` (fallback) faces.
const EXTRA_BASE: u16 = 0x8000;

/// Families tried, in order, for characters the main font lacks.
#[cfg(target_os = "windows")]
const FALLBACK_FAMILIES: &[&str] = &[
    "Cascadia Mono",
    "Consolas",
    "Segoe UI Symbol",
    "Segoe UI Emoji",
    "Segoe UI",
    "Segoe UI Historic",
    "Microsoft YaHei",
    "Yu Gothic UI",
    "Malgun Gothic",
    "Nirmala UI",
];
#[cfg(target_os = "macos")]
const FALLBACK_FAMILIES: &[&str] = &[
    "Menlo",
    "Apple Symbols",
    "Apple Color Emoji",
    "Helvetica Neue",
    "PingFang SC",
    "Hiragino Sans",
    "Apple SD Gothic Neo",
];
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const FALLBACK_FAMILIES: &[&str] = &[
    "DejaVu Sans Mono",
    "Noto Sans Mono",
    "Noto Sans Symbols2",
    "Noto Sans Symbols",
    "Noto Color Emoji",
    "DejaVu Sans",
    "Noto Sans CJK SC",
    "Noto Sans",
];

impl FontSystem {
    /// Drop reproducible CPU layout caches without invalidating atlas handles.
    pub fn reclaim_caches(&self) {
        self.widths.borrow_mut().clear();
        self.shaped.borrow_mut().clear();
        self.labels.borrow_mut().clear();
    }

    pub fn new() -> FontSystem {
        FontSystem {
            faces: Vec::new(),
            scale: ScaleContext::new(),
            glyphs: HashMap::new(),
            shelf_x: 0,
            shelf_y: 0,
            shelf_h: 0,
            overflowed: false,
            generation: 0,
            uploads: Vec::new(),
            db: std::cell::RefCell::new(None),
            icons: HashMap::new(),
            extra: std::cell::RefCell::new(Vec::new()),
            fallbacks: std::cell::RefCell::new(HashMap::new()),
            fallback_chars: std::cell::RefCell::new(HashMap::new()),
            widths: std::cell::RefCell::new(crate::cache::Cache::new(4096, 4096)),
            shaped: std::cell::RefCell::new(crate::cache::Cache::new(1024, 8192)),
            labels: std::cell::RefCell::new(crate::cache::Cache::new(512, 64 * 1024)),
        }
    }

    /// Run `f` on a face, primary or fallback.
    fn with_face<R>(&self, font: FontId, f: impl FnOnce(&Face) -> R) -> R {
        if font.0 >= EXTRA_BASE {
            let extra = self.extra.borrow();
            f(&extra[(font.0 - EXTRA_BASE) as usize])
        } else {
            f(&self.faces[font.0 as usize])
        }
    }

    fn database(&self) -> FontDb {
        let mut db = self.db.borrow_mut();
        db.get_or_insert_with(system_database).clone()
    }

    /// Load only a family that actually contains this character. In particular,
    /// one missing symbol must not eagerly load every CJK and emoji collection.
    fn fallback_for(&self, ch: char) -> Option<FontId> {
        if let Some(found) = self.fallback_chars.borrow().get(&ch) {
            return *found;
        }
        let database = self.database();
        let mut result = None;
        for &family in FALLBACK_FAMILIES {
            if let Some(&font) = self.fallbacks.borrow().get(family) {
                if self.with_swash(font, |f| f.charmap().map(ch) != 0) {
                    result = Some(font);
                    break;
                }
                continue;
            }
            let mut db = database.borrow_mut();
            let Some(id) = db.query(&fontdb::Query {
                families: &[fontdb::Family::Name(family)],
                ..Default::default()
            }) else {
                continue;
            };
            let covers = db
                .with_face_data(id, |data, index| {
                    FontRef::from_index(data, index as usize)
                        .is_some_and(|f| f.charmap().map(ch) != 0)
                })
                .unwrap_or(false);
            if !covers {
                continue;
            }
            let Some((data, index)) = face_bytes(&mut db, id) else {
                continue;
            };
            let Some(font) = FontRef::from_index(data.as_ref().as_ref(), index as usize) else {
                continue;
            };
            let units_per_em = font.metrics(&[]).units_per_em as f32;
            let mut extra = self.extra.borrow_mut();
            let id = FontId(EXTRA_BASE + extra.len() as u16);
            extra.push(Face {
                data,
                index,
                units_per_em,
            });
            self.fallbacks.borrow_mut().insert(family, id);
            result = Some(id);
            break;
        }
        let mut cache = self.fallback_chars.borrow_mut();
        if cache.len() >= 4096 {
            cache.clear();
        }
        cache.insert(ch, result);
        result
    }

    pub fn load_bytes(&mut self, data: &'static [u8], index: u32) -> Result<FontId> {
        self.load_data(std::borrow::Cow::Borrowed(data), index)
    }

    fn load_data(&mut self, data: std::borrow::Cow<'static, [u8]>, index: u32) -> Result<FontId> {
        self.load_shared(std::sync::Arc::new(data), index)
    }

    fn load_shared(&mut self, data: FontBytes, index: u32) -> Result<FontId> {
        rustybuzz::Face::from_slice(data.as_ref().as_ref(), index)
            .ok_or_else(|| anyhow!("bad font"))?;
        let font = FontRef::from_index(data.as_ref().as_ref(), index as usize)
            .ok_or_else(|| anyhow!("bad font"))?;
        let units_per_em = font.metrics(&[]).units_per_em as f32;
        self.faces.push(Face {
            data,
            index,
            units_per_em,
        });
        Ok(FontId((self.faces.len() - 1) as u16))
    }

    /// Load a system font by family name, or fall back to `fallback`.
    pub fn load_system(&mut self, family: &str, fallback: FontId) -> FontId {
        self.load_system_weight(family, 400, fallback)
    }

    /// The fonts in `dir` (.ttf, .otf, .ttc, .otc), beside the installed
    /// ones: from then on they are listed and loaded like them. A file
    /// already added is not read again. Returns how many files were new.
    pub fn add_font_dir(&self, dir: &std::path::Path) -> usize {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return 0;
        };
        let mut files: Vec<std::path::PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    matches!(
                        e.to_ascii_lowercase().as_str(),
                        "ttf" | "otf" | "ttc" | "otc"
                    )
                })
            })
            .collect();
        files.retain(|p| ADDED_FILES.with(|seen| seen.borrow_mut().insert(p.clone())));
        if files.is_empty() {
            return 0;
        }
        let database = self.database();
        let mut db = database.borrow_mut();
        let mut added = 0;
        for file in files {
            match db.load_font_file(&file) {
                Ok(()) => added += 1,
                Err(e) => tracing::warn!("font {}: {e}", file.display()),
            }
        }
        added
    }

    pub fn system_families(&self) -> Vec<(String, bool)> {
        self.families(false)
    }

    /// Families the OS can resolve, excluding faces private to this renderer.
    /// A family with both an installed and a private copy remains available.
    pub fn installed_families(&self) -> Vec<(String, bool)> {
        self.families(true)
    }

    fn families(&self, installed_only: bool) -> Vec<(String, bool)> {
        let database = self.database();
        let db = database.borrow();
        let mut families = std::collections::BTreeMap::new();
        for face in db.faces() {
            if installed_only {
                match &face.source {
                    fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => {
                        if ADDED_FILES.with_borrow(|added| added.contains(path)) {
                            continue;
                        }
                    }
                    fontdb::Source::Binary(_) => continue,
                }
            }
            for (name, _) in &face.families {
                families
                    .entry(name.clone())
                    .and_modify(|mono| *mono |= face.monospaced)
                    .or_insert(face.monospaced);
            }
        }
        families.into_iter().collect()
    }

    pub fn load_system_weight(&mut self, family: &str, weight: u16, fallback: FontId) -> FontId {
        let database = self.database();
        let mut db = database.borrow_mut();
        let id = db.query(&fontdb::Query {
            families: &[fontdb::Family::Name(family)],
            weight: fontdb::Weight(weight),
            ..Default::default()
        });
        let Some(id) = id else {
            tracing::warn!("font {family:?} not found; using fallback");
            return fallback;
        };
        let Some((data, index)) = face_bytes(&mut db, id) else {
            return fallback;
        };
        drop(db);
        match self.load_shared(data, index) {
            Ok(f) => {
                tracing::info!("font {family:?} loaded");
                f
            }
            Err(_) => fallback,
        }
    }

    fn with_swash<R>(&self, font: FontId, f: impl FnOnce(FontRef<'_>) -> R) -> R {
        self.with_face(font, |face| {
            f(
                FontRef::from_index(face.data.as_ref().as_ref(), face.index as usize)
                    .expect("parsed at load"),
            )
        })
    }

    pub fn metrics(&self, font: FontId, px: f32) -> Metrics {
        self.with_swash(font, |f| {
            let m = f.metrics(&[]).scale(px);
            let advance = f
                .glyph_metrics(&[])
                .scale(px)
                .advance_width(f.charmap().map('0'));
            Metrics {
                advance: advance.round().max(1.0),
                line_height: (m.ascent + m.descent + m.leading).round().max(1.0),
                ascent: m.ascent,
                descent: m.descent,
                baseline: (m.ascent + m.leading / 2.0).round(),
            }
        })
    }

    fn shape_one(&self, font: FontId, px: f32, text: &str, cluster_base: u32) -> Vec<ShapedGlyph> {
        self.with_face(font, |face| {
            let mut buf = rustybuzz::UnicodeBuffer::new();
            buf.push_str(text);
            buf.guess_segment_properties();
            let features = [rustybuzz::Feature::new(
                rustybuzz::ttf_parser::Tag::from_bytes(b"calt"),
                1,
                ..,
            )];
            let hb = rustybuzz::Face::from_slice(face.data.as_ref().as_ref(), face.index)
                .expect("validated font");
            let out = rustybuzz::shape(&hb, &features, buf);
            let s = px / face.units_per_em;
            out.glyph_infos()
                .iter()
                .zip(out.glyph_positions())
                .map(|(i, p)| ShapedGlyph {
                    id: i.glyph_id as u16,
                    font,
                    cluster: i.cluster + cluster_base,
                    x_advance: p.x_advance as f32 * s,
                    x_offset: p.x_offset as f32 * s,
                    y_offset: p.y_offset as f32 * s,
                })
                .collect()
        })
    }

    /// Shape with `font`; runs it has no glyphs for are reshaped with the
    /// first fallback face that has them.
    pub fn shape(&self, font: FontId, px: f32, text: &str) -> std::sync::Arc<[ShapedGlyph]> {
        if text.len() > 512 {
            return self.shape_uncached(font, px, text).into();
        }
        let key = TextKey {
            style: [font.0 as u32, px.to_bits(), 0],
            text,
        };
        if let Some(glyphs) = self.shaped.borrow_mut().get(&key as &dyn TextIdentity) {
            return glyphs.clone();
        }
        let glyphs: std::sync::Arc<[ShapedGlyph]> = self.shape_uncached(font, px, text).into();
        self.shaped
            .borrow_mut()
            .insert(key.owned(), glyphs.clone(), glyphs.len());
        glyphs
    }

    fn shape_uncached(&self, font: FontId, px: f32, text: &str) -> Vec<ShapedGlyph> {
        let glyphs = self.shape_one(font, px, text, 0);
        if !glyphs.iter().any(|g| g.id == 0) {
            return glyphs;
        }
        // Byte ranges of missing clusters, merged when adjacent.
        let bytes: Vec<u32> = {
            let mut b: Vec<u32> = text.char_indices().map(|(i, _)| i as u32).collect();
            b.push(text.len() as u32);
            b
        };
        let cluster_end = |c: u32| {
            bytes
                .iter()
                .copied()
                .find(|&x| x > c)
                .unwrap_or(text.len() as u32)
        };
        let mut out: Vec<ShapedGlyph> = Vec::with_capacity(glyphs.len());
        let mut i = 0;
        while i < glyphs.len() {
            if glyphs[i].id != 0 {
                out.push(glyphs[i]);
                i += 1;
                continue;
            }
            let start = glyphs[i].cluster;
            let mut end = cluster_end(start);
            let mut j = i + 1;
            while j < glyphs.len() && glyphs[j].id == 0 {
                end = end.max(cluster_end(glyphs[j].cluster));
                j += 1;
            }
            let (s, e) = (start as usize, end as usize);
            let run = &text[s..e];
            let first = run.chars().next().unwrap_or(' ');
            match self.fallback_for(first) {
                Some(fb) => out.extend(self.shape_one(fb, px, run, start)),
                None => out.extend(glyphs[i..j].iter().copied()),
            }
            i = j;
        }
        out
    }

    /// Shape an entire avatar as one cluster, including variation selectors,
    /// skin tones and joiners. The text atlas stores only coverage, so a
    /// color glyph needs its own RGBA texture. Keep ordinary text on the
    /// existing atlas path when the platform has no matching color strike.
    pub fn color_grapheme(&mut self, text: &str) -> Option<(u32, u32, Vec<u8>)> {
        if text.is_empty() || text.len() > 128 || text.is_ascii() {
            return None;
        }
        let font = self.fallback_for('😀')?;
        let glyphs = self.shape_one(font, 96.0, text, 0);
        let mut visible = glyphs.iter().filter(|g| g.x_advance != 0.0);
        let glyph = visible.next()?;
        if glyph.id == 0 || visible.next().is_some() {
            return None;
        }
        let (data, index) = self.with_face(font, |f| (f.data.clone(), f.index));
        let face = FontRef::from_index(data.as_ref().as_ref(), index as usize)?;
        let mut scaler = self.scale.builder(face).size(96.0).build();
        let image = Render::new(&[
            Source::ColorOutline(0),
            Source::ColorBitmap(StrikeWith::BestFit),
        ])
        .render(&mut scaler, glyph.id)?;
        let (w, h) = (image.placement.width, image.placement.height);
        if w == 0 || h == 0 || image.data.len() != (w * h * 4) as usize {
            return None;
        }
        Some((w, h, image.data))
    }

    pub fn glyph(&mut self, font: FontId, px: f32, id: u16) -> Option<AtlasGlyph> {
        // Eighth-pixel sizes: anything animating its size reuses a handful
        // of rasterizations instead of filling the atlas a frame at a time.
        let px = (px * 8.0).round() / 8.0;
        let key = GlyphKey {
            font,
            px_x64: (px * 64.0) as u32,
            id,
        };
        if let Some(g) = self.glyphs.get(&key) {
            return *g;
        }
        let (data, index) = self.with_face(font, |f| (f.data.clone(), f.index));
        let fref =
            FontRef::from_index(data.as_ref().as_ref(), index as usize).expect("parsed at load");
        let mut scaler = self.scale.builder(fref).size(px).hint(true).build();
        let image = Render::new(&[
            Source::ColorOutline(0),
            Source::ColorBitmap(StrikeWith::BestFit),
            Source::Outline,
        ])
        .format(Format::Alpha)
        .render(&mut scaler, id);
        let entry = image.and_then(|img| {
            let (w, h) = (img.placement.width, img.placement.height);
            if w == 0 || h == 0 {
                return None;
            }
            let data: Vec<u8> = if img.data.len() == (w * h * 4) as usize {
                img.data.chunks(4).map(|p| p[3]).collect()
            } else {
                img.data.clone()
            };
            let (x, y) = self.pack(w, h)?;
            self.uploads.push((x, y, w, h, data));
            let s = ATLAS_SIZE as f32;
            Some(AtlasGlyph {
                uv: [
                    x as f32 / s,
                    y as f32 / s,
                    (x + w) as f32 / s,
                    (y + h) as f32 / s,
                ],
                left: img.placement.left,
                top: img.placement.top,
                width: w,
                height: h,
            })
        });
        // Out of room is not "no glyph": it is asked for again after the reset.
        if self.glyphs.len() < 65_536 && !(entry.is_none() && self.overflowed) {
            self.glyphs.insert(key, entry);
        }
        entry
    }

    /// Which atlas the coordinates handed out belong to.
    pub fn atlas_generation(&self) -> u64 {
        self.generation
    }

    /// After a frame's uploads have gone to the GPU: if the atlas ran out
    /// while building it, start the atlas over. Every glyph and icon is
    /// rasterized again on demand, so the caller draws another frame.
    pub fn reset_atlas_if_full(&mut self) -> bool {
        if !std::mem::take(&mut self.overflowed) {
            return false;
        }
        tracing::info!(
            glyphs = self.glyphs.len(),
            icons = self.icons.len(),
            "glyph atlas full: starting it over"
        );
        self.glyphs.clear();
        self.icons.clear();
        self.generation += 1;
        self.shelf_x = 0;
        self.shelf_y = 0;
        self.shelf_h = 0;
        true
    }

    fn pack(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let (w1, h1) = (w + 1, h + 1);
        if self.shelf_x + w1 > ATLAS_SIZE {
            self.shelf_x = 0;
            self.shelf_y += self.shelf_h;
            self.shelf_h = 0;
        }
        if self.shelf_y + h1 > ATLAS_SIZE {
            self.overflowed = true;
            return None;
        }
        let pos = (self.shelf_x, self.shelf_y);
        self.shelf_x += w1;
        self.shelf_h = self.shelf_h.max(h1);
        Some(pos)
    }

    /// Lay out `text` at (x, baseline) and push its glyphs. Returns the
    /// advance width.
    pub fn draw(&mut self, scene: &mut Scene, s: Style, x: f32, baseline: f32, text: &str) -> f32 {
        // Labels (the tracked style) read in Caps, never ALLCAPS.
        if s.tracking > 0.0 {
            let label = self.label_text(text);
            self.draw_as_is(scene, s, x, baseline, label.as_ref())
        } else {
            self.draw_as_is(scene, s, x, baseline, text)
        }
    }

    /// `draw`, keeping the text's own case even in a tracked style: a
    /// value — a code to type, a URL, an error — is not a label.
    pub fn draw_as_is(
        &mut self,
        scene: &mut Scene,
        s: Style,
        x: f32,
        baseline: f32,
        text: &str,
    ) -> f32 {
        let Style {
            font,
            px,
            color,
            tracking,
        } = s;
        let mut pen = x;
        for g in self.shape(font, px, text).iter() {
            if let Some(a) = self.glyph(g.font, px, g.id) {
                scene.push(Instance::glyph(
                    (pen + g.x_offset + a.left as f32).round(),
                    (baseline - g.y_offset - a.top as f32).round(),
                    a.width as f32,
                    a.height as f32,
                    a.uv,
                    color,
                ));
            }
            pen += g.x_advance + tracking;
        }
        pen - x
    }

    fn label_text(&self, text: &str) -> LabelText {
        // Long/one-off content does not displace labels or retain a large key.
        if text.len() > 512 {
            return LabelText::Uncached(caps(text));
        }
        if let Some(label) = self.labels.borrow_mut().get(text) {
            return LabelText::Shared(label.clone());
        }
        let transformed = caps(text);
        let key: std::rc::Rc<str> = text.into();
        let label = if transformed == text {
            key.clone()
        } else {
            transformed.into()
        };
        let weight = text.len() + label.len();
        self.labels.borrow_mut().insert(key, label.clone(), weight);
        LabelText::Shared(label)
    }

    /// Where each character of `text` starts, as `draw_as_is` lays it out:
    /// one stop per character and one after the last, from 0. A cluster
    /// of several characters (a ligature) shares its width evenly, so a
    /// caret can stand between any two characters.
    pub fn stops(&self, s: Style, text: &str) -> Vec<f32> {
        let starts: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
        let mut widths = vec![0.0f32; starts.len()];
        let glyphs = self.shape(s.font, s.px, text);
        // Advance per cluster, by the cluster's first byte.
        let mut clusters: Vec<(usize, f32)> = Vec::new();
        for g in glyphs.iter() {
            let at = g.cluster as usize;
            let advance = g.x_advance + s.tracking;
            // Glyphs come in cluster order but for the odd reordering, so the
            // last cluster is tried first: a long line (a note's paragraph)
            // stays linear instead of searching every cluster per glyph.
            match clusters.last_mut() {
                Some((c, w)) if *c == at => {
                    *w += advance;
                    continue;
                }
                Some((c, _)) if *c < at => {
                    clusters.push((at, advance));
                    continue;
                }
                None => {
                    clusters.push((at, advance));
                    continue;
                }
                _ => {}
            }
            match clusters.iter_mut().find(|(c, _)| *c == at) {
                Some((_, w)) => *w += advance,
                None => clusters.push((at, advance)),
            }
        }
        clusters.sort_by_key(|(c, _)| *c);
        for (k, &(at, w)) in clusters.iter().enumerate() {
            let end = clusters.get(k + 1).map_or(text.len(), |(c, _)| *c);
            let first = starts.partition_point(|&b| b < at);
            let last = starts.partition_point(|&b| b < end);
            let n = last.saturating_sub(first).max(1);
            for wi in widths
                .iter_mut()
                .take(last.max(first + 1).min(starts.len()))
                .skip(first)
            {
                *wi = w / n as f32;
            }
        }
        let mut out = Vec::with_capacity(starts.len() + 1);
        let mut x = 0.0;
        out.push(x);
        for w in widths {
            x += w;
            out.push(x);
        }
        out
    }

    /// Width of `text` without drawing it.
    pub fn measure(&self, s: Style, text: &str) -> f32 {
        if s.tracking > 0.0 {
            self.measure_as_is(s, self.label_text(text).as_ref())
        } else {
            self.measure_as_is(s, text)
        }
    }

    /// Width of `text` as `draw_as_is` lays it out.
    pub fn measure_as_is(&self, s: Style, text: &str) -> f32 {
        let key = TextKey {
            style: [s.font.0 as u32, s.px.to_bits(), s.tracking.to_bits()],
            text,
        };
        if let Some(w) = self.widths.borrow_mut().get(&key as &dyn TextIdentity) {
            return *w;
        }
        let w = self
            .shape(s.font, s.px, text)
            .iter()
            .map(|g| g.x_advance + s.tracking)
            .sum();
        let mut cache = self.widths.borrow_mut();
        if text.len() <= 256 {
            cache.insert(key.owned(), w, 1);
        }
        w
    }
}

impl Default for FontSystem {
    fn default() -> Self {
        FontSystem::new()
    }
}

/// Bundled Phosphor icons (MIT), regular weight unless noted.
pub mod icons {
    macro_rules! icon {
        ($name:ident, $file:literal) => {
            pub const $name: (&str, &str) = (
                $file,
                include_str!(concat!("../../../assets/icons/", $file, ".svg")),
            );
        };
    }
    icon!(SEARCH, "magnifying-glass");
    icon!(COMMAND, "command");
    icon!(BACK, "arrow-left");
    icon!(FORWARD, "arrow-right");
    icon!(RELOAD, "arrows-clockwise");
    icon!(SIDEBAR, "sidebar-simple");
    icon!(TERMINAL, "terminal-window");
    icon!(GLOBE, "globe");
    icon!(SETTINGS, "gear-six");
    icon!(PIP, "picture-in-picture");
    icon!(BELL, "bell");
    icon!(PORTS, "plugs-connected");
    icon!(ASSISTANT, "sparkle");
    icon!(MINIMIZE, "minus");
    icon!(MAXIMIZE, "square");
    icon!(CLOSE, "x");
    icon!(PIN, "push-pin");
    icon!(ANCHOR, "anchor");
    icon!(CARET_RIGHT, "caret-right");
    icon!(CARET_LEFT, "caret-left");
    icon!(CARET_DOWN, "caret-down");
    icon!(STACK, "stack");
    icon!(LINK, "link");
    icon!(SHARE, "share-network");
    icon!(PLUS, "plus");
    icon!(MINUS, "minus");
    icon!(ARROWS_OUT, "arrows-out-cardinal");
    icon!(SWAP, "arrows-left-right");
    icon!(SOLO, "corners-out");
    icon!(TO_TAB, "arrow-square-out");
    icon!(ENTER, "key-return");
    icon!(HASH, "hash");
    icon!(MORE, "dots-three");
    icon!(HARD_HAT, "hard-hat");
    icon!(COPY, "copy");
    icon!(CHECK, "check");
    icon!(PENCIL, "pencil-simple");
    icon!(SMILEY, "smiley");
    icon!(TILES, "squares-four");
    icon!(TAG, "tag");
    icon!(SHUFFLE, "shuffle");
    icon!(SUN, "sun");
    icon!(MOON, "moon");
    icon!(UNDO, "arrow-counter-clockwise");
    icon!(SLIDERS_H, "sliders-horizontal");
    icon!(APP_WINDOW, "app-window");
    icon!(WARNING, "warning");
    icon!(HOME, "house");
    icon!(GLOBE_BOLD, "globe-bold");
    icon!(TERMINAL_BOLD, "terminal-window-bold");
    icon!(BELL_BOLD, "bell-bold");
    icon!(BUG, "bug");
    icon!(BROADCAST, "broadcast");
    icon!(KEYBOARD, "keyboard");
    icon!(PALETTE, "palette");
    icon!(SQUARES, "squares-four");
    icon!(BRUSH, "paint-brush");
    icon!(CODE, "code");
    icon!(CURSOR, "cursor-click");
    icon!(EXPAND, "arrows-out-simple");
    icon!(USER, "user-circle");
    icon!(CHAT, "chat-circle-dots");
    icon!(COOKIE, "cookie");
    icon!(FOLDER, "folder-open");
    icon!(FOLDER_SIMPLE, "folder-simple");
    icon!(GITHUB, "github-logo");
    icon!(SHIELD, "shield-check");
    icon!(DOWNLOAD, "download-simple");
    icon!(OPEN_EXTERNAL, "arrow-square-out");
    icon!(SLIDERS, "sliders-horizontal");
    icon!(CIRCLE, "circle");
    icon!(BOOK, "book-open");
    icon!(BOOK_TEXT, "book-open-text");
    icon!(CROSSHAIR, "crosshair-simple");
    icon!(CONSOLE, "terminal");
    icon!(NETWORK, "network");
    icon!(PLANET, "planet");
    icon!(ROCKET, "rocket-launch");
    icon!(HISTORY, "clock-counter-clockwise");
    icon!(SPEAKER, "speaker-high");
    icon!(SPEAKER_OFF, "speaker-slash");
    icon!(PLAY, "play");
    icon!(PAUSE, "pause");
    icon!(PLAY_FILL, "play-fill");
    icon!(PAUSE_FILL, "pause-fill");
    // Finish Work: regular while idle, filled while it holds the machine awake.
    icon!(COFFEE, "coffee");
    icon!(COFFEE_FILL, "coffee-fill");
    icon!(BACK_10, "arrow-counter-clockwise");
    icon!(FORWARD_10, "arrow-clockwise");
    icon!(CALENDAR, "calendar-blank");
    icon!(DESKTOP, "desktop");
    icon!(EYE_SLASH, "eye-slash");
    icon!(LOCK_KEY, "lock-key");
    icon!(IMAGE, "image");
    icon!(TEXT_AA, "text-aa");
    icon!(HAND_WAVING, "hand-waving");
    // Git: Phosphor regular, from phosphor-icons/core.
    icon!(GIT_BRANCH, "git-branch");
    icon!(GIT_COMMIT, "git-commit");
    icon!(GIT_MERGE, "git-merge");
    icon!(GIT_PR, "git-pull-request");
    icon!(GIT_DIFF, "git-diff");
    icon!(PUSH, "arrow-up");
    icon!(PULL, "arrow-down");
    icon!(FETCH, "arrow-line-down");
    icon!(STASH, "archive");
    icon!(UNDO_COMMIT, "arrow-u-up-left");
    icon!(CHECK_CIRCLE, "check-circle");
    icon!(X_CIRCLE, "x-circle");
    icon!(CIRCLE_DASHED, "circle-dashed");
    icon!(FILES, "files");
    icon!(CREDIT_CARD, "credit-card");
    icon!(MAP_PIN, "map-pin");
    icon!(PASSWORD, "password");
    icon!(KEY, "key");
}

impl FontSystem {
    /// Rasterize an SVG icon at `px` (square) into the atlas; cached by
    /// name and size.
    pub fn icon(&mut self, icon: (&'static str, &'static str), px: f32) -> Option<AtlasGlyph> {
        let (name, svg) = icon;
        // Keyed by the whole-pixel square it is rasterized at, so a size in
        // motion does not rasterize the same square again and again.
        let key = IconKey {
            name,
            px_x64: (px.round().max(1.0) * 64.0) as u32,
        };
        if let Some(g) = self.icons.get(&key) {
            return *g;
        }
        let entry = (|| {
            let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).ok()?;
            let side = px.round().max(1.0) as u32;
            let mut pixmap = resvg::tiny_skia::Pixmap::new(side, side)?;
            let s = side as f32 / tree.size().width().max(1.0);
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(s, s),
                &mut pixmap.as_mut(),
            );
            let data: Vec<u8> = pixmap.pixels().iter().map(|p| p.alpha()).collect();
            let (x, y) = self.pack(side, side)?;
            self.uploads.push((x, y, side, side, data));
            let a = ATLAS_SIZE as f32;
            Some(AtlasGlyph {
                uv: [
                    x as f32 / a,
                    y as f32 / a,
                    (x + side) as f32 / a,
                    (y + side) as f32 / a,
                ],
                left: 0,
                top: side as i32,
                width: side,
                height: side,
            })
        })();
        if !(entry.is_none() && self.overflowed) {
            self.icons.insert(key, entry);
        }
        entry
    }

    /// Draw an icon with its top-left at (x, y).
    /// An icon spun by `angle` radians about its centre and scaled by
    /// `scale` (about the centre too): hover motion.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_icon_moved(
        &mut self,
        scene: &mut Scene,
        icon: (&'static str, &'static str),
        px: f32,
        x: f32,
        y: f32,
        color: Color,
        angle: f32,
        scale: f32,
    ) -> f32 {
        if let Some(g) = self.icon(icon, px) {
            let (w, h) = (g.width as f32 * scale, g.height as f32 * scale);
            let dx = (g.width as f32 - w) / 2.0;
            let dy = (g.height as f32 - h) / 2.0;
            let mut i = Instance::glyph(x.round() + dx, y.round() + dy, w, h, g.uv, color);
            i.phase = angle;
            scene.push(i);
        }
        px
    }

    pub fn draw_icon(
        &mut self,
        scene: &mut Scene,
        icon: (&'static str, &'static str),
        px: f32,
        x: f32,
        y: f32,
        color: Color,
    ) -> f32 {
        if let Some(g) = self.icon(icon, px) {
            scene.push(Instance::glyph(
                x.round(),
                y.round(),
                g.width as f32,
                g.height as f32,
                g.uv,
                color,
            ));
        }
        px
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct IconKey {
    name: &'static str,
    px_x64: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_atlas_starts_over_instead_of_dropping_glyphs() {
        let mut fonts = FontSystem::new();
        let font = fonts.load_bytes(bundled::PLEX_MONO, 0).unwrap();
        let id = fonts.shape(font, 40.0, "W")[0].id;
        // Large sizes of one letter until the atlas runs out.
        let mut px = 40.0;
        while fonts.glyph(font, px, id).is_some() {
            px += 1.0;
            assert!(px < 4000.0, "the atlas never filled");
        }
        let generation = fonts.atlas_generation();
        // The miss is not remembered as "no glyph".
        assert!(!fonts.glyphs.contains_key(&GlyphKey {
            font,
            px_x64: (px * 64.0) as u32,
            id
        }));
        assert!(fonts.reset_atlas_if_full());
        assert_eq!(fonts.atlas_generation(), generation + 1);
        assert!(
            fonts.glyph(font, px, id).is_some(),
            "drawn again after the reset"
        );
        assert!(!fonts.reset_atlas_if_full(), "one reset per overflow");
    }

    #[test]
    fn sizes_in_motion_share_rasterizations() {
        let mut fonts = FontSystem::new();
        let font = fonts.load_bytes(bundled::PLEX_MONO, 0).unwrap();
        let id = fonts.shape(font, 13.0, "a")[0].id;
        for i in 0..200 {
            fonts.glyph(font, 13.0 + i as f32 * 0.01, id);
            fonts.icon(icons::DOWNLOAD, 16.0 + i as f32 * 0.0128);
        }
        // 2 px of glyph sizes in eighths; the icon only at whole pixels (16 to 19).
        assert!(
            fonts.glyphs.len() <= 17,
            "{} glyph rasterizations",
            fonts.glyphs.len()
        );
        assert!(
            fonts.icons.len() <= 4,
            "{} icon rasterizations",
            fonts.icons.len()
        );
    }

    #[test]
    fn label_cache_is_bounded_shared_and_reclaimable() {
        let fonts = FontSystem::new();
        for i in 0..2000 {
            fonts.label_text(&format!("LABEL {i:04} {}", "X".repeat(300)));
        }
        assert!(fonts.labels.borrow().len() <= 512);
        assert!(fonts.labels.borrow().weight() <= 64 * 1024);
        let LabelText::Shared(a) = fonts.label_text("NEW TAB") else {
            panic!()
        };
        let LabelText::Shared(b) = fonts.label_text("NEW TAB") else {
            panic!()
        };
        assert!(std::rc::Rc::ptr_eq(&a, &b));
        assert_eq!(&*a, "New Tab");
        let count = fonts.labels.borrow().len();
        assert!(matches!(
            fonts.label_text(&"X".repeat(513)),
            LabelText::Uncached(_)
        ));
        assert_eq!(fonts.labels.borrow().len(), count);
        fonts.reclaim_caches();
        assert_eq!(fonts.labels.borrow().len(), 0);
        assert_eq!(fonts.labels.borrow().weight(), 0);
        assert_eq!(&*a, "New Tab", "a live drawing reference survives eviction");
    }

    #[test]
    fn owned_font_bytes_are_released_with_the_font_system() {
        let mut fonts = FontSystem::new();
        let id = fonts
            .load_data(std::borrow::Cow::Owned(bundled::PLEX_MONO.to_vec()), 0)
            .unwrap();
        let weak = fonts.with_face(id, |f| std::sync::Arc::downgrade(&f.data));
        let glyph = fonts.shape(id, 18.0, "owned font")[0].id;
        assert!(fonts.glyph(id, 18.0, glyph).is_some());
        assert!(fonts.metrics(id, 18.0).advance > 0.0);
        drop(fonts);
        assert!(
            weak.upgrade().is_none(),
            "system font buffers must not be leaked for static lifetimes"
        );
    }

    #[test]
    fn repeated_shaping_is_bounded_and_database_is_shared() {
        let mut fonts = FontSystem::new();
        let id = fonts.load_bytes(bundled::PLEX_MONO, 0).unwrap();
        let a = fonts.shape(id, 16.0, "-> != ffi");
        let b = fonts.shape(id, 16.0, "-> != ffi");
        assert_eq!(
            a.iter()
                .map(|g| (g.id, g.cluster, g.x_advance))
                .collect::<Vec<_>>(),
            b.iter()
                .map(|g| (g.id, g.cluster, g.x_advance))
                .collect::<Vec<_>>()
        );
        for i in 0..3000 {
            fonts.shape(id, 16.0, &format!("line {i}"));
        }
        assert!(fonts.shaped.borrow().weight() <= 8192);
        assert!(fonts.shaped.borrow().len() <= 1024);
        let other = FontSystem::new();
        assert!(std::rc::Rc::ptr_eq(&fonts.database(), &other.database()));
        assert!(
            fonts.fallbacks.borrow().is_empty(),
            "ASCII must not load fallback collections"
        );
    }

    #[test]
    fn a_long_line_has_a_stop_per_character_in_order() {
        let mut fonts = FontSystem::new();
        let font = fonts.load_bytes(bundled::PLEX_MONO, 0).unwrap();
        let style = Style {
            font,
            px: 14.0,
            color: crate::theme::hex(0x000000),
            tracking: 0.5,
        };
        // Past the shaper's cache, with a ligature-prone run in it.
        let text = "a paragraph, written on -> != and on ".repeat(40);
        let stops = fonts.stops(style, &text);
        assert_eq!(stops.len(), text.chars().count() + 1);
        assert!(stops.windows(2).all(|w| w[1] >= w[0]));
        let advance: f32 = fonts
            .shape(font, 14.0, &text)
            .iter()
            .map(|g| g.x_advance + 0.5)
            .sum();
        assert!((stops.last().unwrap() - advance).abs() < 0.01 * advance);
    }

    #[test]
    fn missing_glyphs_come_from_a_fallback_face() {
        let mut fonts = FontSystem::new();
        let plex = fonts.load_bytes(bundled::PLEX_MONO, 0).unwrap();
        // Plex Mono has the letters; the command sign and the emoji it does not.
        let glyphs = fonts.shape(plex, 13.0, "a \u{2318} b \u{1F600}");
        assert!(
            glyphs.iter().all(|g| g.id != 0 || g.font != plex),
            "every glyph resolved or reshaped: {glyphs:?}"
        );
        let resolved = glyphs
            .iter()
            .filter(|g| g.font != plex && g.id != 0)
            .count();
        // On a machine with system fonts, both symbols resolve; on a bare CI box at least the code runs.
        if fonts.fallbacks.borrow().is_empty() {
            return;
        }
        assert!(
            resolved >= 1,
            "a fallback face supplied the symbol: {glyphs:?}"
        );
        // Measuring still works through fallbacks and stays &self.
        let w = fonts.measure(
            Style {
                font: plex,
                px: 13.0,
                color: [0.0; 4],
                tracking: 0.0,
            },
            "\u{2318}",
        );
        assert!(w > 0.0);
    }
}

/// Fit UI text without copying a label that already fits. When truncating,
/// retain one candidate buffer throughout the same character-count bisection
/// used by the UI, including its exact-fit tolerance and ellipsis behavior.
pub fn fit_text<'a>(
    text: impl Into<std::borrow::Cow<'a, str>>,
    max_w: f32,
    measure: impl Fn(&str) -> f32,
) -> std::borrow::Cow<'a, str> {
    let text = text.into();
    if measure(&text) <= max_w + 0.01 {
        return text;
    }
    let mut chars = Vec::with_capacity(text.chars().count());
    chars.extend(text.chars());
    let mut candidate = String::with_capacity(text.len() + '…'.len_utf8());
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        candidate.clear();
        candidate.extend(&chars[..mid]);
        candidate.push('…');
        if measure(&candidate) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    candidate.clear();
    candidate.extend(&chars[..lo]);
    candidate.push('…');
    candidate.into()
}

/// ALLCAPS words become Caps: "NEW TAB" → "New Tab", "CTRL+SHIFT+D" →
/// "Ctrl+Shift+D", "OSC 52" → "Osc 52". A word with any lowercase letter
/// is left alone (names, paths, domains); so are digits and symbols.
pub fn caps(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_inclusive(char::is_whitespace) {
        let body = word.trim_end_matches(char::is_whitespace);
        let tail = &word[body.len()..];
        let mut letters = body.chars().filter(|c| c.is_alphabetic()).peekable();
        let all_caps = letters.peek().is_some() && letters.all(|c| c.is_uppercase());
        if !all_caps {
            out.push_str(word);
            continue;
        }
        // Sub-words at + / - · keep their own first letter up (key chords).
        let mut first = true;
        for ch in body.chars() {
            if ch.is_alphabetic() {
                if first {
                    out.push(ch);
                    first = false;
                } else {
                    out.extend(ch.to_lowercase());
                }
            } else {
                out.push(ch);
                if matches!(ch, '+' | '/' | '-' | '·') {
                    first = true;
                }
            }
        }
        out.push_str(tail);
    }
    out
}

#[cfg(test)]
mod caps_tests {
    use super::caps;

    #[test]
    fn allcaps_words_become_caps() {
        assert_eq!(caps("NEW TAB"), "New Tab");
        assert_eq!(caps("CTRL+SHIFT+D"), "Ctrl+Shift+D");
        assert_eq!(caps("OSC 52 · F2"), "Osc 52 · F2");
        assert_eq!(caps("rules.luau"), "rules.luau");
        assert_eq!(caps("std - Rust"), "std - Rust");
        assert_eq!(caps("×"), "×");
        assert_eq!(caps("POWERSHELL  70×34"), "Powershell  70×34");
    }
}

#[cfg(test)]
mod own_font_tests {
    #[test]
    fn a_folder_of_fonts_joins_the_installed_ones_once() {
        let dir = std::env::temp_dir().join(format!("nus-own-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/fonts/Silkscreen-Regular.ttf"
            ),
            dir.join("Mine.ttf"),
        )
        .unwrap();
        std::fs::write(dir.join("notes.txt"), "not a font").unwrap();
        let fonts = super::FontSystem::new();
        let installed = fonts.installed_families();
        assert_eq!(fonts.add_font_dir(&dir), 1);
        assert_eq!(fonts.add_font_dir(&dir), 0);
        assert_eq!(fonts.installed_families(), installed);
        assert!(fonts
            .system_families()
            .iter()
            .any(|(name, _)| name == "Silkscreen"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod git_icon_tests {
    use super::icons::*;

    /// The git glyphs parse and leave ink at the size the UI uses.
    #[test]
    fn git_icons_render() {
        for (name, svg) in [
            GIT_BRANCH,
            GIT_COMMIT,
            GIT_MERGE,
            GIT_PR,
            GIT_DIFF,
            PUSH,
            PULL,
            FETCH,
            STASH,
            UNDO_COMMIT,
            CHECK_CIRCLE,
            X_CIRCLE,
            CIRCLE_DASHED,
            FILES,
            CREDIT_CARD,
            MAP_PIN,
            PASSWORD,
            KEY,
        ] {
            let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let mut pm = resvg::tiny_skia::Pixmap::new(26, 26).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(26.0 / 256.0, 26.0 / 256.0),
                &mut pm.as_mut(),
            );
            let inked = pm.pixels().iter().filter(|p| p.alpha() > 128).count();
            assert!(inked > 20, "{name} drew almost nothing ({inked})");
        }
    }
}
