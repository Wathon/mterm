//! Finds fonts, shapes text and turns glyphs into pixels.

use std::collections::HashMap;
use std::rc::Rc;

use fontdb::{Database, Family, Query, Weight};
use harfrust::{Buffer, Font, ShapeOptions, ShaperFont};
use swash::FontRef;
use swash::scale::image::{Content, Image};
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::{Angle, Format, Transform, Vector};

use crate::burmese::is_burmese;
use crate::settings;

struct Face {
    data: Vec<u8>,
    index: u32,
    shaper: Font,
    units: f32,
}

impl Face {
    fn font(&self) -> FontRef<'_> {
        FontRef::from_index(&self.data, self.index as usize).expect("checked when loaded")
    }
}

/// One glyph of a shaped piece of text. Sizes are in ems, before scaling.
pub struct Glyph {
    pub id: u16,
    pub x: f32,
    pub y: f32,
}

/// Shaped text, with the left and right edge of each syllable for the cursor.
pub struct Shaped {
    pub face: usize,
    pub width: f32,
    pub glyphs: Vec<Glyph>,
    clusters: Vec<(u32, f32, f32)>,
}

impl Shaped {
    /// The edges, in ems, of the syllable holding this byte of the text.
    pub fn syllable_at(&self, byte: usize) -> (f32, f32) {
        let hit = self.clusters.iter().filter(|c| c.0 as usize <= byte).max_by_key(|c| c.0);
        hit.map_or((0.0, self.width), |c| (c.1, c.2))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    face: usize,
    id: u16,
    size: u32,
    scale: (u32, u32),
    shift: u8,
    bold: bool,
    italic: bool,
}

pub struct Text {
    db: Database,
    faces: Vec<Face>,
    loaded: HashMap<fontdb::ID, usize>,
    english: [usize; 2], // regular, bold
    burmese: [usize; 2],
    fallback: HashMap<char, usize>,
    shaped: HashMap<(String, bool), Rc<Shaped>>,
    pixels: HashMap<GlyphKey, Option<Rc<Image>>>,
    scaler: ScaleContext,
}

pub struct Metrics {
    pub cell_width: u32,
    pub cell_height: u32,
    pub baseline: f32,
    /// Stretch that makes line-drawing characters meet between rows.
    pub box_scale: (f32, f32),
    pub box_baseline: f32,
}

impl Text {
    pub fn new() -> Result<Self, String> {
        let mut db = Database::new();
        db.load_system_fonts();
        let mut text = Text {
            db,
            faces: Vec::new(),
            loaded: HashMap::new(),
            english: [0; 2],
            burmese: [0; 2],
            fallback: HashMap::new(),
            shaped: HashMap::new(),
            pixels: HashMap::new(),
            scaler: ScaleContext::new(),
        };
        text.english = text.family(settings::FONTS, Family::Monospace).ok_or("No monospace font is installed.")?;
        text.burmese = text.family(settings::BURMESE_FONTS, Family::Monospace).unwrap_or(text.english);
        if text.faces[text.burmese[0]].font().charmap().map('က') == 0 {
            eprintln!("No Burmese font found. Try: sudo apt install fonts-noto-core");
        }
        Ok(text)
    }

    fn family(&mut self, names: &[&str], last: Family) -> Option<[usize; 2]> {
        for name in names.iter().map(|n| Family::Name(n)).chain([last]) {
            let find = |weight| self.db.query(&Query { families: &[name], weight, ..Query::default() });
            if let (Some(regular), Some(bold)) = (find(Weight::NORMAL), find(Weight::BOLD)) {
                if let (Some(r), Some(b)) = (self.load(regular), self.load(bold)) {
                    return Some([r, b]);
                }
            }
        }
        None
    }

    fn load(&mut self, id: fontdb::ID) -> Option<usize> {
        if let Some(&i) = self.loaded.get(&id) {
            return Some(i);
        }
        let (data, index) = self.db.with_face_data(id, |data, index| (data.to_vec(), index))?;
        FontRef::from_index(&data, index as usize)?;
        let shaper = Font::new(data.clone(), index)?;
        let units = f32::from(shaper.units_per_em());
        self.faces.push(Face { data, index, shaper, units });
        self.loaded.insert(id, self.faces.len() - 1);
        Some(self.faces.len() - 1)
    }

    pub fn metrics(&self, size: f32) -> Metrics {
        let font = self.faces[self.english[0]].font();
        let m = font.metrics(&[]).scale(size);
        let advance = font.glyph_metrics(&[]).scale(size).advance_width(font.charmap().map('0'));
        let cell_width = advance.round().max(1.0);
        let cell_height = (size * settings::LINE_HEIGHT).round().max(1.0);
        let natural = m.ascent + m.descent;
        let tall = cell_height / natural;
        Metrics {
            cell_width: cell_width as u32,
            cell_height: cell_height as u32,
            baseline: ((cell_height - natural) / 2.0 + m.ascent).round(),
            box_scale: (cell_width / advance, tall),
            box_baseline: m.ascent * tall,
        }
    }

    /// The font to use for a character: ours if it has it, else any that does.
    fn face_for(&mut self, c: char, bold: bool) -> usize {
        let ours = if is_burmese(c) { self.burmese } else { self.english }[usize::from(bold)];
        let has = |f: &Face| f.font().charmap().map(c) != 0;
        if has(&self.faces[ours]) {
            return ours;
        }
        if let Some(&i) = self.fallback.get(&c) {
            return i;
        }
        let found = self.faces.iter().position(has).or_else(|| {
            let covers = |id| {
                let test = |d: &[u8], i| FontRef::from_index(d, i as usize).is_some_and(|f| f.charmap().map(c) != 0);
                self.db.with_face_data(id, test).unwrap_or(false)
            };
            let id = self.db.faces().filter(|f| f.weight == Weight::NORMAL).map(|f| f.id).find(|&id| covers(id));
            id.and_then(|id| self.load(id))
        });
        *self.fallback.entry(c).or_insert(found.unwrap_or(ours))
    }

    /// Shape a piece of text that is all in one font.
    pub fn shape(&mut self, text: &str, bold: bool) -> Rc<Shaped> {
        let key = (text.to_owned(), bold);
        if let Some(done) = self.shaped.get(&key) {
            return done.clone();
        }
        let first = text.chars().next().unwrap_or(' ');
        let face = self.face_for(first, bold);
        let Face { shaper, units, .. } = &self.faces[face];

        let mut buffer = Buffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let mut out = Shaped { face, width: 0.0, glyphs: Vec::new(), clusters: Vec::new() };
        if harfrust::shape(&ShaperFont::new(shaper), &mut buffer, ShapeOptions::new()).is_ok() {
            for (info, pos) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
                let em = |v: i32| v as f32 / units;
                let (x, advance) = (out.width, em(pos.x_advance));
                out.glyphs.push(Glyph { id: info.glyph_id as u16, x: x + em(pos.x_offset), y: em(pos.y_offset) });
                match out.clusters.last_mut() {
                    Some(c) if c.0 == info.cluster => c.2 = x + advance,
                    _ => out.clusters.push((info.cluster, x, x + advance)),
                }
                out.width += advance;
            }
        }
        if self.shaped.len() > 5000 {
            self.shaped.clear();
        }
        let out = Rc::new(out);
        self.shaped.insert(key, out.clone());
        out
    }

    /// The pixels of one glyph. `shift` is a quarter-pixel step, 0 to 3.
    #[allow(clippy::too_many_arguments)]
    pub fn pixels(&mut self, face: usize, id: u16, size: f32, scale: (f32, f32), shift: u8, bold: bool, italic: bool) -> Option<Rc<Image>> {
        let key = GlyphKey { face, id, size: size.to_bits(), scale: (scale.0.to_bits(), scale.1.to_bits()), shift, bold, italic };
        if let Some(done) = self.pixels.get(&key) {
            return done.clone();
        }
        let mut scaler = self.scaler.builder(self.faces[face].font()).size(size).hint(false).build();
        let mut transform = Transform::scale(scale.0, scale.1);
        if italic {
            transform = Transform::skew(Angle::from_degrees(12.0), Angle::ZERO).then(&transform);
        }
        let image = Render::new(&[Source::ColorOutline(0), Source::ColorBitmap(StrikeWith::BestFit), Source::Outline])
            .format(Format::Alpha)
            .transform(Some(transform))
            .offset(Vector::new(f32::from(shift) / 4.0, 0.0))
            .render(&mut scaler, id)
            .filter(|i| i.content != Content::SubpixelMask && i.placement.width > 0)
            .map(Rc::new);
        if self.pixels.len() > 20_000 {
            self.pixels.clear();
        }
        self.pixels.insert(key, image.clone());
        image
    }
}
