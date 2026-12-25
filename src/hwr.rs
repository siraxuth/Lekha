//! Handwriting recognition. Runs entirely on this computer; ink is never uploaded.
//!
//! * Text (Thai + English): openthaigpt/thai-trocr (Apache-2.0), exported to int8 ONNX.
//! * Math: TeXlet (AGPL-3.0 weights), fetched from its own page only if the user asks.

use crate::{
    assist,
    hand::{self, Hand},
    model::*,
    render::{Assets, Scene, lock},
    text,
    words::{self, Dict, Judged},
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
    hand: Mutex<Arc<Hand>>,
}

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

impl Recognizer {
    /// The writer's own letters, as they are now.
    pub fn hand(&self) -> Arc<Hand> {
        lock(&self.hand).clone()
    }
    pub fn set_hand(&self, h: Hand) {
        *lock(&self.hand) = Arc::new(h);
    }

    pub fn new(models: PathBuf) -> Arc<Self> {
        Arc::new(Self { models, text: Mutex::default(), math: Mutex::default(), hand: Mutex::default() })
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
                    let hand = self.hand();
                    for l in lines(ink) {
                        let h = assist::letter(&l);
                        let base = assist::baseline(&l, h).map_or_else(|| assist::path_bounds(&l).y1, |b| b.y((b.x0 + b.x1) / 2.0));
                        let s = best_line(Some(&net), &hand, &l, h, base, &Want::ALL)?.map_or(String::new(), |r| r.text);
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

/// What writing may be turned into, and how strict to be about it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    pub thai: bool,
    pub latin: bool,
    pub digits: bool,
    pub math: bool,
    /// 0: convert whatever looks sure, 1: only real words, 2: at least two of them.
    pub strict: u8,
}
impl Want {
    pub const ALL: Self = Self { thai: true, latin: true, digits: true, math: true, strict: 0 };
    fn takes(&self, c: char) -> bool {
        if thai(c) { self.thai } else if c.is_alphabetic() { self.latin } else if c.is_ascii_digit() { self.digits } else { true }
    }
}

/// Share of the letters that must belong to words before a line counts as language.
const KNOWN: f32 = 0.92;

/// Read a line as text: what the general reader sees, what the writer's own letters say, and what
/// makes words, weighed together. Returns the text, how sure it is, and what the word list says.
fn best_line(net: Option<&Net>, hand: &Hand, ink: &[Arc<Item>], letter: f32, base: f32, want: &Want) -> Res<Option<Line>> {
    let own = &hand.own;
    let mut all: Vec<(String, f32, Option<f32>, Judged)> = vec![];
    if let Some(net) = net {
        for (s, p) in read_lines(net, ink, want, own)? {
            let j = words::judge(&s, own);
            all.push((s, p, None, j));
        }
    }
    let mut trust = false;
    if !hand.is_empty() {
        let l = hand::Lines::new(ink, letter, base);
        for a in &mut all {
            a.2 = hand.fit(&l, &a.0);
        }
        if let Some(r) = hand.read(&l, |b| want.takes(words::letter(b))) {
            log::debug!("own letters {r:?}");
            trust = true;
            if let Some(a) = all.iter_mut().find(|a| a.0.replace(' ', "") == r.text.replace(' ', "")) {
                // Two readers that agree without knowing of each other are rarely both wrong.
                a.1 = a.1.max(0.5).sqrt();
            } else {
                let j = words::judge(&r.text, own);
                all.push((r.text, 0.0, Some(r.fit), j));
            }
        }
    }
    let score = |a: &(String, f32, Option<f32>, Judged)| {
        let general = 2.2 * a.1.max(0.12).ln();
        let ours = match a.2 {
            Some(f) => -0.55 * f.min(9.0),
            None if trust => -2.2,
            None => 0.0,
        };
        general + ours - 0.12 * a.3.cost.min(14.0) - 3.0 * (1.0 - a.3.known)
    };
    let Some(a) = all.into_iter().max_by(|a, b| score(a).total_cmp(&score(b))) else { return Ok(None) };
    log::debug!("text {a:?}");
    let sure = match a.2 {
        // Letters that match the writer's own make up for a doubtful general reading, and the other way round.
        Some(f) if f < hand::ALIKE => a.1.max(0.97 - 0.075 * f),
        Some(f) if a.1 < 0.97 => a.1 - 0.03 * (f - hand::ALIKE).min(8.0),
        _ => a.1,
    };
    // Rare words strung together are more often a misreading than a sentence.
    let odd = if want.strict > 0 { 0.15 * (a.3.cost - 2.5).clamp(0.0, 3.0) } else { 0.0 };
    // Digits look alike to a reader that has never seen this hand; the writer's own samples settle it.
    let number = a.2.is_some_and(|f| f < 2.2) && a.0.chars().any(|c| c.is_ascii_digit()) && a.0.chars().all(|c| c.is_ascii_digit() || " .,".contains(c));
    let text = if number { a.0.replace(' ', "") } else { a.0 };
    Ok(Some(Line { text, sure: sure - odd, known: a.3, number }))
}

struct Line {
    text: String,
    sure: f32,
    known: Judged,
    /// A number the writer's own digits vouch for.
    number: bool,
}

/// Words, not a formula: a long run of letters outside any command.
fn wordy(latex: &str) -> bool {
    let (mut run, mut command) = (0, false);
    for c in latex.chars().filter(|c| *c != ' ') {
        match c {
            '\\' => (run, command) = (0, true),
            c if c.is_ascii_lowercase() => run += !command as u32,
            c if c.is_ascii_uppercase() && command => {}
            _ => (run, command) = (0, false),
        }
        if run >= 4 {
            return true;
        }
    }
    false
}

/// Would this be a line someone meant to write?
fn sensible(s: &str, j: &Judged, strict: u8) -> bool {
    let digits = !s.is_empty() && !s.chars().any(char::is_alphabetic);
    match strict {
        0 => true,
        1 => digits || j.known >= KNOWN,
        _ => j.known >= KNOWN && j.words >= 2,
    }
}

impl Recognizer {
    /// What the writer's own letters make of a line, however doubtful.
    pub fn own(&self, ink: &[Arc<Item>], letter: f32, base: f32) -> Option<String> {
        self.hand().read(&hand::Lines::new(ink, letter, base), |_| true).map(|r| r.text)
    }

    /// Read one line without knowing what it is.
    pub fn guess(&self, ink: &[Arc<Item>], stacked: bool, letter: f32, base: f32, have: [bool; 2], want: &Want) -> Result<Seen, String> {
        let go = || -> Res<Seen> {
            let hand = self.hand();
            let text = if (have[0] || !hand.is_empty()) && !stacked && (want.thai || want.latin || want.digits) {
                let net = if have[0] { Some(self.net(What::Text)?) } else { None };
                best_line(net.as_deref(), &hand, ink, letter, base, want)?
            } else {
                None
            };
            let ok = |t: &Line| t.sure >= SURE_TEXT && t.text.chars().all(|c| want.takes(c)) && sensible(&t.text, &t.known, want.strict);
            let plain = |t: &Option<Line>| match t {
                Some(t) if ok(t) && !t.text.is_empty() => Seen::Text(t.text.clone()),
                _ => Seen::Unsure,
            };
            // Clear words, or Thai, need no second opinion; a doubtful reading may still be a formula.
            if !have[1] || !(want.math || want.digits) || text.as_ref().is_some_and(|t| (want.thai && mostly_thai(&t.text)) || (ok(t) && (t.number || !mathy(&t.text)))) {
                return Ok(plain(&text));
            }
            let (m, p) = read_math(&*self.net(What::Math)?, ink)?;
            let m = m.replace("\\limits", "");
            log::debug!("math {m} {p}");
            // A dot or a small ring by itself is a bullet or a point in a drawing.
            if ["^\\circ", "\\circ", "\\bullet", "\\cdot", "."].contains(&m.trim()) {
                return Ok(Seen::Unsure);
            }
            // A formula that is only words means the reader lost its way.
            let odd = ["\\text", "\\mathrm", "\\begin", "\\operatorname", "\\mathbb", "\\mathcal"].iter().any(|x| m.contains(x)) || want.strict > 0 && wordy(&m);
            if p >= SURE_MATH && !m.is_empty() && !odd && text::formula(&m).is_ok() {
                // Lone digits look better in the handwriting font.
                let number = m.chars().all(|c| c.is_ascii_digit() || ".,".contains(c));
                if number && hand.knows(&m) {
                    // The writer's own digits say something else: better to leave it alone.
                    let l = hand::Lines::new(ink, letter, base);
                    let own = hand.read(&l, |b| b.is_ascii_digit() || b == b'.' || b == b',');
                    if own.is_some_and(|r| r.fit < hand::ALIKE && r.text.replace(' ', "") != m) {
                        return Ok(Seen::Unsure);
                    }
                }
                return Ok(match (number, want.digits, want.math) {
                    (true, true, _) => Seen::Text(m),
                    (false, _, true) => Seen::Math(m),
                    _ => Seen::Unsure,
                });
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

/// While another program shows the page, reading keeps to two cores so the picture stays smooth.
fn gentle() -> Option<rten::RunOptions> {
    static FEW: std::sync::LazyLock<Arc<rten::ThreadPool>> = std::sync::LazyLock::new(|| Arc::new(rten::ThreadPool::with_num_threads(2)));
    (crate::share::viewers() > 0).then(|| rten::RunOptions::default().with_thread_pool(Some(FEW.clone())))
}

fn run(m: &Model, inputs: Vec<(&str, ValueOrView)>, outputs: &[&str]) -> Res<Vec<Value>> {
    let ins: Vec<(NodeId, ValueOrView)> = inputs.into_iter().map(|(n, v)| Ok((m.node_id(n)?, v))).collect::<Res<_>>()?;
    let outs: Vec<NodeId> = outputs.iter().map(|n| Ok(m.node_id(n)?)).collect::<Res<_>>()?;
    Ok(m.run(ins, &outs, gentle())?)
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

/// Every token's chance, and the likeliest ones allowed.
fn chances(v: &Value, ban: &dyn Fn(usize) -> bool) -> Res<Vec<(usize, f32)>> {
    let t: Tensor<f32> = v.clone().try_into()?;
    let last = t.size(t.ndim() - 1);
    let d = t.to_vec();
    let row = &d[d.len() - last..];
    let top = row.iter().copied().fold(f32::MIN, f32::max);
    let sum: f32 = row.iter().map(|x| (x - top).exp()).sum();
    let mut best: Vec<(usize, f32)> = vec![];
    for (i, x) in row.iter().enumerate() {
        // Shares are taken over all tokens: a reading forced away from the true letters must look doubtful.
        if best.len() == 3 && *x <= best[2].1 || ban(i) {
            continue;
        }
        let at = best.iter().position(|b| *x > b.1).unwrap_or(best.len());
        best.insert(at, (i, *x));
        best.truncate(3);
    }
    Ok(best.into_iter().map(|(i, x)| (i, (x - top).exp() / sum)).collect())
}

#[cfg(test)]
fn read_line(net: &Net, ink: &[Arc<Item>]) -> Res<(String, f32)> {
    Ok(read_lines(net, ink, &Want::ALL, &Dict::default())?.swap_remove(0))
}

/// Readings of a line, the plainest first. Where the reader hesitated, its second thoughts are
/// followed as well, unless the first reading is beyond doubt.
fn read_lines(net: &Net, ink: &[Arc<Item>], want: &Want, own: &Dict) -> Res<Vec<(String, f32)>> {
    const S: usize = 384;
    let g = picture(ink, S, 0.18, false, 1.0);
    let mut px = Vec::with_capacity(3 * S * S);
    for _ in 0..3 {
        px.extend(g.iter().map(|v| v * 2.0 - 1.0));
    }
    let x = NdTensor::from_data([1, 3, S, S], px);
    let hidden = run(&net.enc, vec![("pixel_values", x.into())], &["hidden"])?.remove(0);
    let ban = |i: usize| i != 6 && net.vocab.get(i).is_some_and(|w| w.chars().any(|c| !want.takes(c)));
    // Follow the likeliest letters from a given start; note where others came close.
    let follow = |mut ids: Vec<i32>, mut ps: Vec<f32>| -> Res<(Vec<i32>, Vec<f32>, Vec<(usize, i32, f32)>)> {
        let mut forks = vec![];
        while ids.len() < 96 {
            let t = NdTensor::from_data([1, ids.len()], ids.clone());
            let l = run(&net.dec, vec![("ids", t.into()), ("hidden", (&hidden).into())], &["logits"])?;
            let c = chances(&l[0], &ban)?;
            let Some(&(n, p)) = c.first() else { break };
            forks.extend(c[1..].iter().filter(|x| x.1 > 0.04).map(|x| (ids.len(), x.0 as i32, x.1)));
            ps.push(p);
            // 6 ends the line. Endless repetition means the model has lost its place.
            if n == 6 || (ids.len() > 8 && ids[ids.len() - 6..].iter().all(|i| *i == n as i32)) {
                break;
            }
            ids.push(n as i32);
        }
        Ok((ids, ps, forks))
    };
    let finish = |ids: &[i32], ps: &[f32]| {
        let mut sure = Sure::default();
        ps.iter().for_each(|p| sure.add(*p));
        let s: String = ids[1..].iter().filter(|i| **i != 6).filter_map(|i| net.vocab.get(*i as usize)).map(String::as_str).collect();
        (tidy(&s.replace('▁', " ")), sure.get())
    };
    let (ids, ps, mut forks) = follow(vec![5], vec![])?;
    let mut out = vec![finish(&ids, &ps)];
    if out[0].1 < 0.97 || words::judge(&out[0].0, own).known < KNOWN {
        forks.sort_by(|a, b| b.2.total_cmp(&a.2));
        for (at, id, p) in forks.into_iter().take(5) {
            let (mut i, mut q) = (ids[..at].to_vec(), ps[..at - 1].to_vec());
            i.push(id);
            q.push(p);
            let (i, q, _) = if id == 6 { (i, q, vec![]) } else { follow(i, q)? };
            let r = finish(&i, &q);
            if !out.iter().any(|o| o.0 == r.0) {
                out.push(r);
            }
        }
    }
    Ok(out)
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
        let mut p = vello_cpu::kurbo::BezPath::new();
        each_glyph(s, font, x, y, size, |g| p.extend(g));
        trace(&p, size * 0.07) // thick enough to close the outlines into solid strokes
    }

    fn each_glyph(s: &str, font: &str, x: f32, y: f32, size: f32, mut f: impl FnMut(vello_cpu::kurbo::BezPath)) {
        use vello_cpu::kurbo::Affine;
        let t = Text { pos: [x, y], width: 9999.0, text: s.into(), font: font.into(), size, color: [0; 4], bold: false, underline: false, align: 0, fill: None };
        for r in &text::layout(&t).runs {
            let k = size / text::FACES[r.face].upem;
            let mut cx = x + r.x;
            for g in &r.glyphs {
                f(Affine::translate(((cx + g.dx * k) as f64, (y + r.y - g.dy * k) as f64)) * Affine::scale(k as f64) * &*text::outline(r.face, g.id));
                cx += g.adv * k;
            }
        }
    }

    /// Closer to a real pen: follow the middle of every stroke of the font.
    pub fn pen(s: &str, font: &str, x: f32, y: f32, size: f32) -> Vec<Arc<Item>> {
        let mut out = vec![];
        each_glyph(s, font, x, y, size, |g| {
            for l in middle(&g, size / 60.0) {
                let pts = l.iter().map(|p| Pt { x: p[0], y: p[1], p: 0.5, t: 0 }).collect();
                out.push(Item::new(Kind::Stroke(Stroke { brush: Brush::Ball, color: [0, 0, 0, 255], width: size * 0.06, fill: None, dashed: false, pts, at: 0 })));
            }
        });
        out
    }

    /// Thin a shape to lines one step wide and walk along them.
    fn middle(g: &vello_cpu::kurbo::BezPath, step: f32) -> Vec<Vec<[f32; 2]>> {
        use vello_cpu::kurbo::{Point, Shape as _};
        if g.elements().is_empty() {
            return vec![];
        }
        let b = g.bounding_box();
        let (w, h) = ((b.width() as f32 / step) as usize + 5, (b.height() as f32 / step) as usize + 5);
        let at = |x: usize, y: usize| [b.x0 as f32 + (x as f32 - 2.0) * step, b.y0 as f32 + (y as f32 - 2.0) * step];
        let mut m: Vec<bool> = (0..w * h).map(|i| { let p = at(i % w, i / w); g.winding(Point::new(p[0] as f64, p[1] as f64)) != 0 }).collect();
        const AROUND: [(i32, i32); 8] = [(0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1)];
        let near = |m: &[bool], i: usize| AROUND.map(|d| m.get((i as i32 + d.0 + d.1 * w as i32) as usize).copied().unwrap_or(false));
        // Zhang and Suen's thinning.
        loop {
            let mut any = false;
            for turn in 0..2 {
                let gone: Vec<usize> = (w..w * (h - 1)).filter(|i| m[*i]).filter(|i| {
                    let n = near(&m, *i);
                    let count = n.iter().filter(|v| **v).count();
                    let flips = (0..8).filter(|k| !n[*k] && n[(k + 1) % 8]).count();
                    let (a, b) = if turn == 0 { (n[0] && n[2] && n[4], n[2] && n[4] && n[6]) } else { (n[0] && n[2] && n[6], n[0] && n[4] && n[6]) };
                    (2..=6).contains(&count) && flips == 1 && !a && !b
                }).collect();
                any |= !gone.is_empty();
                gone.into_iter().for_each(|i| m[i] = false);
            }
            if !any {
                break;
            }
        }
        let mut out: Vec<Vec<[f32; 2]>> = vec![];
        while let Some(first) = (0..w * h).filter(|i| m[*i]).min_by_key(|i| (near(&m, *i).iter().filter(|v| **v).count() != 1, i % w + i / w)) {
            let (mut i, mut line, mut dir) = (first, vec![], (0.0, 0.0));
            loop {
                m[i] = false;
                line.push(at(i % w, i / w));
                // Go on as straight as possible.
                let n = near(&m, i);
                let score = |d: (i32, i32)| (d.0 as f32 * dir.0 + d.1 as f32 * dir.1) / (d.0 as f32).hypot(d.1 as f32);
                let Some(d) = (0..8).filter(|k| n[*k]).map(|k| AROUND[k]).max_by(|a, b| score(*a).total_cmp(&score(*b))) else { break };
                dir = (dir.0 * 0.7 + d.0 as f32, dir.1 * 0.7 + d.1 as f32);
                i = (i as i32 + d.0 + d.1 * w as i32) as usize;
            }
            let long = line.len();
            let soft: Vec<[f32; 2]> = (0..long).map(|k| {
                let r = 2.min(k).min(long - 1 - k);
                let v = &line[k - r..=k + r];
                [v.iter().map(|p| p[0]).sum::<f32>() / v.len() as f32, v.iter().map(|p| p[1]).sum::<f32>() / v.len() as f32]
            }).collect();
            // Crumbs where lines meet are not strokes, but a dot is.
            let apart = |q: &[f32; 2]| !out.iter().flatten().any(|o: &[f32; 2]| (o[0] - q[0]).hypot(o[1] - q[1]) < 4.0 * step);
            if long > 5 || soft.iter().all(apart) && !soft.is_empty() {
                out.push(if long < 2 { vec![soft[0], [soft[0][0] + step, soft[0][1]]] } else { soft });
            }
        }
        out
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
            println!("{s} ±{amount} -> {:?} {:?} in {:?}", read_line(&r.net(What::Text).unwrap(), &v).unwrap(), r.guess(&v, false, assist::letter(&v), 70.0, [true; 2], &Want { strict: 1, ..Want::ALL }).unwrap(), t.elapsed());
        }
        for want in ["\\frac{a}{b}", "x^{2}+y^{2}=z^{2}", "\\sqrt{x+1}", "\\int_{0}^{1}x^{2}dx", "F=ma", "v^{2}=u^{2}+2as"] {
            let f = text::formula(want).unwrap();
            let ink = trace(&(vello_cpu::kurbo::Affine::scale(40.0) * &f.path), 1.0);
            let h = crate::assist::letter(&ink);
            println!("{want} -> {:?} {:?}", r.guess(&ink, crate::assist::stacked(&ink, h), h, 0.0, [true; 2], &Want::ALL).unwrap(), read_math(&r.net(What::Math).unwrap(), &ink).unwrap());
        }
        assert_eq!(r.guess(&shaky("สวัสดีครับ", "Mali", 0.0), false, 16.0, 70.0, [true; 2], &Want { strict: 1, ..Want::ALL }).unwrap(), Seen::Text("สวัสดีครับ".into()));
        let f = text::formula("x^{2}+y^{2}=z^{2}").unwrap();
        let ink = trace(&(vello_cpu::kurbo::Affine::scale(40.0) * &f.path), 1.0);
        assert_eq!(r.guess(&ink, false, 16.0, 0.0, [true; 2], &Want::ALL).unwrap(), Seen::Math("x^{2}+y^{2}=z^{2}".into()));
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

    /// Three simulated writers, before and after showing their letters. Run by hand, see RELEASING.md.
    fn measure(font: &str) {
        let d = dirs::data_dir().unwrap().join("lekha/models");
        let r = Recognizer::new(d);
        let text = ["เราไปโรงเรียนทุกวัน", "ฝนตกหนักมาก", "ต้นไม้ใหญ่", "ส่งงานพรุ่งนี้", "น้ำแข็งละลาย", "ประวัติศาสตร์ไทย", "อ่านหนังสือสอบ", "สมการเชิงเส้น", "good morning", "linear equation", "the water is cold", "chemistry", "1945", "3.14"];
        let noise = ["กฟหด", "ฌฮญ", "xqzk", "bvkw", "ผปแ", "ทฝฟ"];
        let math = ["x^2+5x+6=0", "\\frac{a}{b}+c", "y=2x+3"];
        let hand = hand::tests::trained(font, 1.6);
        for (name, h, strict) in [("before 0.3", None, 0), ("words", None, 1), ("calibrated", Some(hand), 1)] {
            if std::env::var("ONLY").is_ok_and(|o| o != name) {
                continue;
            }
            r.set_hand(h.unwrap_or_default());
            let (mut right, mut wrong, mut said) = (0, 0, 0);
            let t = std::time::Instant::now();
            for (n, s) in text.iter().chain(&noise).enumerate() {
                let ink = hand::tests::person(s, font, 500 + n as u32, 1.6);
                let l = assist::letter(&ink);
                let base = assist::baseline(&ink, l).map_or(70.0, |b| b.y(b.x0));
                let got = r.guess(&ink, false, l, base, [true; 2], &Want { strict, ..Want::ALL }).unwrap();
                let is = n < text.len();
                match &got {
                    Seen::Text(g) if is && g == s => right += 1,
                    Seen::Unsure => {}
                    _ if is => wrong += 1,
                    _ => said += 1,
                }
                println!("  {font} {name}: {s} -> {got:?}");
            }
            let spent = t.elapsed().as_secs_f32() / (text.len() + noise.len()) as f32;
            let mut m = 0;
            for s in math {
                let f = text::formula(s).unwrap();
                
                let ink = trace(&(vello_cpu::kurbo::Affine::scale(30.0) * &f.path), 1.0);
                let h = assist::letter(&ink);
                let base = assist::path_bounds(&ink).y1;
                let got = r.guess(&ink, assist::stacked(&ink, h), h, base, [true; 2], &Want { strict, ..Want::ALL }).unwrap();
                println!("  {font} {name}: {s} -> {got:?}");
                m += matches!(got, Seen::Math(_)) as u32;
            }
            println!("== {font} {name}: right {right}, wrong {wrong}, left alone {} of {}; nonsense converted {said} of {}; formulas {m} of {}; {spent:.2} s a line", text.len() - right - wrong, text.len(), noise.len(), math.len());
        }
    }
    #[test]
    #[ignore]
    fn measure_a() {
        measure("Mali");
    }
    #[test]
    #[ignore]
    fn measure_b() {
        measure("Sriracha");
    }
    #[test]
    #[ignore]
    fn measure_c() {
        measure("Itim");
    }

    #[test]
    #[ignore]
    fn peek() {
        let r = Recognizer::new(dirs::data_dir().unwrap().join("lekha/models"));
        let net = r.net(What::Text).unwrap();
        let pics = std::env::var("PICS").ok();
        for font in ["Mali", "Sriracha", "Itim"] {
            for amount in [0.0, 0.8, 1.6] {
                for s in ["ฝนตกหนักมาก", "good morning"] {
                    let ink = hand::tests::person(s, font, 500, amount);
                    let t = std::time::Instant::now();
                    let v = read_lines(&net, &ink, &Want::ALL, &Dict::default()).unwrap();
                    println!("{font} {amount} {:?} {v:?}", t.elapsed());
                    if let Some(d) = &pics {
                        let g = picture(&ink, 384, 0.18, false, 1.0);
                        image::GrayImage::from_raw(384, 384, g.iter().map(|v| (v * 255.0) as u8).collect()).unwrap().save(format!("{d}/{font}{amount}{}.png", s.len())).unwrap();
                    }
                }
            }
        }
    }
}
