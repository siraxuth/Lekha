//! The writer's own letters: samples taken while calibrating or correcting, and a reader that
//! compares ink with them, letter by letter, along words that exist.

use crate::{
    ink,
    model::{Item, Kind},
    words::{self, Dict, Prefix, WORDS},
};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, HashMap}, path::Path, sync::Arc};

const N: usize = 28;
/// Samples kept for one letter.
const KEEP: usize = 6;

/// One written letter: strokes in letter heights, `y` up from the line it stands on being negative.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample(pub Vec<Vec<[f32; 2]>>);

/// What is compared: evenly spaced points with their direction, and the letter's place and size.
#[derive(Clone, Debug)]
struct Look {
    pts: Vec<[f32; 4]>,
    w: f32,
    h: f32,
    mid: f32,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    letters: BTreeMap<char, Vec<Sample>>,
    words: Vec<String>,
}

#[derive(Default)]
pub struct Hand {
    saved: Saved,
    looks: HashMap<u8, Vec<Look>>,
    pub own: Dict,
}

type Path2 = Vec<[f32; 2]>;

fn look(strokes: &[Path2]) -> Option<Look> {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut len = 0.0;
    for s in strokes {
        for p in s {
            (x0, y0, x1, y1) = (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1]));
        }
        len += s.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f32>();
    }
    if x0 > x1 {
        return None;
    }
    let (w, h, mid) = (x1 - x0, y1 - y0, (y0 + y1) / 2.0);
    let k = w.max(h).max(0.22);
    let c = [(x0 + x1) / 2.0, mid];
    let mut pts = vec![];
    let step = (len / N as f32).max(1e-4);
    let mut at = step / 2.0;
    for s in strokes {
        for w in s.windows(2) {
            let d = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
            let l = d[0].hypot(d[1]);
            while at < l && pts.len() < 2 * N {
                let q = [w[0][0] + d[0] * at / l, w[0][1] + d[1] * at / l];
                pts.push([(q[0] - c[0]) / k, (q[1] - c[1]) / k, d[0] / l, d[1] / l]);
                at += step;
            }
            at -= l;
        }
    }
    if pts.is_empty() {
        pts.push([0.0, 0.0, 1.0, 0.0]);
    }
    Some(Look { pts, w, h, mid })
}

/// How unlike two letters are: about 0.05 for the same letter by one hand, 0.15 and up for others.
fn differ(a: &Look, b: &Look, scale: f32) -> f32 {
    let one = |a: &Look, b: &Look| {
        let s: f32 = a
            .pts
            .iter()
            .map(|p| {
                b.pts
                    .iter()
                    .map(|q| {
                        // A line has no direction here: which end came first does not matter.
                        let turn = 1.0 - (p[2] * q[2] + p[3] * q[3]).abs();
                        (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + 0.03 * turn
                    })
                    .fold(f32::MAX, f32::min)
                    .sqrt()
            })
            .sum();
        s / a.pts.len() as f32
    };
    let size = |x: f32, y: f32| ((x * scale + 0.15) / (y + 0.15)).ln().abs();
    let place = (a.mid * scale - b.mid).abs();
    0.5 * (one(a, b) + one(b, a)) + 0.035 * size(a.h, b.h) + 0.02 * size(a.w, b.w) + 0.07 * place.min(1.5)
}

fn path(i: &Item) -> Option<Path2> {
    match &i.kind {
        Kind::Stroke(s) => Some(ink::flatten(s, 1.0).iter().map(|p| [p[0], p[1]]).collect()),
        _ => None,
    }
}

/// Strokes measured in letter heights from the line they stand on.
type Placed = (Path2, [f32; 4]);

fn as_written(ink: &[Arc<Item>], letter: f32, base: f32) -> Vec<Placed> {
    ink
        .iter()
        .filter_map(|i| {
            let p: Path2 = path(i)?.iter().map(|q| [q[0] / letter, (q[1] - base) / letter]).collect();
            let b = p.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, q| [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])]);
            (!p.is_empty()).then_some((p, b))
        })
        .collect()
}

/// Strokes in reading order: letter after letter, and within one the body, what hangs below it,
/// then the marks above from the bottom up, as Thai is spelled.
fn ordered(v: &[Placed]) -> Vec<Placed> {
    let body = |b: &[f32; 4]| {
        let m = (b[1] + b[3]) / 2.0;
        (-1.05..0.12).contains(&m)
    };
    let mut stacks: Vec<Vec<usize>> = vec![];
    let mut order: Vec<usize> = (0..v.len()).collect();
    // Bodies first, so marks find what they belong to.
    order.sort_by_key(|i| !body(&v[*i].1));
    for i in order {
        let b = v[i].1;
        let share = |s: &Vec<usize>| {
            let x = s.iter().filter(|k| body(&v[**k].1)).fold([f32::MAX, f32::MIN], |a, k| [a[0].min(v[*k].1[0]), a[1].max(v[*k].1[2])]);
            let o = x[1].min(b[2]) - x[0].max(b[0]);
            (o / (b[2] - b[0]).min(x[1] - x[0]).max(0.08), (b[2] - x[1]).abs())
        };
        let need = if body(&b) { 0.55 } else { 0.0 };
        // A mark goes to the body it overlaps most; Thai marks sit at its right end.
        let to = (0..stacks.len()).map(|k| (k, share(&stacks[k]))).filter(|x| x.1.0 > need).min_by(|a, b| {
            if body(&v[i].1) { b.1.0.total_cmp(&a.1.0) } else { a.1.1.total_cmp(&b.1.1) }
        });
        match to {
            Some((k, _)) => stacks[k].push(i),
            None => stacks.push(vec![i]),
        }
    }
    let left = |s: &Vec<usize>| s.iter().map(|k| v[*k].1[0]).fold(f32::MAX, f32::min);
    stacks.sort_by(|a, b| left(a).total_cmp(&left(b)));
    for s in &mut stacks {
        s.sort_by(|a, b| {
            let key = |k: usize| {
                let b = v[k].1;
                if body(&b) { (0, k as f32) } else if b[1] + b[3] > 0.0 { (1, 0.0) } else { (2, -(b[1] + b[3])) }
            };
            let (a, b) = (key(*a), key(*b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        });
    }
    stacks.into_iter().flatten().map(|i| v[i].clone()).collect()
}

/// A stretch of strokes that could be one letter.
struct Group {
    look: Look,
    /// Empty space before it.
    gap: f32,
}

struct Line {
    strokes: Vec<(Path2, [f32; 4])>,
    /// `groups[i][n - 1]`: the `n` strokes from `i` on.
    groups: Vec<Vec<Option<Group>>>,
}

const MOST: usize = 5;

impl Line {
    fn new(strokes: Vec<Placed>) -> Self {
        let groups = (0..strokes.len())
            .map(|i| {
                let before = strokes[..i].iter().map(|s| s.1[2]).fold(f32::MIN, f32::max);
                (1..=MOST.min(strokes.len() - i))
                    .map(|n| {
                        let g = &strokes[i..i + n];
                        let b = g.iter().fold([f32::MAX, f32::MIN], |b, s| [b[0].min(s.1[0]), b[1].max(s.1[2])]);
                        // Far too wide for one letter, or made of pieces far apart.
                        let mut x: Vec<_> = g.iter().map(|s| (s.1[0], s.1[2])).collect();
                        x.sort_by(|a, b| a.0.total_cmp(&b.0));
                        let mut end = x[0].1;
                        for q in &x[1..] {
                            if q.0 - end > 0.45 {
                                return None;
                            }
                            end = end.max(q.1);
                        }
                        if b[1] - b[0] > 3.0 {
                            return None;
                        }
                        let paths: Vec<Path2> = g.iter().map(|s| s.0.clone()).collect();
                        Some(Group { look: look(&paths)?, gap: if i == 0 { 0.0 } else { b[0] - before } })
                    })
                    .collect()
            })
            .collect();
        Self { strokes, groups }
    }
}

/// Cost of a letter from its unlikeness: the same letter costs little, a different one a lot.
fn cost(d: f32) -> f32 {
    (d / 0.055).powi(2).min(40.0)
}
/// Letters of many strokes count for more, or one odd letter would be cheaper than three good ones.
fn weight(strokes: usize) -> f32 {
    0.4 + 0.6 * strokes as f32
}
/// Cost of a letter nobody has shown us yet.
const UNSEEN: f32 = 6.0;
/// Mean cost up to which ink and letters agree.
pub const ALIKE: f32 = 4.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub text: String,
    /// Mean cost of a letter.
    pub fit: f32,
}

impl Hand {
    pub fn load(p: &Path) -> Self {
        let saved = std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).map_err(|e| log::warn!("{}: {e}", p.display())).ok()).unwrap_or_default();
        Self::from(saved)
    }

    fn from(saved: Saved) -> Self {
        let mut h = Self { saved, ..Self::default() };
        h.prepare();
        h
    }

    fn prepare(&mut self) {
        self.looks = self
            .saved
            .letters
            .iter()
            .filter_map(|(c, v)| Some((*words::seen(&c.to_string())?.first()?, v.iter().filter_map(|s| look(&s.0)).collect::<Vec<_>>())))
            .filter(|x| !x.1.is_empty())
            .collect();
        self.own = Dict::new(self.saved.words.iter().filter_map(|w| Some((words::seen(w)?.to_ascii_lowercase(), 70))));
    }

    /// A copy to work on; the one in use may be read by a job in the background.
    pub fn edit(&self, f: impl FnOnce(&mut Self)) -> Self {
        let mut h = Self::from(Saved { letters: self.saved.letters.clone(), words: self.saved.words.clone() });
        f(&mut h);
        h.prepare();
        h
    }

    pub fn save(&self, p: &Path) -> std::io::Result<()> {
        crate::store::write_atomic(p, &serde_json::to_vec(&self.saved)?)
    }

    pub fn is_empty(&self) -> bool {
        self.looks.is_empty()
    }
    /// Has every letter of this text been shown?
    pub fn knows(&self, text: &str) -> bool {
        words::seen(text).is_some_and(|v| v.iter().all(|b| *b == b' ' || self.looks.contains_key(b)))
    }
    pub fn letters(&self) -> &BTreeMap<char, Vec<Sample>> {
        &self.saved.letters
    }
    pub fn words(&self) -> &[String] {
        &self.saved.words
    }
    pub fn forget(&mut self, c: char) {
        self.saved.letters.remove(&c);
    }
    pub fn forget_word(&mut self, w: &str) {
        self.saved.words.retain(|x| x != w);
    }
    pub fn clear(&mut self) {
        self.saved = Saved::default();
    }

    /// Remember how a letter is written. `letter` and `base` are those of the guide it was written on.
    pub fn show(&mut self, c: char, ink: &[Arc<Item>], letter: f32, base: f32) {
        let v = ordered(&as_written(ink, letter.max(1.0), base)).into_iter().map(|s| s.0).collect();
        self.add(c, v);
    }

    fn add(&mut self, c: char, strokes: Vec<Path2>) {
        let x0 = strokes.iter().flatten().map(|p| p[0]).fold(f32::MAX, f32::min);
        let round = |v: f32| (v * 1000.0).round() / 1000.0;
        // A point every few hundredths of a letter is plenty.
        let thin = |s: &Path2| {
            let mut o: Path2 = vec![];
            for (i, p) in s.iter().enumerate() {
                if o.last().is_none_or(|l| (l[0] - p[0] + x0).hypot(l[1] - p[1]) > 0.03) || i + 1 == s.len() {
                    o.push([round(p[0] - x0), round(p[1])]);
                }
            }
            o
        };
        if strokes.is_empty() {
            return;
        }
        let v = self.saved.letters.entry(c).or_default();
        v.push(Sample(strokes.iter().map(thin).collect()));
        if v.len() > KEEP {
            v.remove(0);
        }
    }

    /// The best match for a letter among its samples; `None` if it was never shown.
    fn like(&self, g: &Look, b: u8, scale: f32) -> Option<f32> {
        self.looks.get(&b)?.iter().map(|l| differ(g, l, scale)).min_by(f32::total_cmp)
    }

    /// Lay a text over the ink. Returns the cost of each letter and the strokes it took.
    fn lay(&self, l: &Line, text: &[u8], scale: f32) -> Option<(f32, Vec<(usize, usize)>)> {
        let t: Vec<u8> = text.iter().copied().filter(|b| *b != b' ').collect();
        let (n, m) = (l.strokes.len(), t.len());
        if n == 0 || m == 0 || n > MOST * m || m > n {
            return None;
        }
        let mut best = vec![vec![(f32::MAX, 0usize); m + 1]; n + 1];
        best[0][0].0 = 0.0;
        let mut memo: HashMap<(usize, usize, u8), f32> = HashMap::new();
        for i in 0..n {
            for j in 0..m {
                let c = best[i][j].0;
                if c == f32::MAX || m - j > n - i {
                    continue;
                }
                for (k, g) in l.groups[i].iter().enumerate() {
                    let Some(g) = g else { continue };
                    let d = *memo.entry((i, k, t[j])).or_insert_with(|| {
                        let odd = if misplaced(words::letter(t[j]), &l.strokes[i..=i + k]) { UNSEEN } else { 0.0 };
                        self.like(&g.look, t[j], scale).map_or(UNSEEN + odd, cost) * weight(k + 1)
                    });
                    if c + d < best[i + k + 1][j + 1].0 {
                        best[i + k + 1][j + 1] = (c + d, k + 1);
                    }
                }
            }
        }
        if best[n][m].0 == f32::MAX {
            return None;
        }
        let (mut i, mut took) = (n, vec![]);
        for j in (1..=m).rev() {
            let k = best[i][j].1;
            took.push((i - k, k));
            i -= k;
        }
        took.reverse();
        Some((best[n][m].0 / (0.4 * m as f32 + 0.6 * n as f32), took))
    }

    /// How well the ink fits a text, by this writer's letters. `None` when too few of them are known.
    pub fn fit(&self, line: &Lines, text: &str) -> Option<f32> {
        let t = words::seen(text)?;
        let known = t.iter().filter(|b| self.looks.contains_key(b)).count();
        if known * 10 < t.iter().filter(|b| **b != b' ').count() * 7 {
            return None;
        }
        // A text that can not be laid over the strokes at all is a bad fit, unless letters are joined.
        line.0.iter().flat_map(|l| SCALES.map(|s| (l, s))).filter_map(|(l, s)| self.lay(l, &t, s)).map(|x| x.0).min_by(f32::total_cmp)
    }

    /// Learn from a line whose text is known. Returns how many letters could be told apart.
    pub fn learn(&mut self, ink: &[Arc<Item>], letter: f32, base: f32, text: &str) -> usize {
        for w in text.split_whitespace() {
            if words::judge(w, &self.own).known < 1.0 && w.chars().count() > 1 && w.chars().all(|c| c.is_alphabetic() || ('\u{0E30}'..='\u{0E4E}').contains(&c)) && !self.saved.words.iter().any(|x| x == w) {
                self.saved.words.push(w.into());
            }
        }
        let lines = Lines::new(ink, letter, base).0;
        let Some(t) = words::seen(text) else { return 0 };
        let all = lines.iter().flat_map(|l| SCALES.map(|s| (l, s)));
        let Some((l, scale, (fit, took))) = all.filter_map(|(l, s)| Some((l, s, self.lay(l, &t, s)?))).min_by(|a, b| a.2.0.total_cmp(&b.2.0)) else { return 0 };
        // One letter per stroke needs no knowledge; otherwise most must be recognised already.
        let t: Vec<u8> = t.into_iter().filter(|b| *b != b' ').collect();
        if t.len() != l.strokes.len() && fit > UNSEEN * 0.6 {
            return 0;
        }
        let mut n = 0;
        for (b, (i, k)) in t.iter().zip(took) {
            let c = words::letter(*b);
            let known = l.groups[i][k - 1].as_ref().and_then(|g| self.like(&g.look, *b, scale));
            // Something that looks nothing like the letter is probably a wrong cut.
            if known.is_none_or(|d| (0.03..0.16).contains(&d)) && !misplaced(c, &l.strokes[i..i + k]) {
                self.add(c, l.strokes[i..i + k].iter().map(|s| s.0.iter().map(|p| [p[0] * scale, p[1] * scale]).collect()).collect());
                n += 1;
            }
        }
        n
    }

    /// Read a line by this writer's letters alone, along words that exist.
    pub fn read(&self, line: &Lines, allow: impl Fn(u8) -> bool) -> Option<Reading> {
        let letters: Vec<u8> = self.looks.keys().copied().filter(|b| allow(*b)).collect();
        if letters.len() < 5 {
            return None;
        }
        line.0.iter().flat_map(|l| SCALES.map(|s| (l, s))).filter_map(|(l, s)| self.walk(l, &letters, s)).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    }

    fn walk(&self, l: &Line, letters: &[u8], scale: f32) -> Option<(f32, Reading)> {
        #[derive(Clone)]
        struct Way {
            cost: f32,
            ink: f32,
            n: u32,
            text: Vec<u8>,
            /// Which list and where in it; `None` between words.
            word: Option<(bool, Prefix)>,
        }
        const WIDTH: usize = 160;
        let n = l.strokes.len();
        let mut at: Vec<Vec<Way>> = vec![vec![]; n + 1];
        at[0].push(Way { cost: 0.0, ink: 0.0, n: 0, text: vec![], word: None });
        for i in 0..n {
            let mut ways = std::mem::take(&mut at[i]);
            ways.sort_by(|a, b| a.cost.total_cmp(&b.cost));
            // Same letters by another cut of the words: the cheapest is enough.
            let mut seen = std::collections::HashSet::new();
            ways.retain(|w| seen.insert((w.text.clone(), w.word)));
            ways.truncate(WIDTH);
            if ways.is_empty() {
                continue;
            }
            for (k, g) in l.groups[i].iter().enumerate() {
                let Some(g) = g else { continue };
                let mut near: Vec<(f32, u8)> = letters.iter().filter_map(|b| Some((cost(self.like(&g.look, *b, scale)?), *b))).filter(|x| x.0 < 16.0).collect();
                near.sort_by(|a, b| a.0.total_cmp(&b.0));
                near.truncate(9);
                for w in &ways {
                    for &(c, b) in &near {
                        let c = c * weight(k + 1);
                        let low = b.to_ascii_lowercase();
                        let wide = g.gap > 0.75;
                        // Capitals start words; Thai and Latin seldom touch.
                        let last = w.text.last().copied().unwrap_or(b' ');
                        let odd = if last.is_ascii_lowercase() && b.is_ascii_uppercase() && !wide && low != b'o' && low != b'c' && low != b's' { 2.5 } else { 0.0 }
                            + if last != b' ' && !wide && (last.is_ascii_alphabetic() && b >= 0x80 || last >= 0x80 && b.is_ascii_alphabetic()) { 5.0 } else { 0.0 };
                        let mut go = |cost: f32, text: Vec<u8>, word: Option<(bool, Prefix)>| {
                            at[i + k + 1].push(Way { cost: w.cost + c + cost + odd, ink: w.ink + c, n: w.n + 1, text, word });
                        };
                        let add = |space: bool| {
                            let mut t = w.text.clone();
                            if space && !t.is_empty() {
                                t.push(b' ');
                            }
                            t.push(b);
                            t
                        };
                        if let Some((own, p)) = w.word {
                            let d = if own { &self.own } else { &*WORDS };
                            if let Some(q) = d.step(p, low) {
                                go(if wide { 6.0 } else { 0.0 }, add(false), Some((own, q)));
                            }
                            // The word ends here and the next begins.
                            let Some(e) = d.ends(p) else { continue };
                            let both = w.text.last().is_some_and(u8::is_ascii_alphabetic) && b.is_ascii_alphabetic();
                            if both && g.gap < 0.3 {
                                continue;
                            }
                            self.begin(low, |own, q| go(0.35 * e, add(wide || both), Some((own, q))));
                            if !low.is_ascii_lowercase() && low < 0x80 || (0xD0..=0xD9).contains(&low) || low == 0xC6 {
                                go(0.35 * e + 1.5, add(wide), None);
                            }
                        } else {
                            self.begin(low, |own, q| go(0.0, add(wide), Some((own, q))));
                            if !low.is_ascii_lowercase() && low < 0x80 || (0xD0..=0xD9).contains(&low) || low == 0xC6 {
                                go(1.5, add(wide), None);
                            }
                        }
                    }
                }
            }
        }
        at[n]
            .iter()
            .filter_map(|w| {
                let e = match w.word {
                    Some((own, p)) => if own { &self.own } else { &*WORDS }.ends(p)?,
                    None => 0.0,
                };
                Some((w.cost + 0.35 * e, w))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(c, w)| {
                let all = 0.4 * w.n as f32 + 0.6 * n as f32;
                (c / all, Reading { text: words::spelled(&even_case(&w.text)), fit: w.ink / all })
            })
    }

    fn begin(&self, b: u8, mut f: impl FnMut(bool, Prefix)) {
        for (own, d) in [(false, &*WORDS), (true, &self.own)] {
            if let Some(q) = d.step(d.start(), b) {
                f(own, q);
            }
        }
    }
}

/// Letters with one shape in both cases follow their neighbours.
fn even_case(v: &[u8]) -> Vec<u8> {
    let mut o = v.to_vec();
    for i in 1..o.len() {
        if o[i].is_ascii_uppercase() && o[i - 1].is_ascii_lowercase() {
            o[i] = o[i].to_ascii_lowercase();
        }
    }
    o
}

/// Letters in a line may be a little larger or smaller, as a whole, than when they were shown.
const SCALES: [f32; 3] = [0.8, 1.0, 1.25];

/// A line of ink made ready for comparing.
pub struct Lines(Vec<Line>);
impl Lines {
    pub fn new(ink: &[Arc<Item>], letter: f32, base: f32) -> Self {
        // Most people finish a letter with its marks; some add the marks to a whole word later.
        let v = as_written(ink, letter.max(1.0), base);
        let mut a: Vec<Line> = vec![Line::new(ordered(&v))];
        if v.iter().zip(&a[0].strokes).any(|(x, y)| x.1 != y.1) {
            a.push(Line::new(v));
        }
        Self(a)
    }
}

/// Sets of letters to show, in the order they are asked for.
pub fn sets() -> [(&'static str, &'static str, Vec<char>); 5] {
    [
        ("ตัวเลข", "Digits", "0123456789.,".chars().collect()),
        ("พยัญชนะ", "Consonants", ('ก'..='ฮ').filter(|c| !matches!(c, 'ฃ' | 'ฅ' | 'ฦ')).collect()),
        ("สระและวรรณยุกต์", "Vowels and tones", "ะาเโใไ\u{0E31}\u{0E34}\u{0E35}\u{0E36}\u{0E37}\u{0E38}\u{0E39}\u{0E47}\u{0E48}\u{0E49}\u{0E4A}\u{0E4B}\u{0E4C}\u{0E4D}ๆ".chars().collect()),
        ("abc", "abc", ('a'..='z').collect()),
        ("ABC", "ABC", ('A'..='Z').collect()),
    ]
}

/// A mark that needs a letter to sit on.
/// Ink that can not be this letter because of where it is: a consonant up among the tone marks,
/// or a mark down on the line.
fn misplaced(c: char, strokes: &[(Path2, [f32; 4])]) -> bool {
    let y = || strokes.iter().flat_map(|s| &s.0).map(|p| p[1]);
    let (top, bottom) = (y().fold(f32::MAX, f32::min), y().fold(f32::MIN, f32::max));
    match c {
        '\u{0E38}'..='\u{0E3A}' => bottom < 0.0,
        c if is_mark(c) => bottom > -0.5,
        c if c.is_alphanumeric() => bottom < -0.75 || top > 0.1,
        _ => false,
    }
}

pub fn is_mark(c: char) -> bool {
    matches!(c, '\u{0E31}' | '\u{0E34}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}')
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{assist, hwr::sample};

    /// Someone with a hand of their own: slanted, uneven, and never twice the same.
    pub fn person(s: &str, font: &str, seed: u32, amount: f32) -> Vec<Arc<Item>> {
        let mut k = seed.wrapping_mul(2654435761).wrapping_add(7);
        let mut r = move || {
            k = k.wrapping_mul(1664525).wrapping_add(1013904223);
            (k >> 8) as f32 / 16_777_216.0 - 0.5
        };
        sample::pen(s, font, 40.0, 40.0, 30.0)
            .iter()
            .map(|i| {
                let mut c = (**i).clone();
                let b = assist::path_box(&c);
                let (dx, dy, wx, wy, ph) = (r() * amount, r() * amount, r() * amount * 1.6, r() * amount * 1.6, r() * 6.0);
                if let Kind::Stroke(s) = &mut c.kind {
                    for p in &mut s.pts {
                        let (u, v) = ((p.x - b.x0) / 14.0, (p.y - b.y0) / 14.0);
                        p.x += dx + wx * (v * 2.2 + ph).sin() - 0.22 * (p.y - 70.0);
                        p.y += dy + wy * (u * 2.2 + ph).sin();
                    }
                }
                Arc::new(c)
            })
            .collect()
    }

    pub fn trained(font: &str, amount: f32) -> Hand {
        let mut h = Hand::default();
        for (n, c) in sets().into_iter().flat_map(|s| s.2).enumerate() {
            for k in 0..2 {
                // Marks are written over a letter that is not kept.
                let ink = if is_mark(c) {
                    let bare = sample::pen("ก", font, 40.0, 40.0, 30.0).len();
                    let v = person(&format!("ก{c}"), font, (n * 7 + k) as u32, amount);
                    v[bare.min(v.len())..].to_vec()
                } else {
                    person(&c.to_string(), font, (n * 7 + k) as u32, amount)
                };
                h.show(c, &ink, LETTER, BASE);
            }
        }
        h.prepare();
        h
    }
    /// What was shown in passing, by correcting whole words, helps as well, and survives saving.
    #[test]
    fn learns_from_corrections() {
        // Nothing is known yet and some letters take two strokes: better to learn none than wrong ones.
        let read = |s: &str| {
            let ink = sample::pen(s, "Sriracha", 10.0, 0.0, 30.0);
            let l = assist::letter(&ink);
            let b = assist::baseline(&ink, l).unwrap();
            (ink, l, b.y((b.x0 + b.x1) / 2.0))
        };
        let (ink, l, b) = read("วันนี้ไปโรงเรียน");
        assert_eq!(Hand::default().learn(&ink, l, b, "วันนี้ไปโรงเรียน"), 0);
        // With the letters shown one by one, the same line reads well and teaches more.
        let mut h = trained("Sriracha", 1.0);
        let n = h.learn(&ink, l, b, "วันนี้ไปโรงเรียน");
        println!("learned {n}");
        for s in ["วันนี้", "วันนี้ไปโรงเรียน"] {
            let (ink, l, b) = read(s);
            assert_eq!(h.read(&Lines::new(&ink, l, b), |_| true).map(|r| r.text).as_deref(), Some(s));
        }
        let mut h = Hand::default();
        for (n, s) in ["มานา", "ตากลม", "กาดำ"].iter().enumerate() {
            let ink = person(s, "Mali", 40 + n as u32, 1.0);
            println!("{s} {}", h.learn(&ink, 15.5, 70.0, s));
        }
        assert!(h.letters().contains_key(&'ม') && h.letters().contains_key(&'า'), "{:?}", h.letters().keys());
        h.learn(&person("ศิรัช", "Mali", 50, 1.0), 15.5, 70.0, "ศิรัช");
        assert_eq!(h.words(), ["ศิรัช"]);
        let p = std::env::temp_dir().join(format!("lekha-hand-{}.json", crate::model::new_id()));
        h.save(&p).unwrap();
        let b = Hand::load(&p);
        assert_eq!((b.letters(), b.words()), (h.letters(), h.words()));
        let _ = std::fs::remove_file(p);
    }

    pub const LETTER: f32 = 16.0;
    pub const BASE: f32 = 70.0;

    #[test]
    fn reads_by_the_writers_letters() {
        for font in ["Mali", "Sriracha"] {
            let h = trained(font, 1.6);
            let mut good = 0;
            let lines = ["การบ้าน", "น้ำหนักและมวล", "ความเร่งเข้าสู่ศูนย์กลาง", "energy", "hello world", "สวัสดีครับ", "2569", "วันนี้เรียนฟิสิกส์", "ที่นี่", "Newton"];
            for (n, s) in lines.iter().enumerate() {
                let ink = person(s, font, 900 + n as u32, 1.6);
                let l = assist::letter(&ink);
                let base = assist::baseline(&ink, l).map_or(70.0, |b| b.y(b.x0));
                let t = std::time::Instant::now();
                let line = Lines::new(&ink, l, base);
                let r = h.read(&line, |_| true);
                println!("{font} {s} -> {r:?} true {:?} letter {l:.1} base {base:.1} {:?}", h.fit(&line, s), t.elapsed());
                good += r.is_some_and(|r| r.text == *s) as u32;
            }
            println!("{font}: {good} of {}", lines.len());
            assert!(good >= 7, "{font}: {good}");
        }
    }
}
