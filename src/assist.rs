//! Help for writing with a pen tablet: scratch out to erase, lines that stay level,
//! and rough drawings that become clean geometry. Only pure functions live here.

use crate::{
    ink,
    model::*,
};
use std::{collections::HashSet, sync::Arc};

pub type P = (f32, f32);

fn stroke(i: &Item) -> Option<&Stroke> {
    if let Kind::Stroke(s) = &i.kind { Some(s) } else { None }
}

/// Bounds of the pen path itself, without the width of the line.
pub fn path_box(i: &Item) -> Rect {
    let mut r = Rect::EMPTY;
    match stroke(i) {
        Some(s) => s.pts.iter().for_each(|p| r.add(p.x, p.y)),
        None => r = i.bbox(),
    }
    r
}

pub fn path_bounds(v: &[Arc<Item>]) -> Rect {
    v.iter().fold(Rect::EMPTY, |r, i| r.union(&path_box(i)))
}

// ---------------------------------------------------------------- scratch out

fn hull(mut p: Vec<P>) -> Vec<P> {
    p.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let cross = |o: P, a: P, b: P| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let half = |it: &mut dyn Iterator<Item = P>| {
        let mut h: Vec<P> = vec![];
        for q in it {
            while h.len() > 1 && cross(h[h.len() - 2], h[h.len() - 1], q) <= 0.0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
        h
    };
    let mut a = half(&mut p.iter().copied());
    a.extend(half(&mut p.iter().rev().copied()));
    a
}

/// Is this one stroke rubbed back and forth, the way one scratches a word out?
/// Letters such as w, m, z or ฒ change direction too seldom or advance as they go.
pub fn zigzag(pts: &[Pt]) -> bool {
    if pts.len() < 8 {
        return false;
    }
    (0..12).any(|k| {
        let (s, c) = (k as f32 * std::f32::consts::PI / 12.0).sin_cos();
        let along: Vec<f32> = pts.iter().map(|p| p.x * c + p.y * s).collect();
        let across: Vec<f32> = pts.iter().map(|p| p.y * c - p.x * s).collect();
        let span = |v: &[f32]| v.iter().copied().fold(f32::MIN, f32::max) - v.iter().copied().fold(f32::MAX, f32::min);
        let (len, wide) = (span(&along), span(&across));
        // The passes must be long compared with how far the pen wanders sideways.
        if len < 9.0 || wide > len * 1.1 {
            return false;
        }
        // Length of each pass between turning points, ignoring jitter.
        let (mut passes, mut from, mut ext, mut dir) = (vec![], along[0], along[0], 0.0f32);
        for &v in &along {
            if dir == 0.0 {
                if (v - from).abs() > len * 0.2 {
                    dir = (v - from).signum();
                    ext = v;
                }
            } else if (v - ext) * dir > 0.0 {
                ext = v;
            } else if (ext - v) * dir > len * 0.25 {
                passes.push((ext - from).abs());
                (from, ext, dir) = (ext, v, -dir);
            }
        }
        passes.push((ext - from).abs());
        let long = passes.iter().filter(|p| **p > len * 0.45).count();
        long >= 5 && long * 4 >= passes.len() * 3
    })
}

/// Share of an item that lies inside `poly`.
fn covered(i: &Item, poly: &[P]) -> f32 {
    let mut n = (0, 0);
    let mut test = |x: f32, y: f32| {
        n.1 += 1;
        n.0 += ink::inside(poly, x, y) as u32;
    };
    match &i.kind {
        Kind::Stroke(s) if s.pts.len() > 1 => {
            // Even steps: straight lines keep only their end points.
            for w in s.pts.windows(2) {
                let k = (((w[1].x - w[0].x).hypot(w[1].y - w[0].y) / 2.0).ceil() as usize).clamp(1, 200);
                (0..k).map(|j| j as f32 / k as f32).for_each(|t| test(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t));
            }
        }
        Kind::Stroke(s) => s.pts.iter().for_each(|p| test(p.x, p.y)),
        _ => {
            let b = i.bbox();
            for a in 0..12 {
                for c in 0..6 {
                    test(b.x0 + b.w() * (a as f32 + 0.5) / 12.0, b.y0 + b.h() * (0.2 + 0.6 * (c as f32 + 0.5) / 6.0));
                }
            }
        }
    }
    n.0 as f32 / n.1.max(1) as f32
}

fn grown(poly: &[P], d: f32) -> Vec<P> {
    let n = poly.len().max(1) as f32;
    let (cx, cy) = poly.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 / n, a.1 + p.1 / n));
    poly.iter()
        .map(|p| {
            let (x, y) = (p.0 - cx, p.1 - cy);
            let l = x.hypot(y).max(1e-3);
            (p.0 + x / l * d, p.1 + y / l * d)
        })
        .collect()
}

/// What a scratch removes: whole items, and letters out of typeset text.
#[derive(Default, Debug)]
pub struct Scratch {
    pub gone: HashSet<Id>,
    pub letters: Vec<(Id, String)>,
}

impl Scratch {
    pub fn is_empty(&self) -> bool {
        self.gone.is_empty() && self.letters.is_empty()
    }

    /// Tone marks, vowels and dots go with the letters they belong to.
    fn with_marks(&mut self, items: &[Arc<Item>]) {
        let v: Vec<_> = items.iter().filter(|i| self.gone.contains(&i.id) && stroke(i).is_some()).cloned().collect();
        if v.is_empty() {
            return;
        }
        let (b, h) = (path_bounds(&v), v.iter().map(|i| path_box(i).h()).fold(0.0, f32::max));
        for i in items.iter().filter(|i| stroke(i).is_some_and(|s| s.brush != Brush::Highlighter)) {
            let r = path_box(i);
            let (x, y) = ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0);
            if r.h().max(r.w()) < 0.6 * h && x > b.x0 && x < b.x1 && y > b.y0 - 0.6 * h && y < b.y1 + 0.4 * h {
                self.gone.insert(i.id);
            }
        }
    }
}

/// `None` unless the stroke is a scratch over something that is already there.
pub fn scratch(pts: &[Pt], items: &[Arc<Item>]) -> Option<Scratch> {
    if !zigzag(pts) {
        return None;
    }
    let area = grown(&hull(pts.iter().map(|p| (p.x, p.y)).collect()), 1.5);
    // Shading inside a drawn shape leaves the outline outside the scratched area.
    take(&area, items, 0.55)
}

fn take(area: &[P], items: &[Arc<Item>], share: f32) -> Option<Scratch> {
    let b = area.iter().fold(Rect::EMPTY, |mut r, p| {
        r.add(p.0, p.1);
        r
    });
    let mut out = Scratch::default();
    for i in items.iter().filter(|i| i.bbox().hits(&b)) {
        match &i.kind {
            Kind::Picture(_) | Kind::Tape(_) => {}
            _ if covered(i, area) >= share => drop(out.gone.insert(i.id)),
            Kind::Text(t) => {
                if let Some(s) = strike_letters(t, |x, y| ink::inside(area, x, y)) {
                    if s.trim().is_empty() {
                        out.gone.insert(i.id);
                    } else {
                        out.letters.push((i.id, s));
                    }
                }
            }
            _ => {}
        }
    }
    out.with_marks(items);
    (!out.is_empty()).then_some(out)
}

/// Several separate quick strikes through the same writing.
/// `recent` are the latest strokes, oldest first; returns what they remove, themselves included.
pub fn strikes(recent: &[Arc<Item>], items: &[Arc<Item>]) -> Option<Scratch> {
    if recent.len() < 3 {
        return None;
    }
    let last = &recent[recent.len() - 3..];
    let mut ends: Vec<(P, P)> = vec![];
    for i in last {
        let s = stroke(i)?;
        let (a, b) = (s.pts.first()?, s.pts.last()?);
        let len: f32 = s.pts.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum();
        let chord = (b.x - a.x).hypot(b.y - a.y);
        if chord < 9.0 || chord < 0.88 * len {
            return None;
        }
        ends.push(((a.x, a.y), (b.x, b.y)));
    }
    let (a, b) = ends[0];
    let l = (b.0 - a.0).hypot(b.1 - a.1);
    let u = ((b.0 - a.0) / l, (b.1 - a.1) / l);
    let along = |p: P| p.0 * u.0 + p.1 * u.1;
    let across = |p: P| p.1 * u.0 - p.0 * u.1;
    let (mut lo, mut hi, mut near, mut far, mut longest) = (f32::MIN, f32::MAX, f32::MAX, f32::MIN, 0.0f32);
    for (p, q) in &ends {
        let (s, t) = (along(*p), along(*q));
        if (across(*p) - across(*q)).abs() > 0.45 * (s - t).abs() {
            return None; // not parallel to the first
        }
        (lo, hi) = (lo.max(s.min(t)), hi.min(s.max(t)));
        let m = (across(*p) + across(*q)) / 2.0;
        (near, far) = (near.min(m), far.max(m));
        longest = longest.max((s - t).abs());
    }
    // The three must lie over each other: rulings of a table or the bars of an E do not.
    if hi - lo < 0.6 * longest || far - near > 0.4 * longest {
        return None;
    }
    let mine: HashSet<Id> = last.iter().map(|i| i.id).collect();
    let mut out = Scratch::default();
    for i in items.iter().filter(|i| !mine.contains(&i.id)) {
        let r = path_box(i);
        let c = ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0);
        let inner = (hi - lo) * 0.08;
        if along(c) < lo + inner || along(c) > hi - inner {
            continue;
        }
        let hit = match &i.kind {
            // Struck by most of the lines, somewhere between their ends.
            Kind::Stroke(s) if s.brush != Brush::Highlighter => ends.iter().filter(|e| ink::touches(s, e.0, e.1, 0.5)).count() >= 2,
            Kind::Math(_) | Kind::Text(_) => {
                r.w().max(r.h()) < longest * 1.5 && ends.iter().filter(|e| r.contains((e.0.0 + e.1.0) / 2.0, (e.0.1 + e.1.1) / 2.0)).count() >= 2
            }
            _ => false,
        };
        if hit {
            out.gone.insert(i.id);
        }
    }
    if out.is_empty() {
        return None;
    }
    out.with_marks(items);
    out.gone.extend(mine);
    Some(out)
}

/// The text without the letters for which `hit` says yes, or `None` if none is hit.
pub fn strike_letters(t: &Text, hit: impl Fn(f32, f32) -> bool) -> Option<String> {
    let l = crate::text::layout(t);
    let mut keep = String::new();
    let (mut any, mut line) = (false, f32::NAN);
    for r in &l.runs {
        if r.y != line && !line.is_nan() && r.y > line + t.size * 0.5 && t.text.contains('\n') {
            keep.push('\n');
        }
        line = r.y;
        let k = t.size / crate::text::FACES[r.face].upem;
        let mut cx = t.pos[0] + r.x;
        let mut at: Vec<(usize, f32, f32)> = vec![]; // cluster, left, right
        for g in &r.glyphs {
            match at.last_mut() {
                Some(a) if a.0 == g.cluster => a.2 = cx + g.adv * k,
                _ => at.push((g.cluster, cx, cx + g.adv * k)),
            }
            cx += g.adv * k;
        }
        for (n, (c, x0, x1)) in at.iter().enumerate() {
            let end = at.get(n + 1).map_or(r.text.len(), |a| a.0);
            let Some(s) = r.text.get(*c..end) else { return None };
            // Test at the height of the letters, a little above the baseline.
            if x1 > x0 && hit((x0 + x1) / 2.0, t.pos[1] + r.y - t.size * 0.25) {
                any = true;
            } else {
                keep.push_str(s);
            }
        }
    }
    any.then_some(keep)
}

// ---------------------------------------------------------------- level lines

/// Typical height of a letter among these strokes.
pub fn letter(v: &[Arc<Item>]) -> f32 {
    let mut h: Vec<f32> = v.iter().filter(|i| stroke(i).is_some()).map(|i| path_box(i).h()).filter(|h| *h > 2.0).collect();
    if h.is_empty() {
        return 16.0;
    }
    h.sort_by(f32::total_cmp);
    // Dots, vowels and tone marks are many in Thai; only count what is at least half as tall as the tall ones.
    let tall = h[(h.len() * 9 / 10).min(h.len() - 1)];
    h.retain(|x| *x >= 0.5 * tall);
    median(&mut h).clamp(5.0, 220.0)
}

/// Letter height of writing so large that it could be taken for drawings: several strokes of
/// like height side by side.
pub fn large_letters(v: &[Arc<Item>]) -> Option<f32> {
    let mut b: Vec<Rect> = v.iter().filter(|i| stroke(i).is_some()).map(|i| path_box(i)).collect();
    let m = median(&mut b.iter().map(|r| r.h()).collect::<Vec<_>>());
    b.retain(|r| (0.5 * m..1.7 * m).contains(&r.h()) && r.w() < 2.5 * m);
    b.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mid = |r: &Rect| (r.y0 + r.y1) / 2.0;
    let apart = b.windows(2).all(|w| w[1].x0 > (w[0].x0 + w[0].x1) / 2.0 && (mid(&w[0]) - mid(&w[1])).abs() < 0.6 * m);
    (b.len() >= 3 && b.len() * 2 > v.len() && apart).then_some(m)
}

/// Part of a drawing rather than of writing whose letters are this high.
pub fn drawn(i: &Item, letter: f32) -> bool {
    let b = path_box(i);
    b.h() > 3.2 * letter || (b.w() > 7.0 * letter && b.h() > 0.12 * b.w().min(12.0 * letter)) || b.w() > 30.0 * letter
}

/// Where a line of writing sits: `y = at + slope * (x - x0)`.
#[derive(Clone, Copy, Debug)]
pub struct Base {
    pub x0: f32,
    pub x1: f32,
    pub at: f32,
    pub slope: f32,
}

impl Base {
    pub fn y(&self, x: f32) -> f32 {
        self.at + self.slope * (x - self.x0)
    }
}

fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

/// The line on which letter-sized strokes stand. Medians keep descenders, tone marks and
/// superscripts from bending it.
pub fn baseline(v: &[Arc<Item>], letter: f32) -> Option<Base> {
    let mut p: Vec<P> = v
        .iter()
        .map(|i| path_box(i))
        .filter(|b| (0.6 * letter..1.8 * letter).contains(&b.h()) && b.w() < 4.0 * letter)
        .map(|b| ((b.x0 + b.x1) / 2.0, b.y1))
        .collect();
    if p.is_empty() {
        return None;
    }
    p.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (x0, x1) = (p[0].0, p[p.len() - 1].0);
    let mut slope = 0.0;
    if p.len() >= 4 && x1 - x0 > 3.0 * letter {
        let mut m: Vec<f32> = vec![];
        for i in 0..p.len() {
            for j in i + 1..p.len() {
                if p[j].0 - p[i].0 > letter {
                    m.push((p[j].1 - p[i].1) / (p[j].0 - p[i].0));
                }
            }
        }
        if !m.is_empty() {
            slope = median(&mut m).clamp(-0.4, 0.4);
        }
    }
    let at = median(&mut p.iter().map(|q| q.1 - slope * (q.0 - x0)).collect::<Vec<_>>());
    Some(Base { x0, x1, at, slope })
}

/// Fractions and other stacked formulas have more than one level and must keep it.
pub fn stacked(v: &[Arc<Item>], letter: f32) -> bool {
    bars(v, letter).next().is_some()
}

/// Level strokes with ink both above and below.
fn bars<'a>(v: &'a [Arc<Item>], letter: f32) -> impl Iterator<Item = Rect> + 'a {
    v.iter().filter_map(move |i| {
        let s = stroke(i)?;
        let b = path_box(i);
        let flat = b.w() > 0.8 * letter && b.h() < 0.3 * b.w().min(2.0 * letter) && s.brush != Brush::Highlighter;
        let side = |up: bool| {
            v.iter().any(|o| {
                let r = path_box(o);
                let (mx, gap) = ((r.x0 + r.x1) / 2.0, if up { b.y0 - r.y1 } else { r.y0 - b.y1 });
                r.h() > 0.45 * letter && mx > b.x0 - 2.0 && mx < b.x1 + 2.0 && gap > -0.35 * letter && gap < 1.4 * letter
            })
        };
        (flat && side(true) && side(false)).then_some(b)
    })
}

/// Lines of writing; the parts of a fraction stay together.
pub fn rows(v: &[Arc<Item>]) -> Vec<Vec<Arc<Item>>> {
    let h = letter(v);
    let mut l = crate::hwr::lines(v);
    for b in bars(v, h).collect::<Vec<_>>() {
        let near = |r: &[Arc<Item>]| {
            r.iter().any(|i| {
                let q = path_box(i);
                q.x1 > b.x0 && q.x0 < b.x1 && q.y0 < b.y1 + 1.4 * h && q.y1 > b.y0 - 1.4 * h
            })
        };
        let (mut hit, rest): (Vec<_>, Vec<_>) = l.into_iter().partition(|r| near(r));
        l = rest;
        if !hit.is_empty() {
            let mut one = hit.remove(0);
            hit.into_iter().for_each(|x| one.extend(x));
            one.sort_by_key(|i| i.id);
            l.push(one);
        }
    }
    l
}

pub fn moved(i: &Arc<Item>, dy: f32) -> Arc<Item> {
    let mut c = (**i).clone();
    c.transform([0.0; 2], 1.0, 1.0, 0.0, [0.0, dy]);
    Arc::new(c)
}

/// Bring a drifting line onto the level `to`. Marks and small signs move with the letters beside them.
pub fn level(v: &[Arc<Item>], b: &Base, letter: f32, to: f32) -> Vec<Arc<Item>> {
    v.iter()
        .map(|i| {
            let r = path_box(i);
            let x = ((r.x0 + r.x1) / 2.0).clamp(b.x0, b.x1);
            let dy = (to - b.y(x)).clamp(-3.0 * letter, 3.0 * letter);
            if dy.abs() < 0.2 { i.clone() } else { moved(i, dy) }
        })
        .collect()
}

/// Printed line nearest to `y`: first line and spacing.
pub fn printed(kind: Paper) -> Option<(f32, f32)> {
    match kind {
        Paper::Ruled | Paper::Legal => Some((72.0, 24.0)),
        Paper::RuledNarrow => Some((60.0, 18.0)),
        Paper::Cornell => Some((96.0, 24.0)),
        Paper::Todo => Some((98.0, 30.0)),
        _ => None,
    }
}

/// Take the tremble out of a stroke: even spacing, then a light blur that keeps both ends.
pub fn soften(s: &Stroke) -> Stroke {
    if s.pts.len() < 5 || matches!(s.brush, Brush::Shape | Brush::Highlighter) {
        return s.clone();
    }
    let len: f32 = s.pts.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum();
    let step = (len / 400.0).max(0.7);
    let mut v = vec![s.pts[0]];
    let mut left = step;
    for w in s.pts.windows(2) {
        let d = (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
        let mut at = left;
        while at < d {
            let k = at / d;
            let l = |a: f32, b: f32| a + (b - a) * k;
            v.push(Pt { x: l(w[0].x, w[1].x), y: l(w[0].y, w[1].y), p: l(w[0].p, w[1].p), t: w[0].t });
            at += step;
        }
        left = at - d;
    }
    v.extend(s.pts.last());
    for _ in 0..4 {
        let o = v.clone();
        for k in 1..o.len() - 1 {
            let f = |a: f32, b: f32, c: f32| (a + 2.0 * b + c) / 4.0;
            v[k].x = f(o[k - 1].x, o[k].x, o[k + 1].x);
            v[k].y = f(o[k - 1].y, o[k].y, o[k + 1].y);
            v[k].p = f(o[k - 1].p, o[k].p, o[k + 1].p);
        }
    }
    Stroke { pts: ink::thin(v, 0.05), ..s.clone() }
}

// ---------------------------------------------------------------- geometry

/// A clean figure for a stroke that is clearly a drawing: much larger than the writing around it,
/// and close to the figure all along. Letters and digits never qualify.
pub fn figure(s: &Stroke, letter: f32) -> Option<Vec<P>> {
    if matches!(s.brush, Brush::Shape | Brush::Highlighter) || s.pts.len() < 4 {
        return None;
    }
    let mut b = Rect::EMPTY;
    s.pts.iter().for_each(|p| b.add(p.x, p.y));
    let diag = b.w().hypot(b.h());
    let len: f32 = s.pts.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum();
    let (p, q) = (s.pts[0], s.pts[s.pts.len() - 1]);
    let chord = (q.x - p.x).hypot(q.y - p.y);
    let straight = chord > 0.965 * len && diag > (2.5 * letter).max(50.0);
    let closed = chord < 0.2 * len && diag > (2.3 * letter).max(42.0) && b.w().min(b.h()) > 0.12 * diag;
    if !straight && !closed {
        return None;
    }
    let mut v = ink::recognize(&s.pts)?;
    let round = v.len() > 20;
    if closed && !round && v.len() > 6 {
        return None;
    }
    let off = |x: f32, y: f32| v.windows(2).map(|w| ink::seg_dist2((x, y), w[0], w[1])).fold(f32::MAX, f32::min).sqrt();
    let (mut sum, mut max) = (0.0, 0.0f32);
    for p in &s.pts {
        let d = off(p.x, p.y);
        sum += d;
        max = max.max(d);
    }
    let mean = sum / s.pts.len() as f32;
    if mean >= 0.045 * diag || max >= 0.16 * diag {
        return None;
    }
    if !round {
        settle(&mut v);
    }
    Some(v)
}

/// Sides that are nearly level or upright become exactly so.
fn settle(v: &mut [P]) {
    let n = v.len();
    let ring = n > 3 && v[0] == v[n - 1];
    for i in 0..n - 1 {
        let (a, b) = (v[i], v[i + 1]);
        let (dx, dy) = ((b.0 - a.0).abs(), (b.1 - a.1).abs());
        if dy < 0.08 * dx {
            let m = (a.1 + b.1) / 2.0;
            (v[i].1, v[i + 1].1) = (m, m);
        } else if dx < 0.08 * dy {
            let m = (a.0 + b.0) / 2.0;
            (v[i].0, v[i + 1].0) = (m, m);
        }
        if ring {
            // First and last are the same corner.
            if i == 0 { v[n - 1] = v[0] } else if i == n - 2 { v[0] = v[n - 1] }
        }
    }
}

/// Close small gaps between the ends of straight lines, so three strokes make a triangle.
/// `fixed` lines attract but do not move.
pub fn join_ends(lines: &mut [[P; 2]], fixed: &[[P; 2]], reach: f32) {
    let len = |l: &[P; 2]| (l[1].0 - l[0].0).hypot(l[1].1 - l[0].1);
    for i in 0..lines.len() {
        for e in 0..2 {
            let p = lines[i][e];
            let r = reach.min(0.22 * len(&lines[i]));
            let near = |q: P| (q.0 - p.0).hypot(q.1 - p.1);
            if let Some(q) = fixed.iter().flatten().copied().filter(|q| near(*q) < r).min_by(|a, b| near(*a).total_cmp(&near(*b))) {
                lines[i][e] = q;
                continue;
            }
            let best = (i + 1..lines.len()).flat_map(|j| [(j, 0), (j, 1)]).filter(|(j, f)| near(lines[*j][*f]) < r).min_by(|a, b| near(lines[a.0][a.1]).total_cmp(&near(lines[b.0][b.1])));
            if let Some((j, f)) = best {
                let q = lines[j][f];
                let m = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
                (lines[i][e], lines[j][f]) = (m, m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hwr::sample::write;

    fn pts(v: &[P]) -> Vec<Pt> {
        // Sample the corners densely, with a little tremble.
        let mut out = vec![];
        for w in v.windows(2) {
            let n = ((w[1].0 - w[0].0).hypot(w[1].1 - w[0].1) / 1.5).ceil().max(1.0) as usize;
            for k in 0..n {
                let t = k as f32 / n as f32;
                let j = ((out.len() * 7919) % 13) as f32 / 13.0 - 0.5;
                out.push(Pt { x: w[0].0 + (w[1].0 - w[0].0) * t + j * 0.5, y: w[0].1 + (w[1].1 - w[0].1) * t - j * 0.5, p: 0.5, t: 0 });
            }
        }
        out.push(Pt { x: v[v.len() - 1].0, y: v[v.len() - 1].1, p: 0.5, t: 0 });
        out
    }
    fn draw(v: &[P]) -> Arc<Item> {
        Item::new(Kind::Stroke(Stroke { brush: Brush::Ball, color: [0, 0, 0, 255], width: 1.8, fill: None, dashed: false, pts: pts(v), at: 0 }))
    }
    fn rub(x0: f32, x1: f32, y0: f32, y1: f32, n: usize) -> Vec<P> {
        (0..n).map(|i| (if i % 2 == 0 { x0 } else { x1 }, y0 + (y1 - y0) * i as f32 / (n - 1) as f32)).collect()
    }

    #[test]
    fn scratching_out_removes_what_is_under_it() {
        let v = write("แมว", "Mali", 50.0, 50.0, 30.0);
        let b = ink::bounds(&v);
        let s = scratch(&pts(&rub(b.x0 - 4.0, b.x1 + 4.0, b.y0, b.y1, 9)), &v).expect("a scratch");
        assert_eq!(s.gone.len(), v.len());
        // Steep passes work too, and a neighbour is left alone.
        let mut two = v.clone();
        two.extend(write("หมา", "Mali", 160.0, 50.0, 30.0));
        let up: Vec<P> = (0..14).map(|i| (b.x0 + b.w() * i as f32 / 13.0, if i % 2 == 0 { b.y0 - 14.0 } else { b.y1 + 14.0 })).collect();
        let s = scratch(&pts(&up), &two).expect("a steep scratch");
        assert_eq!(s.gone, v.iter().map(|i| i.id).collect());
        // Over nothing it stays ink.
        assert!(scratch(&pts(&rub(300.0, 360.0, 300.0, 330.0, 9)), &two).is_none());
    }

    #[test]
    fn letters_are_not_scratches() {
        for (name, v) in [
            ("w", vec![(0.0, 0.0), (5.0, 20.0), (10.0, 4.0), (15.0, 20.0), (20.0, 0.0)]),
            ("m", vec![(0.0, 20.0), (1.0, 0.0), (8.0, 20.0), (9.0, 0.0), (16.0, 20.0)]),
            ("z", vec![(0.0, 0.0), (16.0, 0.0), (0.0, 20.0), (16.0, 20.0)]),
            ("3", vec![(0.0, 0.0), (12.0, 4.0), (3.0, 10.0), (13.0, 15.0), (0.0, 20.0)]),
            ("ฒ", vec![(4.0, 6.0), (2.0, 4.0), (0.0, 6.0), (2.0, 20.0), (8.0, 4.0), (12.0, 8.0), (14.0, 4.0), (16.0, 20.0), (22.0, 20.0), (22.0, 0.0)]),
            ("ณ", vec![(4.0, 4.0), (2.0, 2.0), (4.0, 20.0), (8.0, 1.0), (12.0, 4.0), (12.0, 20.0), (15.0, 17.0), (19.0, 20.0), (19.0, 0.0)]),
            ("resistor", vec![(0.0, 0.0), (6.0, -8.0), (18.0, 8.0), (30.0, -8.0), (42.0, 8.0), (54.0, -8.0), (60.0, 0.0)]),
        ] {
            assert!(!zigzag(&pts(&v)), "{name}");
        }
    }

    #[test]
    fn shading_inside_a_triangle_keeps_it() {
        let tri = draw(&[(0.0, 100.0), (60.0, 0.0), (120.0, 100.0), (0.0, 100.0)]);
        assert!(scratch(&pts(&rub(35.0, 85.0, 55.0, 90.0, 9)), &[tri]).is_none());
    }

    #[test]
    fn three_strikes_remove_a_word() {
        let v = write("ผิด", "Mali", 50.0, 50.0, 30.0);
        let b = ink::bounds(&v);
        let y = (b.y0 + b.y1) / 2.0 + 4.0;
        let hits: Vec<_> = [-4.0, 0.0, 4.0].iter().map(|d| draw(&[(b.x0 - 5.0, y + d), (b.x1 + 5.0, y - d)])).collect();
        let mut all = v.clone();
        all.extend(hits.iter().cloned());
        let s = strikes(&hits, &all).expect("strikes");
        assert!(s.gone.len() >= 3 + v.len() - 1, "{} of {}", s.gone.len(), all.len());
        assert!(strikes(&hits[..2], &all).is_none());
        // E: a stem and three bars that start on it.
        let stem = draw(&[(200.0, 100.0), (200.0, 140.0)]);
        let e: Vec<_> = [100.0, 120.0, 140.0].iter().map(|y| draw(&[(199.0, *y), (225.0, *y)])).collect();
        let mut all = vec![stem];
        all.extend(e.iter().cloned());
        assert!(strikes(&e, &all).is_none());
        // Columns ruled into a table.
        let rows: Vec<_> = (0..4).map(|i| draw(&[(0.0, i as f32 * 25.0), (200.0, i as f32 * 25.0)])).collect();
        let cols: Vec<_> = (1..4).map(|i| draw(&[(i as f32 * 50.0, 0.0), (i as f32 * 50.0, 75.0)])).collect();
        let mut all = rows;
        all.extend(cols.iter().cloned());
        assert!(strikes(&cols, &all).is_none());
    }

    #[test]
    fn letters_can_be_struck_from_text() {
        let t = Text { pos: [10.0, 10.0], width: 500.0, text: "กขคงจ".into(), font: "Mali".into(), size: 20.0, color: [0, 0, 0, 255], bold: false, underline: false, align: 0, fill: None };
        let r = crate::text::layout(&t).lines[0];
        let mid = 10.0 + (r[0] + r[1]) / 2.0;
        assert_eq!(strike_letters(&t, |x, _| (x - mid).abs() < 4.0).as_deref(), Some("กขงจ"));
        assert_eq!(strike_letters(&t, |_, _| false), None);
    }

    /// Letters that climb as they go, as happens when one looks at the screen and not the hand.
    fn climbing(s: &str, slope: f32) -> Vec<Arc<Item>> {
        write(s, "Mali", 40.0, 200.0, 30.0).iter().map(|i| moved(i, -slope * (path_box(i).x0 - 40.0))).collect()
    }

    #[test]
    fn climbing_lines_become_level() {
        for text in ["วันนี้เรียนฟิสิกส์สนุกมาก", "ผู้ใหญ่บ้านกินน้ำที่นี่", "the quick brown fox jumps"] {
            let flat = write(text, "Mali", 40.0, 200.0, 30.0);
            let v = climbing(text, 0.12);
            let h = letter(&v);
            let b = baseline(&v, h).unwrap();
            assert!((b.slope + 0.12).abs() < 0.025, "{text}: {b:?}");
            let out = level(&v, &b, h, b.y(b.x0));
            // Every stroke, marks included, is back where it belongs up to one common shift.
            let mut d: Vec<f32> = out.iter().zip(&flat).map(|(a, b)| path_box(a).y0 - path_box(b).y0).collect();
            let m = median(&mut d);
            assert!(d.iter().all(|x| (x - m).abs() < 0.22 * h), "{text}: {d:?}");
        }
    }

    #[test]
    fn fractions_keep_their_levels() {
        let mut v = write("12", "Mali", 50.0, 20.0, 30.0);
        v.push(draw(&[(48.0, 62.0), (95.0, 61.0)]));
        v.extend(write("35", "Mali", 50.0, 58.0, 30.0));
        assert!(stacked(&v, letter(&v)));
        assert_eq!(rows(&v).len(), 1);
        let w = write("สวัสดี", "Mali", 50.0, 20.0, 30.0);
        assert!(!stacked(&w, letter(&w)));
    }

    #[test]
    fn only_real_drawings_become_figures() {
        let f = |v: &[P], h: f32| figure(stroke(&draw(v)).unwrap(), h);
        let circle: Vec<P> = (0..=40).map(|i| (i as f32 / 40.0 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| (100.0 + 50.0 * c + s, 100.0 + 47.0 * s)).collect();
        assert!(f(&circle, 18.0).is_some_and(|v| v.len() > 20));
        assert_eq!(f(&[(0.0, 100.0), (60.0, 0.0), (120.0, 98.0), (3.0, 101.0)], 18.0).map(|v| v.len()), Some(4));
        let v = f(&[(0.0, 100.0), (60.0, 0.0), (120.0, 96.0), (1.0, 101.0)], 18.0).unwrap();
        let level = v.windows(2).filter(|w| w[0].1 == w[1].1).count();
        assert!(level == 1 && v[0] == v[3], "{v:?}");
        assert_eq!(f(&[(0.0, 0.0), (120.0, 3.0), (118.0, 70.0), (1.0, 72.0), (1.0, 2.0)], 18.0).map(|v| v.len()), Some(5));
        assert!(f(&[(0.0, 0.0), (150.0, 4.0)], 18.0).is_some());
        // The same circle among equally large writing is the letter O.
        assert!(f(&circle, 90.0).is_none());
        let parabola: Vec<P> = (-20..=20).map(|i| (i as f32 * 4.0, (i * i) as f32 * 0.3)).collect();
        assert!(f(&parabola, 18.0).is_none());
        for s in ["o0O1l-", "กขอวบป", "+=x/", "∫√"] {
            for i in write(s, "Mali", 0.0, 0.0, 34.0) {
                assert!(figure(stroke(&i).unwrap(), 18.0).is_none(), "{s}");
            }
        }
    }

    #[test]
    fn three_lines_close_into_a_triangle() {
        let mut l = [[(0.0, 100.0), (60.0, 2.0)], [(63.0, 0.0), (120.0, 97.0)], [(118.0, 101.0), (4.0, 102.0)]];
        join_ends(&mut l, &[], 12.0);
        assert_eq!((l[0][1], l[1][1], l[2][1]), (l[1][0], l[2][0], l[0][0]));
    }

    #[test]
    fn softening_keeps_the_ends_and_the_form() {
        let i = draw(&[(0.0, 0.0), (30.0, 25.0), (60.0, 0.0)]);
        let s = stroke(&i).unwrap();
        let o = soften(s);
        assert_eq!((o.pts[0].x, o.pts[o.pts.len() - 1].x), (s.pts[0].x, s.pts[s.pts.len() - 1].x));
        assert!(s.pts.iter().all(|p| ink::touches(&o, (p.x, p.y), (p.x, p.y), 1.6)));
    }
}
