//! Handwriting recognition. Runs entirely on this computer; ink is never uploaded.
//!
//! * Text (Thai + English): openthaigpt/thai-trocr (Apache-2.0), exported to int8 ONNX.
//! * Math: TeXlet (AGPL-3.0 weights), fetched from its own page only if the user asks.

use crate::{
    model::*,
    render::{Assets, Scene, lock},
    text,
};
use rten::{Model, NodeId, Value, ValueOrView};
use rten_tensor::{AsView, Layout as _, NdTensor, Tensor};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Text,
    Math,
}

pub struct File {
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub mb: f32,
}

macro_rules! texlet {
    ($f:literal) => {
        // Pinned to one commit, so the hashes below keep matching.
        concat!("https://huggingface.co/aloudreader/texlet/resolve/d4585c397c478745e06eb48be234ee320a8327a8/onnx/int8/", $f)
    };
}
macro_rules! own {
    ($f:literal) => {
        concat!("https://github.com/siraxuth/lekha/releases/download/models-v1/", $f)
    };
}

impl What {
    pub fn files(self) -> &'static [File] {
        match self {
            What::Text => &[
                File { name: "encoder.onnx", url: own!("thai-text-encoder.onnx"), sha256: "a990b1ff2a02c62c67dc37ea936fb1268d47f5d7d7c67c96da9d0ecdf02d5974", mb: 86.0 },
                File { name: "decoder.onnx", url: own!("thai-text-decoder.onnx"), sha256: "b7f99b069b378a1eef8042f0cd6dd8243cfeafbb56974cc4c4a049bbdc44af12", mb: 19.0 },
                File { name: "vocab.json", url: own!("thai-text-vocab.json"), sha256: "02809a6111f64857ee1688cd3ea96f00cbcb0d6ebd60d5bf846366bd651a1c77", mb: 0.5 },
            ],
            What::Math => &[
                File { name: "encoder.onnx", url: texlet!("encoder.onnx"), sha256: "ee0a9d6f6fe1f85d23934773880fcbac826102b5a711db01f623a8a2002fd68f", mb: 15.3 },
                File { name: "decoder.onnx", url: texlet!("decoder.onnx"), sha256: "b2550e0fe2765dd9e19b7a2a0d60efea18e97e5e911d0d6ee81ae24dec0464ed", mb: 5.3 },
                File { name: "tokenizer_meta.json", url: texlet!("tokenizer_meta.json"), sha256: "f3eeeb0a71bd8e2af0df94c3bb211daa34ec25f5ee379730ef682f0943ba2614", mb: 0.1 },
            ],
        }
    }
    pub fn dir(self, models: &Path) -> PathBuf {
        models.join(match self {
            What::Text => "text",
            What::Math => "math",
        })
    }
    pub fn installed(self, models: &Path) -> bool {
        self.files().iter().all(|f| self.dir(models).join(f.name).is_file())
    }
}

struct Net {
    enc: Model,
    dec: Model,
    vocab: Vec<String>,
}

pub struct Recognizer {
    models: PathBuf,
    text: Mutex<Option<Arc<Net>>>,
    math: Mutex<Option<Arc<Net>>>,
}

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

impl Recognizer {
    pub fn new(models: PathBuf) -> Arc<Self> {
        Arc::new(Self { models, text: Mutex::default(), math: Mutex::default() })
    }

    fn net(&self, w: What) -> Res<Arc<Net>> {
        let mut slot = lock(match w {
            What::Text => &self.text,
            What::Math => &self.math,
        });
        if let Some(n) = &*slot {
            return Ok(n.clone());
        }
        let d = w.dir(&self.models);
        let vocab = match w {
            What::Text => serde_json::from_slice(&std::fs::read(d.join("vocab.json"))?)?,
            What::Math => {
                #[derive(serde::Deserialize)]
                struct Meta {
                    vocab: Vec<String>,
                }
                serde_json::from_slice::<Meta>(&std::fs::read(d.join("tokenizer_meta.json"))?)?.vocab
            }
        };
        let n = Arc::new(Net { enc: load(&d.join("encoder.onnx"))?, dec: load(&d.join("decoder.onnx"))?, vocab });
        *slot = Some(n.clone());
        Ok(n)
    }

    /// Free the models' memory; they load again when needed.
    pub fn unload(&self) {
        *lock(&self.text) = None;
        *lock(&self.math) = None;
    }

    pub fn read(&self, w: What, ink: &[Arc<Item>]) -> Result<String, String> {
        let go = || -> Res<String> {
            let net = self.net(w)?;
            match w {
                What::Text => {
                    let mut out = Vec::new();
                    for l in lines(ink) {
                        let s = read_line(&net, &l)?.0;
                        if !s.is_empty() {
                            out.push(s);
                        }
                    }
                    Ok(out.join("\n"))
                }
                What::Math => Ok(read_math(&net, ink)?.0),
            }
        };
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(go))
            .unwrap_or_else(|_| Err("recogniser crashed".into()))
            .map_err(|e| e.to_string())
    }
}

/// What a line of handwriting turned out to be.
#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    Text(String),
    Math(String),
    /// Better left as it was written.
    Unsure,
}

/// Below these the reading is more likely to spoil the note than to improve it.
/// Measured with the `confidence` test: below this, wrong readings outnumber right ones.
const SURE_TEXT: f32 = 0.74;
const SURE_MATH: f32 = 0.70;

/// A formula misread as text may well hold a stray Thai letter.
fn mostly_thai(s: &str) -> bool {
    let (t, n) = s.chars().filter(|c| !c.is_whitespace()).fold((0, 0), |(t, n), c| (t + thai(c) as usize, n + 1));
    2 * t > n
}

fn thai(c: char) -> bool {
    ('\u{0E01}'..='\u{0E5B}').contains(&c)
}

/// Do these letters look like a formula rather than words?
fn mathy(s: &str) -> bool {
    let n = |f: &dyn Fn(char) -> bool| s.chars().filter(|c| f(*c)).count();
    let words = s.split(|c: char| !c.is_alphabetic()).filter(|w| w.chars().count() >= 3 && !matches!(*w, "sin" | "cos" | "tan" | "log" | "lim" | "cot" | "sec")).count();
    let signs = n(&|c| "=+-−–×÷*/^<>≤≥()[]{}√∫∑π|".contains(c));
    let digits = n(&|c| c.is_ascii_digit());
    // Digits go to the formula reader as well: the text reader likes to double them.
    n(&thai) == 0 && words == 0 && (signs > 0 || digits > 0 || n(&|c: char| c.is_alphabetic()) > 0)
}

impl Recognizer {
    /// Read one line without knowing what it is.
    pub fn guess(&self, ink: &[Arc<Item>], stacked: bool, have: [bool; 2]) -> Result<Seen, String> {
        let go = || -> Res<Seen> {
            let text = if have[0] && !stacked { Some(read_line(&*self.net(What::Text)?, ink)?) } else { None };
            log::debug!("text {text:?}");
            let plain = |t: &Option<(String, f32)>| match t {
                Some((s, p)) if *p >= SURE_TEXT && !s.is_empty() => Seen::Text(s.clone()),
                _ => Seen::Unsure,
            };
            // Clear words, or Thai, need no second opinion; a doubtful reading may still be a formula.
            if !have[1] || text.as_ref().is_some_and(|t| mostly_thai(&t.0) || (t.1 >= SURE_TEXT && !mathy(&t.0))) {
                return Ok(plain(&text));
            }
            let (m, p) = read_math(&*self.net(What::Math)?, ink)?;
            let m = m.replace("\\limits", "");
            log::debug!("math {m} {p}");
            // A formula that is only words means the reader lost its way.
            // A dot or a small ring by itself is a bullet or a point in a drawing.
            if ["^\\circ", "\\circ", "\\bullet", "\\cdot", "."].contains(&m.trim()) {
                return Ok(Seen::Unsure);
            }
            let odd = ["\\text", "\\mathrm", "\\begin", "\\operatorname", "\\mathbb", "\\mathcal"].iter().any(|x| m.contains(x));
            if p >= SURE_MATH && !m.is_empty() && !odd && text::formula(&m).is_ok() {
                // Lone digits look better in the handwriting font.
                return Ok(if m.chars().all(|c| c.is_ascii_digit() || ".,".contains(c)) { Seen::Text(m) } else { Seen::Math(m) });
            }
            Ok(match plain(&text) {
                // A single letter is easily misread; leave it alone unless both agree.
                Seen::Text(s) if s.chars().count() < 2 || s.chars().any(|c| c.is_ascii_digit()) => Seen::Unsure,
                s => s,
            })
        };
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(go)).unwrap_or_else(|_| Err("recogniser crashed".into())).map_err(|e| e.to_string())
    }

    /// Load the models ahead of time, so the first line does not have to wait for them.
    pub fn warm(&self, have: [bool; 2]) {
        for (w, h) in [What::Text, What::Math].into_iter().zip(have) {
            if h && let Err(e) = self.net(w) {
                log::warn!("{w:?}: {e}");
            }
        }
    }
}

/// Text in a handwriting font standing on `base`, letters as tall as they were written.
/// `like` is the size used for the line before, kept when it is close.
pub fn neat(s: &str, ink: &[Arc<Item>], letter: f32, base: f32, like: Option<f32>, font: &str, color: Rgba) -> Arc<Item> {
    let b = crate::assist::path_bounds(ink);
    let mut t = Text { pos: [b.x0, 0.0], width: 20_000.0, text: s.into(), font: font.into(), size: 100.0, color, bold: false, underline: false, align: 0, fill: None };
    let wide = |t: &Text| text::layout(t).lines.iter().map(|l| l[1]).fold(1.0, f32::max);
    // Letters in these fonts are a little over half as tall as the font size.
    let tall = letter / 0.58;
    let across = b.w() / wide(&t) * 100.0;
    t.size = tall.min(across * 1.3).max(across * 0.7).clamp(8.0, 160.0);
    if let Some(l) = like
        && (0.7..1.45).contains(&(l / t.size))
    {
        t.size = l;
    }
    t.width = wide(&t) + t.size * 0.3;
    t.pos[1] = base - text::layout(&t).lines.first().map_or(t.size, |l| l[2]);
    Item::new(Kind::Text(t))
}

fn load(p: &Path) -> Res<Model> {
    // SAFETY requirement of mmap is that the file does not change; read it instead.
    Ok(Model::load(std::fs::read(p)?)?)
}

/// Group strokes into lines of writing, top to bottom.
pub fn lines(ink: &[Arc<Item>]) -> Vec<Vec<Arc<Item>>> {
    let mut v: Vec<(Rect, &Arc<Item>)> = ink
        .iter()
        .filter(|i| matches!(&i.kind, Kind::Stroke(s) if s.brush != Brush::Highlighter && s.brush != Brush::Shape))
        .map(|i| (i.bbox(), i))
        .collect();
    if v.is_empty() {
        return vec![];
    }
    // The typical letter height decides what counts as "the same line": Thai marks
    // sit well above and below their consonant and must stay with it.
    let mut hs: Vec<f32> = v.iter().map(|b| b.0.h()).collect();
    hs.sort_by(f32::total_cmp);
    let letter = hs[hs.len() * 2 / 3].max(4.0);
    v.sort_by(|a, b| b.0.h().total_cmp(&a.0.h()));
    let mut out: Vec<(Rect, Vec<Arc<Item>>)> = Vec::new();
    for (b, it) in v {
        let mid = (b.y0 + b.y1) / 2.0;
        let near = |r: &Rect| (r.y0 - mid).max(mid - r.y1).max(0.0);
        let best = out.iter_mut().min_by(|x, y| near(&x.0).total_cmp(&near(&y.0)));
        // Tall strokes come first and form the bands. Tone marks, vowels and dots join the
        // nearest band without stretching it, so lines do not creep into each other.
        match best {
            Some(l) if near(&l.0) < letter * 0.8 => {
                if b.y1.min(l.0.y1) - b.y0.max(l.0.y0) > b.h() * 0.5 {
                    l.0 = l.0.union(&b);
                }
                l.1.push(it.clone());
            }
            _ => out.push((b, vec![it.clone()])),
        }
    }
    // A stray mark that formed its own band belongs to its neighbour.
    let mut i = 0;
    while out.len() > 1 && i < out.len() {
        let r = out[i].0;
        let gap = |o: &Rect| (o.y0 - r.y1).max(r.y0 - o.y1).max(0.0);
        let j = (0..out.len()).filter(|j| *j != i).min_by(|x, y| gap(&out[*x].0).total_cmp(&gap(&out[*y].0)));
        match j {
            Some(j) if (r.h() < letter * 0.7 || out[i].1.len() * 4 < out[j].1.len()) && gap(&out[j].0) < letter * 1.2 => {
                let (_, v) = out.remove(i);
                out[if j > i { j - 1 } else { j }].1.extend(v);
            }
            _ => i += 1,
        }
    }
    out.sort_by(|a, b| a.0.y0.total_cmp(&b.0.y0));
    out.into_iter()
        .map(|(_, mut l)| {
            l.sort_by_key(|i| i.id);
            l
        })
        .collect()
}

/// Ink as dark strokes on white, `side`x`side`. Returns grey levels 0..=1.
/// `fit` keeps the aspect ratio and centres; otherwise the line is stretched to the square.
fn picture(ink: &[Arc<Item>], side: usize, pad: f32, fit: bool, outside: f32) -> Vec<f32> {
    let mut items: Vec<Item> = ink.iter().map(|i| (**i).clone()).collect();
    for i in &mut items {
        i.set_color([0, 0, 0, 255]);
    }
    let mut b = Rect::EMPTY;
    for i in &items {
        if let Kind::Stroke(s) = &i.kind {
            s.pts.iter().for_each(|p| b.add(p.x, p.y));
        }
    }
    let b = b.grow(b.h().max(8.0) * pad + 1.0);
    let scale = if fit { side as f32 / b.w().max(b.h()) } else { (side as f32 / b.h()).min(3000.0 / b.w()) };
    // Thin pens nearly vanish when shrunk to the model's input; keep lines legible.
    for i in &mut items {
        if let Kind::Stroke(s) = &mut i.kind {
            s.brush = Brush::Ball;
            s.width = s.width.max(b.h() * if fit { 0.02 } else { 0.035 });
        }
    }
    let scene = Scene {
        size: [b.x1, b.y1],
        bg: None,
        items: Arc::new(items.into_iter().map(Arc::new).collect()),
        hide: Arc::default(),
        assets: Assets::new(PathBuf::new()),
        dark: false,
        night: false,
    };
    let (w, h) = ((b.w() * scale).round().max(1.0), (b.h() * scale).round().max(1.0));
    let pm = scene.raster(scale, [b.x0 * scale, b.y0 * scale], w as u16, h as u16);
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let g: Vec<f32> = pm.data().iter().map(|p| 1.0 - p.a as f32 / 255.0).collect();
    if fit {
        let mut out = vec![outside; side * side];
        let (ox, oy) = ((side - w.min(side)) / 2, (side - h.min(side)) / 2);
        for y in 0..h.min(side) {
            for x in 0..w.min(side) {
                out[(y + oy) * side + x + ox] = g[y * w + x];
            }
        }
        return out;
    }
    // Area average down to the square, linear up.
    let mut out = Vec::with_capacity(side * side);
    for y in 0..side {
        for x in 0..side {
            let span = |i: usize, n: usize| {
                let k = n as f32 / side as f32;
                let (a, b) = (i as f32 * k, (i + 1) as f32 * k);
                (a as usize, (b.ceil() as usize).clamp(a as usize + 1, n))
            };
            let ((x0, x1), (y0, y1)) = (span(x, w), span(y, h));
            let mut s = 0.0;
            for yy in y0..y1 {
                s += g[yy * w + x0..yy * w + x1].iter().sum::<f32>();
            }
            out.push(s / ((x1 - x0) * (y1 - y0)) as f32);
        }
    }
    out
}

fn run(m: &Model, inputs: Vec<(&str, ValueOrView)>, outputs: &[&str]) -> Res<Vec<Value>> {
    let ins: Vec<(NodeId, ValueOrView)> = inputs.into_iter().map(|(n, v)| Ok((m.node_id(n)?, v))).collect::<Res<_>>()?;
    let outs: Vec<NodeId> = outputs.iter().map(|n| Ok(m.node_id(n)?)).collect::<Res<_>>()?;
    Ok(m.run(ins, &outs, None)?)
}

/// Best token and how sure the model is of it, 0..=1.
fn argmax(v: &Value) -> Res<(usize, f32)> {
    let t: Tensor<f32> = v.clone().try_into()?;
    let last = t.size(t.ndim() - 1);
    let d = t.to_vec();
    let row = &d[d.len() - last..];
    let best = (0..last).max_by(|&a, &b| row[a].total_cmp(&row[b])).unwrap_or(0);
    let sum: f32 = row.iter().map(|x| (x - row[best]).exp()).sum();
    Ok((best, 1.0 / sum))
}

fn read_line(net: &Net, ink: &[Arc<Item>]) -> Res<(String, f32)> {
    const S: usize = 384;
    let g = picture(ink, S, 0.18, false, 1.0);
    let mut px = Vec::with_capacity(3 * S * S);
    for _ in 0..3 {
        px.extend(g.iter().map(|v| v * 2.0 - 1.0));
    }
    let x = NdTensor::from_data([1, 3, S, S], px);
    let hidden = run(&net.enc, vec![("pixel_values", x.into())], &["hidden"])?.remove(0);
    let mut ids: Vec<i32> = vec![5];
    let mut sure = Sure::default();
    while ids.len() < 96 {
        let t = NdTensor::from_data([1, ids.len()], ids.clone());
        let l = run(&net.dec, vec![("ids", t.into()), ("hidden", (&hidden).into())], &["logits"])?;
        let (n, p) = argmax(&l[0])?;
        let n = n as i32;
        sure.add(p);
        // 6 ends the line. Endless repetition means the model has lost its place.
        if n == 6 || (ids.len() > 8 && ids[ids.len() - 6..].iter().all(|i| *i == n)) {
            break;
        }
        ids.push(n);
    }
    let s: String = ids[1..].iter().filter_map(|i| net.vocab.get(*i as usize)).map(String::as_str).collect();
    Ok((tidy(&s.replace('▁', " ")), sure.get()))
}

/// Confidence of a whole reading: the mean, pulled down by its weakest token.
#[derive(Default)]
struct Sure(f32, u32, Option<f32>);
impl Sure {
    fn add(&mut self, p: f32) {
        self.0 += p.max(1e-4).ln();
        self.1 += 1;
        self.2 = Some(self.2.unwrap_or(1.0).min(p));
    }
    fn get(&self) -> f32 {
        let mean = (self.0 / self.1.max(1) as f32).exp();
        mean * 0.6 + self.2.unwrap_or(0.0) * 0.4
    }
}

/// Repair Thai spelled with split vowels and doubled marks.
pub fn tidy(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.trim().replace("ํา", "ำ").replace("เเ", "แ").chars() {
        let mark = matches!(c, '\u{0E31}' | '\u{0E34}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}');
        if !(mark && out.ends_with(c)) {
            out.push(c);
        }
    }
    out
}

fn read_math(net: &Net, ink: &[Arc<Item>]) -> Res<(String, f32)> {
    const S: usize = 384;
    let g = picture(ink, S, 0.02, true, 0.0);
    let px: Vec<f32> = g.iter().map(|v| (v - 0.7931) / 0.1738).collect();
    let x = NdTensor::from_data([1, 1, S, S], px);
    const CROSS: [&str; 4] = ["cross_k_0", "cross_v_0", "cross_k_1", "cross_v_1"];
    let cross = run(&net.enc, vec![("pixel_values", x.into())], &CROSS)?;
    let mut past: Vec<Value> = (0..4).map(|_| Tensor::<f32>::zeros(&[1, 16, 0, 24]).into()).collect();
    let (mut tok, mut out) = (0i32, Vec::new());
    let mut sure = Sure::default();
    for _ in 0..400 {
        let ids = NdTensor::from_data([1, 1], vec![tok]);
        let mut inp: Vec<(&str, ValueOrView)> = vec![("input_ids", ids.into())];
        for (n, v) in ["past_k_0", "past_v_0", "past_k_1", "past_v_1"].into_iter().zip(&past) {
            inp.push((n, v.into()));
        }
        for (n, v) in CROSS.into_iter().zip(&cross) {
            inp.push((n, v.into()));
        }
        let mut r = run(&net.dec, inp, &["logits", "present_k_0", "present_v_0", "present_k_1", "present_v_1"])?;
        let (t, p) = argmax(&r[0])?;
        tok = t as i32;
        sure.add(p);
        if tok == 2 {
            break;
        }
        past = r.drain(1..).collect();
        if tok > 3 {
            out.extend(net.vocab.get(tok as usize).cloned());
        }
    }
    Ok((join_latex(&out), sure.get()))
}

/// Join tokens, keeping a space only where a command would swallow the next letter.
pub fn join_latex(toks: &[String]) -> String {
    let mut s = String::new();
    for t in toks {
        let cmd = s.rfind('\\').is_some_and(|i| i + 1 < s.len() && s[i + 1..].chars().all(|c| c.is_ascii_alphabetic()));
        if cmd && t.starts_with(|c: char| c.is_ascii_alphabetic()) {
            s.push(' ');
        }
        s.push_str(t);
    }
    s
}

/// Typeset recognised writing at the place and size of the ink it replaces.
pub fn place(w: What, result: &str, ink: &[Arc<Item>], font: &str, color: Rgba) -> Vec<Arc<Item>> {
    let b = crate::ink::bounds(ink);
    match w {
        What::Text => {
            let n = result.lines().count().max(1) as f32;
            let mut t = Text {
                pos: [b.x0, b.y0],
                width: 10_000.0,
                text: result.into(),
                font: font.into(),
                size: (b.h() / n / 1.45).clamp(9.0, 72.0),
                color,
                bold: false,
                underline: false,
                align: 0,
                fill: None,
            };
            let widest = text::layout(&t).lines.iter().map(|l| l[1]).fold(1.0, f32::max);
            // Typeset text should cover about the width that was written on.
            t.size = (t.size * (b.w() / widest)).clamp(9.0, t.size * 1.25);
            t.width = text::layout(&t).lines.iter().map(|l| l[1]).fold(1.0, f32::max) + t.size;
            vec![Item::new(Kind::Text(t))]
        }
        What::Math => {
            let Ok(f) = text::formula(result) else { return vec![] };
            let size = (b.h() / f.h.max(0.5)).min(b.w() / f.w.max(0.5) * 1.1).clamp(10.0, 72.0);
            vec![Item::new(Kind::Math(Math { pos: [b.x0, b.y0], size, color, latex: result.into() }))]
        }
    }
}

/// Pen strokes traced from a font, for tests and scripted checks.
pub mod sample {
    use super::*;
    use vello_cpu::kurbo::{ParamCurve, PathEl, PathSeg};

    /// Fake handwriting: trace the outlines of a font as pen strokes.
    pub fn trace(p: &vello_cpu::kurbo::BezPath, width: f32) -> Vec<Arc<Item>> {
        let mut out = vec![];
        let mut cur: Vec<Pt> = vec![];
        let mut flush = |cur: &mut Vec<Pt>| {
            if cur.len() > 1 {
                out.push(Item::new(Kind::Stroke(Stroke { brush: Brush::Ball, color: [0, 0, 0, 255], width, fill: None, dashed: false, pts: std::mem::take(cur), at: 0 })));
            }
            cur.clear();
        };
        let mut segs = p.segments().peekable();
        for el in p.elements() {
            if let PathEl::MoveTo(_) = el {
                flush(&mut cur);
                continue;
            }
            if matches!(el, PathEl::ClosePath) {
                if let Some(PathSeg::Line(l)) = segs.peek().copied()
                    && cur.first().is_some_and(|f| (f.x as f64 - l.p1.x).abs() < 1e-3 && (f.y as f64 - l.p1.y).abs() < 1e-3)
                {
                    segs.next();
                    cur.push(Pt { x: l.p1.x as f32, y: l.p1.y as f32, p: 0.5, t: 0 });
                }
                continue;
            }
            let Some(s) = segs.next() else { break };
            for i in 0..=8 {
                let q = s.eval(i as f64 / 8.0);
                cur.push(Pt { x: q.x as f32, y: q.y as f32, p: 0.5, t: 0 });
            }
        }
        flush(&mut cur);
        out
    }

    pub fn write(s: &str, font: &str, x: f32, y: f32, size: f32) -> Vec<Arc<Item>> {
        let t = Text { pos: [x, y], width: 9999.0, text: s.into(), font: font.into(), size, color: [0; 4], bold: false, underline: false, align: 0, fill: None };
        let mut p = vello_cpu::kurbo::BezPath::new();
        for r in &text::layout(&t).runs {
            let k = size / text::FACES[r.face].upem;
            let mut cx = x + r.x;
            for g in &r.glyphs {
                use vello_cpu::kurbo::Affine;
                p.extend(Affine::translate(((cx + g.dx * k) as f64, (y + r.y - g.dy * k) as f64)) * Affine::scale(k as f64) * &*text::outline(r.face, g.id));
                cx += g.adv * k;
            }
        }
        trace(&p, size * 0.07) // thick enough to close the outlines into solid strokes
    }
}

#[cfg(test)]
pub mod tests {
    use super::{sample::*, *};

    fn reader() -> Option<Arc<Recognizer>> {
        let d = dirs::data_dir()?.join("lekha/models");
        (What::Text.installed(&d) && What::Math.installed(&d)).then(|| Recognizer::new(d))
    }

    #[test]
    fn groups_lines() {
        let mut v = write("ที่นี่ ผู้ใหญ่ ปั้น", "Mali", 0.0, 0.0, 30.0);
        v.extend(write("ญู ฐุ น้ำ เรียน", "Mali", 0.0, 46.0, 30.0));
        let l = lines(&v);
        assert_eq!(l.len(), 2, "{:?}", l.iter().map(|l| (l.len(), crate::ink::bounds(l))).collect::<Vec<_>>());
    }

    #[test]
    fn cleans_up() {
        assert_eq!(tidy(" น้ํา เเม่ ก่่อน "), "น้ำ แม่ ก่อน");
        let t = |v: &[&str]| join_latex(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(t(&["\\alpha", "x", "+", "\\frac", "{", "a", "}", "{", "b", "}"]), "\\alpha x+\\frac{a}{b}");
    }

    #[test]
    fn reads_text_in_rust() {
        let Some(r) = reader() else { return };
        let mut v = write("สวัสดีครับ วันนี้เรียนฟิสิกส์", "Mali", 0.0, 0.0, 30.0);
        v.extend(write("Hello world", "Itim", 0.0, 60.0, 30.0));
        let s = r.read(What::Text, &v).unwrap();
        println!("{s}");
        let (th, en) = s.split_once('\n').expect("two lines");
        assert_eq!(th, "สวัสดีครับ วันนี้เรียนฟิสิกส์");
        // Traced outlines are odd "handwriting"; one wrong letter is the model, not our code.
        assert!(en.ends_with("ello world"), "{en}");
    }

    #[test]
    fn reads_math_in_rust() {
        let Some(r) = reader() else { return };
        for want in ["\\frac{a}{b}", "x^{2}+y^{2}=z^{2}"] {
            let f = text::formula(want).unwrap();
            let ink = trace(&(vello_cpu::kurbo::Affine::scale(40.0) * &f.path), 1.0);
            let got = r.read(What::Math, &ink).unwrap();
            println!("{want} -> {got}");
            assert_eq!(got.replace(' ', ""), want);
        }
    }

    /// Pretend handwriting with tremble and uneven letters.
    fn shaky(s: &str, font: &str, amount: f32) -> Vec<Arc<Item>> {
        let mut k = 7u32;
        let mut r = move || {
            k = k.wrapping_mul(1664525).wrapping_add(1013904223);
            (k >> 8) as f32 / 16_777_216.0 - 0.5
        };
        write(s, font, 40.0, 40.0, 30.0)
            .iter()
            .map(|i| {
                let mut c = (**i).clone();
                c.transform([0.0; 2], 1.0, 1.0, 0.0, [r() * amount, r() * amount]);
                Arc::new(c)
            })
            .collect()
    }

    #[test]
    fn guesses_what_a_line_is() {
        let Some(r) = reader() else { return };
        for (s, amount) in [("สวัสดีครับ", 0.0), ("วันนี้เรียนฟิสิกส์", 1.5), ("พลังงานจลน์", 2.0), ("hello world", 1.0), ("12345", 1.0), ("2x+5=9", 1.0), ("asdkjhq", 3.0), ("สวัสดี", 9.0)] {
            let t = std::time::Instant::now();
            let v = shaky(s, "Mali", amount);
            println!("{s} ±{amount} -> {:?} {:?} in {:?}", read_line(&r.net(What::Text).unwrap(), &v).unwrap(), r.guess(&v, false, [true; 2]).unwrap(), t.elapsed());
        }
        for want in ["\\frac{a}{b}", "x^{2}+y^{2}=z^{2}", "\\sqrt{x+1}", "\\int_{0}^{1}x^{2}dx", "F=ma", "v^{2}=u^{2}+2as"] {
            let f = text::formula(want).unwrap();
            let ink = trace(&(vello_cpu::kurbo::Affine::scale(40.0) * &f.path), 1.0);
            let h = crate::assist::letter(&ink);
            println!("{want} -> {:?} {:?}", r.guess(&ink, crate::assist::stacked(&ink, h), [true; 2]).unwrap(), read_math(&r.net(What::Math).unwrap(), &ink).unwrap());
        }
        assert_eq!(r.guess(&shaky("สวัสดีครับ", "Mali", 0.0), false, [true; 2]).unwrap(), Seen::Text("สวัสดีครับ".into()));
        let f = text::formula("x^{2}+y^{2}=z^{2}").unwrap();
        let ink = trace(&(vello_cpu::kurbo::Affine::scale(40.0) * &f.path), 1.0);
        assert_eq!(r.guess(&ink, false, [true; 2]).unwrap(), Seen::Math("x^{2}+y^{2}=z^{2}".into()));
    }

    #[test]
    fn stray_thai_does_not_hide_a_formula() {
        assert!(!mostly_thai("ช/ =   - 2/s") && !mostly_thai("J^ == ชnQ") && !mostly_thai(""));
        assert!(mostly_thai("แรงลัพธ์ F") && mostly_thai("ก"));
    }

    /// Prints how sure the reader is of right and wrong readings; for choosing `SURE_TEXT`.
    #[test]
    #[ignore = "measurement"]
    fn confidence() {
        let Some(r) = reader() else { return };
        let net = r.net(What::Text).unwrap();
        let lines = ["การเคลื่อนที่แบบวงกลม", "แรงลัพธ์เท่ากับศูนย์", "ความเร่งเข้าสู่ศูนย์กลาง", "ประเทศไทย", "การบ้านวันศุกร์", "สอบกลางภาค", "โครงสร้างข้อมูล", "น้ำหนักและมวล", "ปฏิกิริยาเคมี", "อ่านหนังสือบทที่สอง", "ประชุมบ่ายวันนี้", "เซลล์พืชและสัตว์", "Newton second law", "homework for Monday", "cell membrane", "Data structure", "chapter two", "energy", "ฝนตกหนัก", "ใบไม้สีเขียว"];
        let mut v = vec![];
        for s in lines {
            for (font, amount) in [("Mali", 1.0), ("Itim", 2.5), ("Mali", 4.0)] {
                let (got, p) = read_line(&net, &shaky(s, font, amount)).unwrap();
                v.push((p, got == s, s, got));
            }
        }
        v.sort_by(|a, b| b.0.total_cmp(&a.0));
        v.iter().for_each(|x| println!("{:.3} {} {} -> {}", x.0, if x.1 { "ok " } else { "BAD" }, x.2, x.3));
    }

    #[test]
    fn neat_text_stands_on_the_line() {
        for s in ["กา", "น้ำ", "ปู่ย่า", "Lekha"] {
            let ink = write(s, "Mali", 100.0, 50.0, 30.0);
            let h = crate::assist::letter(&ink);
            let i = neat(s, &ink, h, 90.0, None, "Mali", [0, 0, 0, 255]);
            let Kind::Text(t) = &i.kind else { panic!() };
            let l = text::layout(t);
            assert!((t.pos[1] + l.lines[0][2] - 90.0).abs() < 0.01);
            assert!((t.size / 30.0 - 1.0).abs() < 0.3, "{s}: {}", t.size);
        }
    }

    #[test]
    fn placed_text_fits_the_ink() {
        let ink = write("สวัสดี", "Mali", 100.0, 50.0, 30.0);
        let b = crate::ink::bounds(&ink);
        let t = place(What::Text, "สวัสดี", &ink, "Mali", [0, 0, 0, 255])[0].bbox();
        assert!((t.w() / b.w() - 1.0).abs() < 0.6 && (t.x0 - b.x0).abs() < 1.0, "{t:?} {b:?}");
    }
}
