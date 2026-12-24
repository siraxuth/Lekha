//! Fonts, Thai-aware text layout and LaTeX layout.
//!
//! The same layout feeds the screen, PNG export and PDF export, so a page looks
//! identical everywhere.

use crate::model::{Math, Text};
use harfrust::{Buffer, ShapeOptions, ShaperFont};
use icu_segmenter::{LineSegmenter, LineSegmenterBorrowed, options::LineBreakOptions};
use skrifa::{
    FontRef, MetadataProvider,
    instance::{LocationRef, Size},
    outline::{DrawSettings, OutlinePen},
};
use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{Hash, Hasher},
    sync::{Arc, LazyLock},
};
use vello_cpu::kurbo::{Affine, BezPath, Rect as KRect, Shape};

pub struct Face {
    pub name: &'static str,
    pub data: &'static [u8],
    shaper: harfrust::Font,
    pub upem: f32,
    ascent: f32,
    descent: f32,
}

macro_rules! faces {
    ($($name:literal => $file:literal),* $(,)?) => {
        vec![$(face($name, include_bytes!(concat!("../assets/", $file)))),*]
    };
}

fn face(name: &'static str, data: &'static [u8]) -> Face {
    let f = FontRef::new(data).expect("bundled font");
    let m = f.metrics(Size::unscaled(), LocationRef::default());
    let shaper = harfrust::Font::new(harfrust::font::Blob::from(data), 0).expect("bundled font");
    Face { name, data, shaper, upem: m.units_per_em as f32, ascent: m.ascent, descent: -m.descent }
}

/// Fonts offered in the text tool, then the fallback, then the math fonts.
pub static FACES: LazyLock<Vec<Face>> = LazyLock::new(|| {
    let mut v = faces! {
        "IBM Plex Sans Thai" => "fonts/IBMPlexSansThai-Regular.ttf",
        "Sarabun" => "fonts/Sarabun-Regular.ttf",
        "Mali" => "fonts/Mali-Regular.ttf",
        "Itim" => "fonts/Itim-Regular.ttf",
        "Sriracha" => "fonts/Sriracha-Regular.ttf",
        "Charm" => "fonts/Charm-Regular.ttf",
    };
    v.push(face("fallback", epaint_default_fonts::NOTO_EMOJI_REGULAR));
    v.extend(faces! {
        "AMS-Regular" => "katex/KaTeX_AMS-Regular.ttf",
        "Caligraphic-Bold" => "katex/KaTeX_Caligraphic-Bold.ttf",
        "Caligraphic-Regular" => "katex/KaTeX_Caligraphic-Regular.ttf",
        "Fraktur-Bold" => "katex/KaTeX_Fraktur-Bold.ttf",
        "Fraktur-Regular" => "katex/KaTeX_Fraktur-Regular.ttf",
        "Main-Bold" => "katex/KaTeX_Main-Bold.ttf",
        "Main-BoldItalic" => "katex/KaTeX_Main-BoldItalic.ttf",
        "Main-Italic" => "katex/KaTeX_Main-Italic.ttf",
        "Main-Regular" => "katex/KaTeX_Main-Regular.ttf",
        "Math-BoldItalic" => "katex/KaTeX_Math-BoldItalic.ttf",
        "Math-Italic" => "katex/KaTeX_Math-Italic.ttf",
        "SansSerif-Bold" => "katex/KaTeX_SansSerif-Bold.ttf",
        "SansSerif-Italic" => "katex/KaTeX_SansSerif-Italic.ttf",
        "SansSerif-Regular" => "katex/KaTeX_SansSerif-Regular.ttf",
        "Script-Regular" => "katex/KaTeX_Script-Regular.ttf",
        "Size1-Regular" => "katex/KaTeX_Size1-Regular.ttf",
        "Size2-Regular" => "katex/KaTeX_Size2-Regular.ttf",
        "Size3-Regular" => "katex/KaTeX_Size3-Regular.ttf",
        "Size4-Regular" => "katex/KaTeX_Size4-Regular.ttf",
        "Typewriter-Regular" => "katex/KaTeX_Typewriter-Regular.ttf",
    });
    v
});

pub const TEXT_FONTS: usize = 6;
const FALLBACK: usize = 6;
/// Fonts drawn like handwriting.
pub const HAND_FONTS: [&str; 4] = ["Mali", "Itim", "Sriracha", "Charm"];

pub fn face_index(name: &str) -> usize {
    FACES[..TEXT_FONTS].iter().position(|f| f.name == name).unwrap_or(0)
}

fn has_glyph(f: usize, c: char) -> bool {
    FontRef::new(FACES[f].data).is_ok_and(|r| r.charmap().map(c).is_some_and(|g| g.to_u32() != 0))
}

struct Pen(BezPath);
impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((x as f64, -y as f64));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((x as f64, -y as f64));
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0.quad_to((a as f64, -b as f64), (x as f64, -y as f64));
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.curve_to((a as f64, -b as f64), (c as f64, -d as f64), (x as f64, -y as f64));
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

/// Outline in font units, y down.
pub fn outline(f: usize, gid: u32) -> Arc<BezPath> {
    thread_local!(static CACHE: RefCell<HashMap<(usize, u32), Arc<BezPath>>> = RefCell::default());
    CACHE.with_borrow_mut(|c| {
        c.entry((f, gid))
            .or_insert_with(|| {
                let mut pen = Pen(BezPath::new());
                if let Ok(r) = FontRef::new(FACES[f].data)
                    && let Some(g) = r.outline_glyphs().get(skrifa::GlyphId::new(gid))
                {
                    let _ = g.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen);
                }
                Arc::new(pen.0)
            })
            .clone()
    })
}

#[derive(Clone, Debug)]
pub struct Glyph {
    pub id: u32,
    /// Byte offset of the cluster in the run's text.
    pub cluster: usize,
    /// All in font units.
    pub adv: f32,
    pub dx: f32,
    pub dy: f32,
}

/// Consecutive glyphs of one font on one line.
#[derive(Clone, Debug)]
pub struct Run {
    pub face: usize,
    pub text: String,
    pub glyphs: Vec<Glyph>,
    /// Baseline start, relative to the text box.
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub runs: Vec<Run>,
    /// x0, x1 and baseline of each line, for underlines.
    pub lines: Vec<[f32; 3]>,
    pub height: f32,
}

fn shape(f: usize, text: &str) -> Vec<Glyph> {
    let font = ShaperFont::new(&FACES[f].shaper);
    let mut b = Buffer::new();
    b.push_str(text);
    b.guess_segment_properties();
    if harfrust::shape(&font, &mut b, ShapeOptions::new()).is_err() {
        return vec![];
    }
    b.glyph_infos()
        .iter()
        .zip(b.glyph_positions())
        .map(|(i, p)| Glyph {
            id: i.glyph_id,
            cluster: i.cluster as usize,
            adv: p.x_advance as f32,
            dx: p.x_offset as f32,
            dy: p.y_offset as f32,
        })
        .collect()
}

static BREAKER: LazyLock<LineSegmenterBorrowed<'static>> =
    LazyLock::new(|| LineSegmenter::new_auto(LineBreakOptions::default()));

fn layout_uncached(t: &Text) -> Layout {
    let main = face_index(&t.font);
    let fm = &FACES[main];
    let line_h = ((fm.ascent + fm.descent) / fm.upem).max(1.3) * t.size;
    let asc = fm.ascent / fm.upem * t.size + (line_h - (fm.ascent + fm.descent) / fm.upem * t.size) / 2.0;
    let width = t.width.max(t.size);
    let mut out = Layout::default();
    let mut y = 0.0;
    for para in t.text.split('\n') {
        // Split into runs the main font can draw and runs it can not.
        let mut runs: Vec<(usize, usize, usize)> = Vec::new();
        for (i, c) in para.char_indices() {
            let f = if c.is_whitespace() || c.is_control() {
                runs.last().map_or(main, |r| r.0)
            } else if has_glyph(main, c) {
                main
            } else if has_glyph(0, c) {
                0
            } else {
                FALLBACK
            };
            match runs.last_mut() {
                Some(r) if r.0 == f => r.2 = i + c.len_utf8(),
                _ => runs.push((f, i, i + c.len_utf8())),
            }
        }
        let shaped: Vec<_> = runs
            .iter()
            .flat_map(|&(f, a, b)| {
                shape(f, &para[a..b]).into_iter().map(move |mut g| {
                    g.cluster += a;
                    (f, g)
                })
            })
            .collect();
        let adv = |(f, g): &(usize, Glyph)| g.adv / FACES[*f].upem * t.size;
        let breaks: Vec<usize> = BREAKER.segment_str(para).collect();

        // Greedy fill. `start..end` are glyph indices of the current line.
        let mut start = 0;
        while start < shaped.len() || (shaped.is_empty() && start == 0) {
            let mut w = 0.0;
            let mut i = start;
            let mut last_break = None;
            while i < shaped.len() {
                let c = shaped[i].1.cluster;
                if i > start && c != shaped[i - 1].1.cluster && breaks.binary_search(&c).is_ok() {
                    last_break = Some(i);
                }
                w += adv(&shaped[i]);
                let blank = para[c..].starts_with(char::is_whitespace);
                if w > width && i > start && !blank {
                    break;
                }
                i += 1;
            }
            let mut end = if i >= shaped.len() { shaped.len() } else { last_break.unwrap_or(i) };
            // A word wider than the box is cut between clusters, never inside one.
            while end < shaped.len() && end > start + 1 && shaped[end].1.cluster == shaped[end - 1].1.cluster {
                end -= 1;
            }
            let line = &shaped[start..end];
            let trail: f32 = line
                .iter()
                .rev()
                .take_while(|g| para[g.1.cluster..].starts_with(char::is_whitespace))
                .map(adv)
                .sum();
            let lw = line.iter().map(adv).sum::<f32>() - trail;
            let x0 = match t.align {
                1 => (width - lw) / 2.0,
                2 => width - lw,
                _ => 0.0,
            }
            .max(0.0);
            let base = y + asc;
            out.lines.push([x0, x0 + lw, base]);
            let mut x = x0;
            let mut k = 0;
            while k < line.len() {
                let f = line[k].0;
                let n = line[k..].iter().take_while(|g| g.0 == f).count();
                let part = &line[k..k + n];
                let from = part.iter().map(|g| g.1.cluster).min().unwrap_or(0);
                let to = shaped.get(start + k + n).map_or(para.len(), |g| g.1.cluster).max(from);
                out.runs.push(Run {
                    face: f,
                    text: para[from..to].to_string(),
                    glyphs: part.iter().map(|g| Glyph { cluster: g.1.cluster - from, ..g.1.clone() }).collect(),
                    x,
                    y: base,
                });
                x += part.iter().map(adv).sum::<f32>();
                k += n;
            }
            y += line_h;
            if shaped.is_empty() {
                break;
            }
            start = end;
        }
    }
    out.height = y;
    out
}

/// Small per-thread cache: bounding boxes and tiles ask for the same layout many times.
fn cached<T: Clone + 'static>(
    cell: &'static std::thread::LocalKey<RefCell<HashMap<u64, T>>>,
    key: impl Hash,
    f: impl FnOnce() -> T,
) -> T {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut h);
    let k = h.finish();
    if let Some(v) = cell.with_borrow(|c| c.get(&k).cloned()) {
        return v;
    }
    let v = f();
    cell.with_borrow_mut(|c| {
        if c.len() > 2000 {
            c.clear();
        }
        c.insert(k, v.clone());
    });
    v
}

pub fn layout(t: &Text) -> Arc<Layout> {
    thread_local!(static C: RefCell<HashMap<u64, Arc<Layout>>> = RefCell::default());
    cached(&C, (&t.text, &t.font, t.size.to_bits(), t.width.to_bits(), t.align), || Arc::new(layout_uncached(t)))
}

/// A formula as one outline, in em units with the origin at the top left.
pub struct Formula {
    pub path: BezPath,
    pub w: f32,
    pub h: f32,
}

pub fn formula(latex: &str) -> Result<Arc<Formula>, String> {
    thread_local!(static C: RefCell<HashMap<u64, Result<Arc<Formula>, String>>> = RefCell::default());
    cached(&C, latex, || {
        // The layout engine is young; a strange formula must not take the app down.
        std::panic::catch_unwind(|| formula_uncached(latex)).unwrap_or_else(|_| Err("cannot lay out formula".into()))
    })
}

fn formula_uncached(latex: &str) -> Result<Arc<Formula>, String> {
    use ratex_types::{DisplayItem as D, PathCommand as P};
    let ast = ratex_parser::parse(latex).map_err(|e| e.to_string())?;
    let opts = ratex_layout::LayoutOptions::default();
    let dl = ratex_layout::to_display_list(&ratex_layout::layout(&ast, &opts));
    let mut path = BezPath::new();
    for it in &dl.items {
        match it {
            D::GlyphPath { x, y, scale, font, char_code, .. } => {
                let id = ratex_font::FontId::parse(font).unwrap_or(ratex_font::FontId::MainRegular);
                let ch = ratex_font::katex_ttf_glyph_char(id, *char_code);
                let want = FACES.iter().position(|f| f.name == id.as_str());
                let main = FACES.iter().position(|f| f.name == "Main-Regular").unwrap_or(0);
                // Thai inside \text{} is not in the KaTeX fonts.
                let Some(f) = want.into_iter().chain([main, 0, FALLBACK]).find(|f| has_glyph(*f, ch)) else { continue };
                let gid = FontRef::new(FACES[f].data).ok().and_then(|r| r.charmap().map(ch)).map_or(0, |g| g.to_u32());
                let s = scale / FACES[f].upem as f64;
                path.extend(Affine::translate((*x, *y)) * Affine::scale(s) * &*outline(f, gid));
            }
            D::Line { x, y, width, thickness, .. } => {
                path.extend(KRect::new(*x, y - thickness / 2.0, x + width, y + thickness / 2.0).to_path(0.01));
            }
            D::Rect { .. } => {}
            D::Path { x, y, commands, .. } => {
                let mut p = BezPath::new();
                for c in commands {
                    match *c {
                        P::MoveTo { x, y } => p.move_to((x, y)),
                        P::LineTo { x, y } => p.line_to((x, y)),
                        P::CubicTo { x1, y1, x2, y2, x, y } => p.curve_to((x1, y1), (x2, y2), (x, y)),
                        P::QuadTo { x1, y1, x, y } => p.quad_to((x1, y1), (x, y)),
                        P::Close => p.close_path(),
                    }
                }
                path.extend(Affine::translate((*x, *y)) * p);
            }
        }
    }
    Ok(Arc::new(Formula { path, w: dl.width as f32, h: dl.total_height() as f32 }))
}

pub fn math_size(m: &Math) -> (f32, f32) {
    match formula(&m.latex) {
        Ok(f) => ((f.w * m.size).max(m.size * 0.5), (f.h * m.size).max(m.size * 0.5)),
        Err(_) => (m.size * 0.6 * m.latex.chars().count().max(1) as f32, m.size * 1.3),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str, width: f32) -> Text {
        Text { pos: [0.0; 2], width, text: s.into(), font: "Sarabun".into(), size: 16.0, color: [0, 0, 0, 255], bold: false, underline: false, align: 0, fill: None }
    }

    #[test]
    fn thai_wraps_between_words() {
        let l = layout(&text("ฉันรักการเรียนวิชาคณิตศาสตร์และฟิสิกส์มาก", 110.0));
        assert!(l.lines.len() > 1);
        let lines: Vec<&str> = l.runs.iter().map(|r| r.text.as_str()).collect();
        for w in ["เรียน", "คณิต", "ฟิสิกส์"] {
            assert!(lines.iter().any(|r| r.contains(w)), "{w} was split: {lines:?}");
        }
    }

    #[test]
    fn all_text_is_kept_in_any_font() {
        for f in &FACES[..TEXT_FONTS] {
            let mut t = text("ผู้ใหญ่ ที่นี่ Hello 😀 x²\n\nก็", 60.0);
            t.font = f.name.into();
            let l = layout(&t);
            let s: String = l.runs.iter().map(|r| r.text.as_str()).collect();
            assert_eq!(s, t.text.replace('\n', ""), "{}", f.name);
            assert!(l.runs.iter().flat_map(|r| &r.glyphs).all(|g| g.id != 0), "missing glyph in {}", f.name);
        }
    }

    #[test]
    fn overlong_word_still_terminates() {
        let l = layout(&text(&"ผู้".repeat(60), 20.0));
        assert!(l.lines.len() > 10);
    }

    #[test]
    fn formulas() {
        for s in [r"\frac{a}{b}", r"\int_0^\infty e^{-x^2}\,dx=\frac{\sqrt{\pi}}{2}", r"\begin{pmatrix}1&2\\3&4\end{pmatrix}", r"\text{ก}+x"] {
            let f = formula(s).unwrap_or_else(|e| panic!("{s}: {e}"));
            assert!(f.w > 0.3 && f.h > 0.3 && f.path.elements().len() > 8, "{s}");
        }
        assert!(formula(r"\frac{a").is_err());
    }
}
