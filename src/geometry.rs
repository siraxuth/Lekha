//! Drawing figures by hand: rough strokes become exact lines, polygons, circles and curves, their
//! ends find the corners of what is already there, and the result can be reshaped by its corners.

use crate::{
    ink::{seg_dist2, thin},
    model::{Brush, Kind, Pt, Stroke, Item, Rect},
};
use std::{f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU}, sync::Arc};

pub type P = (f32, f32);

const ROUND: usize = 72;
const CURVE: usize = 48;

fn sub(a: P, b: P) -> P {
    (a.0 - b.0, a.1 - b.1)
}
fn add(a: P, b: P, k: f32) -> P {
    (a.0 + b.0 * k, a.1 + b.1 * k)
}
fn dot(a: P, b: P) -> f32 {
    a.0 * b.0 + a.1 * b.1
}
pub fn dist(a: P, b: P) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}
fn mid(a: P, b: P) -> P {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}
/// Angle between two directions, 0..=π.
fn between(u: P, v: P) -> f32 {
    (dot(u, v) / (u.0.hypot(u.1) * v.0.hypot(v.1)).max(1e-6)).clamp(-1.0, 1.0).acos()
}

fn box_of(v: &[P]) -> Rect {
    let mut b = Rect::EMPTY;
    v.iter().for_each(|p| b.add(p.0, p.1));
    b
}

/// Mean and largest distance of the ink from a figure.
fn miss(ink: &[P], fig: &[P]) -> (f32, f32) {
    let (mut sum, mut max) = (0.0, 0.0f32);
    for p in ink {
        let d = fig.windows(2).map(|w| seg_dist2(*p, w[0], w[1])).fold(f32::MAX, f32::min).sqrt();
        sum += d;
        max = max.max(d);
    }
    (sum / ink.len().max(1) as f32, max)
}

/// Evenly spaced points along the ink, so a pause does not count for more.
fn even(pts: &[Pt], n: usize) -> Vec<P> {
    let len: f32 = pts.windows(2).map(|w| dist((w[0].x, w[0].y), (w[1].x, w[1].y))).sum();
    let step = (len / n as f32).max(1e-3);
    let mut out = vec![(pts[0].x, pts[0].y)];
    let mut need = step;
    for w in pts.windows(2) {
        let (a, b) = ((w[0].x, w[0].y), (w[1].x, w[1].y));
        let l = dist(a, b);
        let mut at = need;
        while at <= l && out.len() < n {
            out.push(add(a, sub(b, a), at / l));
            at += step;
        }
        need = at - l;
    }
    out.push((pts[pts.len() - 1].x, pts[pts.len() - 1].y));
    out
}

/// A slip of the pen when it touches down or lifts is no part of the figure.
fn without_hooks(pts: &[Pt]) -> Vec<P> {
    let v = even(pts, 120);
    let len = v.windows(2).map(|w| dist(w[0], w[1])).sum::<f32>();
    let k = 4;
    let bend = |a: P, b: P, c: P| between(sub(b, a), sub(c, b)) > 0.9;
    let (mut i, mut j) = (0, v.len());
    if v.len() > 40 && len > 40.0 {
        if bend(v[0], v[k], v[3 * k]) && dist(v[0], v[k]) < 0.05 * len {
            i = k;
        }
        let n = v.len() - 1;
        if bend(v[n - 3 * k], v[n - k], v[n]) && dist(v[n], v[n - k]) < 0.05 * len {
            j = n - k + 1;
        }
    }
    v[i..j].to_vec()
}

/// The exact figure a stroke was meant to be. `letter` is the height of writing nearby: only what is
/// clearly larger is a drawing, so letters, digits and signs stay as they are.
pub fn clean(pts: &[Pt], letter: f32) -> Option<Vec<P>> {
    if pts.len() < 3 {
        return None;
    }
    let raw = even(pts, 120);
    let b = box_of(&raw);
    let diag = b.w().hypot(b.h());
    let len: f32 = raw.windows(2).map(|w| dist(w[0], w[1])).sum();
    if diag < (1.7 * letter).max(8.0) {
        return None;
    }
    if let Some(l) = line(&raw, diag).or_else(|| radical(&raw, letter)) {
        return Some(l);
    }
    let v = without_hooks(pts);
    let gap = dist(raw[0], raw[raw.len() - 1]).min(dist(v[0], v[v.len() - 1]));
    if gap < 0.2 * len.min(3.0 * diag) && b.w().min(b.h()) > 0.12 * diag && len < 4.2 * diag {
        return (diag > 2.0 * letter).then(|| closed(&v, diag)).flatten();
    }
    if diag < 2.6 * letter {
        return None;
    }
    match (corners(&v, diag), curve(&v, diag)) {
        // A trembling curve can be matched by enough short sides; it is a curve all the same.
        (Some(c), Some(r)) => Some(if miss(&v, &r).0 < 1.5 * miss(&v, &c).0 + 0.3 { r } else { c }),
        (c, r) => c.or(r),
    }
}

fn line(v: &[P], diag: f32) -> Option<Vec<P>> {
    let (a, b) = (v[0], v[v.len() - 1]);
    let (chord, len) = (dist(a, b), v.windows(2).map(|w| dist(w[0], w[1])).sum::<f32>());
    // Along the ink as a whole rather than from its first to its last point.
    let c = v.iter().fold((0.0, 0.0), |s, p| add(s, *p, 1.0 / v.len() as f32));
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for p in v {
        let d = sub(*p, c);
        (xx, xy, yy) = (xx + d.0 * d.0, xy + d.0 * d.1, yy + d.1 * d.1);
    }
    let t = 0.5 * (2.0 * xy).atan2(xx - yy);
    let u = (t.cos(), t.sin());
    let along = |p: P| dot(sub(p, c), u);
    let (mean, max) = miss(v, &[a, b]);
    // Short lines may wobble by a point or so whatever their length.
    if chord > 0.9 * len && chord > 0.95 * diag && max < 0.05 * diag + 0.8 && mean < 0.022 * diag + 0.4 {
        return Some(vec![add(c, u, along(a)), add(c, u, along(b))]);
    }
    // Gone over twice it is still a line.
    let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |m, p| (m.0.min(along(*p)), m.1.max(along(*p))));
    let ends = vec![add(c, u, lo), add(c, u, hi)];
    (len < 5.0 * diag && miss(v, &ends).1 < 0.025 * diag + 0.5).then_some(ends)
}

/// The largest distance of a run of ink from the straight line between its ends.
fn bow(v: &[P]) -> f32 {
    miss(v, &[v[0], v[v.len() - 1]]).1
}

/// A tick: down, then steeply up. Returns start, bottom and top.
pub fn tick(v: &[P]) -> Option<[P; 3]> {
    let n = v.len() - 1;
    let low = (0..=n).max_by(|a, b| v[*a].1.total_cmp(&v[*b].1))?;
    if low == 0 || low == n {
        return None;
    }
    // Some begin with a little stroke upwards; the hook starts at its top.
    let top = (0..low).min_by(|a, b| v[*a].1.total_cmp(&v[*b].1))?;
    let (a, b, c) = (v[top], v[low], v[n]);
    let (down, up) = (b.1 - a.1, b.1 - c.1);
    let ok = up > 5.0
        && (0.12 * up..1.15 * up).contains(&down)
        && b.0 - a.0 > -0.15 * up
        && (-0.25 * up..0.9 * up).contains(&(c.0 - b.0))
        && dist(v[0], a) < 0.45 * up
        && bow(&v[low..]) < 0.2 * up + 0.5
        && bow(&v[top..=low]) < 0.25 * dist(a, b) + 0.6;
    ok.then_some([a, b, c])
}

/// A tick and the bar over what is under the root, as one figure with a level bar.
pub fn root(t: [P; 3], bar: &[P]) -> Option<Vec<P>> {
    let [a, b, _] = t;
    let (p, q) = (bar[0], bar[bar.len() - 1]);
    let (long, up) = (q.0 - p.0, b.1 - p.1);
    if long < 0.9 * up || (q.1 - p.1).abs() > 0.3 * long || bow(bar) > 0.13 * long + 0.8 {
        return None;
    }
    let mut ys: Vec<f32> = bar.iter().map(|p| p.1).collect();
    ys.sort_by(f32::total_cmp);
    let y = ys[ys.len() / 2];
    let far = bar.iter().map(|p| p.0).fold(f32::MIN, f32::max);
    // The rising side leans to the right, or stands upright.
    let x = p.0.max(b.0);
    Some(vec![a, b, (x, y), (far, y)])
}

/// A square root sign in one stroke: short down, long up, and a bar to the right.
fn radical(v: &[P], letter: f32) -> Option<Vec<P>> {
    let n = v.len() - 1;
    let b = box_of(v);
    if b.w() < 1.4 * letter || b.h() < 0.6 * letter {
        return None;
    }
    // The bottom is early on, and the corner is what lies farthest from the way to the end.
    let low = (1..n * 3 / 4).max_by(|a, b| v[*a].1.total_cmp(&v[*b].1))?;
    let (p, q) = (v[low], v[n]);
    let d = sub(q, p);
    let turn = (low + 1..n).min_by(|i, j| {
        let k = |i: usize| { let e = sub(v[i], p); d.0 * e.1 - d.1 * e.0 };
        k(*i).total_cmp(&k(*j))
    })?;
    root(tick(&v[..=turn])?, &v[turn..])
}

/// The same run of straight sides as a pen would have left it, for ink that is still to be read.
pub fn inked(v: &[P]) -> Vec<P> {
    let mut o = vec![v[0]];
    for w in v.windows(2) {
        let n = (dist(w[0], w[1]) / 1.5).ceil().max(1.0) as usize;
        o.extend((1..=n).map(|i| add(w[0], sub(w[1], w[0]), i as f32 / n as f32)));
    }
    o
}

pub fn spaced(pts: &[Pt]) -> Vec<P> {
    even(pts, 80)
}

/// Straight sides that meet in real corners: angles, zigzags, a radical sign. Curves have none.
fn corners(v: &[P], diag: f32) -> Option<Vec<P>> {
    let as_pts: Vec<Pt> = v.iter().map(|p| Pt { x: p.0, y: p.1, p: 0.5, t: 0 }).collect();
    let c: Vec<P> = thin(as_pts, diag * 0.05).iter().map(|p| (p.x, p.y)).collect();
    if !(3..=7).contains(&c.len()) || c.windows(2).any(|w| dist(w[0], w[1]) < 0.12 * diag) {
        return None;
    }
    let (mean, max) = miss(v, &c);
    // A wave comes near its zigzag, but not as near as sides drawn straight.
    // Each side is judged by its own length: a long one may waver more than a short one.
    let at: Vec<usize> = c.iter().map(|q| (0..v.len()).min_by(|a, b| dist(v[*a], *q).total_cmp(&dist(v[*b], *q))).unwrap_or(0)).collect();
    let straight = at.windows(2).all(|w| w[0] < w[1] && miss(&v[w[0]..=w[1]], &[v[w[0]], v[w[1]]]).0 < 0.02 * dist(v[w[0]], v[w[1]]) + 0.7);
    (mean < 0.022 * diag && max < 0.06 * diag && straight && sharp(v, &c, false)).then(|| {
        let mut c = c;
        settle(&mut c);
        c
    })
}

/// Does the line turn at the corners, rather than all along?
fn sharp(v: &[P], c: &[P], ring: bool) -> bool {
    let n = v.len();
    let w = (n / 18).max(2);
    let m = if ring { c.len() - 1 } else { c.len() };
    let at = |i: isize| if ring { v[i.rem_euclid(n as isize) as usize] } else { v[i.clamp(0, n as isize - 1) as usize] };
    let which = if ring { 0..m } else { 1..m - 1 };
    let mut turn = 0.0;
    let mut here = 0.0;
    for i in which {
        let (a, q, b) = (c[(i + m - 1) % m], c[i], c[(i + 1) % m]);
        let k = (0..n).min_by(|x, y| dist(v[*x], q).total_cmp(&dist(v[*y], q))).unwrap_or(0) as isize;
        let w = w as isize;
        turn += between(sub(q, a), sub(b, q));
        here += between(sub(at(k - 1), at(k - 1 - w)), sub(at(k + 1 + w), at(k + 1)));
    }
    here > 0.66 * turn
}

fn closed(v: &[P], diag: f32) -> Option<Vec<P>> {
    let e = ellipse(v);
    let e_miss = e.as_ref().map_or((f32::MAX, f32::MAX), |e| miss(v, e));
    let mut poly = polygon(v, diag);
    let p_miss = poly.as_ref().map_or((f32::MAX, f32::MAX), |p| miss(v, p));
    // With enough corners any roundish outline can be matched.
    let many = [1.0, 1.4, 1.6, 4.0, 4.0][poly.as_ref().map_or(0, |p| p.len().saturating_sub(5).min(4))];
    if e_miss.0 < 0.035 * diag && e_miss.1 < 0.12 * diag && (e_miss.0 < p_miss.0 * many || poly.as_ref().is_some_and(|p| !sharp(v, p, true))) {
        return e;
    }
    if p_miss.0 > 0.04 * diag || p_miss.1 > 0.15 * diag {
        return None;
    }
    if let Some(p) = &mut poly {
        regular(p);
    }
    poly
}

pub fn oval(c: P, u: P, v: P) -> Vec<P> {
    let mut o: Vec<P> = (0..ROUND).map(|i| (i as f32 / ROUND as f32 * TAU).sin_cos()).map(|(s, k)| add(add(c, u, k), v, s)).collect();
    o.push(o[0]);
    o
}

/// The ellipse with the area and spread of the enclosed shape.
fn ellipse(v: &[P]) -> Option<Vec<P>> {
    let o = v[0];
    let (mut a, mut cx, mut cy, mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for i in 0..v.len() {
        let (p, q) = (sub(v[i], o), sub(v[(i + 1) % v.len()], o));
        let k = p.0 * q.1 - q.0 * p.1;
        a += k / 2.0;
        cx += (p.0 + q.0) * k / 6.0;
        cy += (p.1 + q.1) * k / 6.0;
        xx += (p.0 * p.0 + p.0 * q.0 + q.0 * q.0) * k / 12.0;
        yy += (p.1 * p.1 + p.1 * q.1 + q.1 * q.1) * k / 12.0;
        xy += (p.0 * q.1 + 2.0 * p.0 * p.1 + 2.0 * q.0 * q.1 + q.0 * p.1) * k / 24.0;
    }
    if a.abs() < 20.0 {
        return None;
    }
    let (cx, cy) = (cx / a, cy / a);
    let (xx, yy, xy) = (xx / a - cx * cx, yy / a - cy * cy, xy / a - cx * cy);
    let mut t = 0.5 * (2.0 * xy).atan2(xx - yy);
    let d = ((xx - yy) / 2.0).hypot(xy);
    let (mut r0, mut r1) = (2.0 * ((xx + yy) / 2.0 + d).max(0.0).sqrt(), 2.0 * ((xx + yy) / 2.0 - d).max(0.0).sqrt());
    if r1 < 2.0 {
        return None;
    }
    if r0 / r1 < 1.17 {
        r0 = (r0 * r1).sqrt();
        (r1, t) = (r0, 0.0);
    }
    let q = (t / FRAC_PI_2).round() * FRAC_PI_2;
    if (t - q).abs() < 0.16 {
        t = q;
    }
    let (s, c) = t.sin_cos();
    Some(oval((cx + o.0, cy + o.1), (r0 * c, r0 * s), (-r1 * s, r1 * c)))
}

/// Corners of a closed outline; the first is repeated at the end.
fn polygon(v: &[P], diag: f32) -> Option<Vec<P>> {
    let b = box_of(v);
    let m = ((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0);
    // The point farthest from the middle is a corner.
    let far = (0..v.len()).max_by(|i, j| dist(v[*i], m).total_cmp(&dist(v[*j], m)))?;
    let ring: Vec<Pt> = v[far..].iter().chain(&v[..=far]).map(|p| Pt { x: p.0, y: p.1, p: 0.5, t: 0 }).collect();
    let mut c: Vec<P> = thin(ring, diag * 0.06).iter().map(|p| (p.x, p.y)).collect();
    c.pop();
    // A rounded corner gives two points close together.
    let mut i = 0;
    while c.len() > 3 && i < c.len() {
        let j = (i + 1) % c.len();
        if dist(c[i], c[j]) < 0.13 * diag {
            c[i] = mid(c[i], c[j]);
            c.remove(j);
            i = 0;
        } else {
            i += 1;
        }
    }
    // Neither is a corner where the sides hardly turn.
    let mut i = 0;
    while c.len() > 3 && i < c.len() {
        let n = c.len();
        if between(sub(c[i], c[(i + n - 1) % n]), sub(c[(i + 1) % n], c[i])) < 0.3 {
            c.remove(i);
            i = 0;
        } else {
            i += 1;
        }
    }
    if !(3..=8).contains(&c.len()) {
        return None;
    }
    refit(v, &mut c);
    c.push(c[0]);
    Some(c)
}

/// Put each side along the middle of its ink, and the corners where the sides meet.
fn refit(v: &[P], c: &mut [P]) {
    let n = c.len();
    let sides: Vec<Option<(P, P)>> = (0..n)
        .map(|i| {
            let (a, b) = (c[i], c[(i + 1) % n]);
            let (d, l) = (sub(b, a), dist(a, b).max(1e-3));
            let on: Vec<P> = v
                .iter()
                .copied()
                .filter(|p| {
                    let t = dot(sub(*p, a), d) / (l * l);
                    (0.15..=0.85).contains(&t) && seg_dist2(*p, a, b) < (0.12 * l).powi(2)
                })
                .collect();
            if on.len() < 4 {
                return None;
            }
            let k = on.len() as f32;
            let m = on.iter().fold((0.0, 0.0), |s, p| add(s, *p, 1.0 / k));
            let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
            for p in &on {
                let e = sub(*p, m);
                (xx, xy, yy) = (xx + e.0 * e.0, xy + e.0 * e.1, yy + e.1 * e.1);
            }
            let t = 0.5 * (2.0 * xy).atan2(xx - yy);
            Some((m, (t.cos(), t.sin())))
        })
        .collect();
    for i in 0..n {
        let (Some((p, u)), Some((q, w))) = (sides[(i + n - 1) % n], sides[i]) else { continue };
        let k = u.0 * w.1 - u.1 * w.0;
        if k.abs() < 0.2 {
            continue;
        }
        let e = sub(q, p);
        let x = add(p, u, (e.0 * w.1 - e.1 * w.0) / k);
        let near = dist(c[i], c[(i + 1) % n]).min(dist(c[i], c[(i + n - 1) % n]));
        if dist(x, c[i]) < 0.25 * near {
            c[i] = x;
        }
    }
}

fn turned(v: &mut [P], about: P, a: f32) {
    let (s, c) = a.sin_cos();
    for p in v {
        let d = sub(*p, about);
        *p = (about.0 + d.0 * c - d.1 * s, about.1 + d.0 * s + d.1 * c);
    }
}

/// The turn that brings a direction exactly level or upright, if it is nearly so.
fn to_level(d: P, within: f32) -> f32 {
    let t = d.1.atan2(d.0);
    let e = (t / FRAC_PI_2).round() * FRAC_PI_2 - t;
    if e.abs() < within { e } else { 0.0 }
}

/// Make a nearly regular polygon what it was meant to be: right angles, equal and parallel sides.
fn regular(p: &mut Vec<P>) {
    p.pop();
    let n = p.len();
    let c = p.iter().fold((0.0, 0.0), |s, q| add(s, *q, 1.0 / n as f32));
    // Rest it on its most level side.
    let turn = (0..n).map(|i| to_level(sub(p[(i + 1) % n], p[i]), 0.13)).filter(|t| *t != 0.0).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.0);
    turned(p, c, turn);
    match n {
        3 => triangle(p),
        4 => quad(p),
        _ => {
            let side = |i: usize| dist(p[i], p[(i + 1) % n]);
            let l = (0..n).map(side).sum::<f32>() / n as f32;
            let r = p.iter().map(|q| dist(*q, c)).sum::<f32>() / n as f32;
            if (0..n).all(|i| (side(i) / l - 1.0).abs() < 0.22) && p.iter().all(|q| (dist(*q, c) / r - 1.0).abs() < 0.14) {
                let way = if (0..n).map(|i| p[i].0 * p[(i + 1) % n].1 - p[(i + 1) % n].0 * p[i].1).sum::<f32>() > 0.0 { 1.0 } else { -1.0 };
                let step = way * TAU / n as f32;
                // Average the direction of the corners, each turned back to the first.
                let (s, k) = (0..n).map(|i| sub(p[i], c)).enumerate().map(|(i, d)| (d.1.atan2(d.0) - step * i as f32).sin_cos()).fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
                let t = s.atan2(k);
                *p = (0..n).map(|i| (t + step * i as f32).sin_cos()).map(|(s, k)| (c.0 + r * k, c.1 + r * s)).collect();
                let e = (0..n).map(|i| to_level(sub(p[(i + 1) % n], p[i]), 0.16)).filter(|t| *t != 0.0).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.0);
                turned(p, c, e);
            }
        }
    }
    p.push(p[0]);
    settle(p);
}

fn triangle(p: &mut [P]) {
    // Lay it on the side that is level, or else on the longest.
    let flat = |i: usize| { let d = sub(p[(i + 1) % 3], p[i]); d.1.abs() < 0.01 * d.0.abs() };
    let i = (0..3).find(|i| flat(*i)).or_else(|| (0..3).max_by(|i, j| dist(p[*i], p[(i + 1) % 3]).total_cmp(&dist(p[*j], p[(j + 1) % 3])))).unwrap_or(0);
    let (a, b, top) = (p[i], p[(i + 1) % 3], p[(i + 2) % 3]);
    let l = dist(a, b).max(1e-3);
    let u = ((b.0 - a.0) / l, (b.1 - a.1) / l);
    let n = (-u.1, u.0);
    let e = sub(top, a);
    let (mut x, mut h) = (dot(e, u), dot(e, n));
    let lean = |d: f32| (d / h.abs().max(1e-3)).abs() < 0.12;
    if lean(x) {
        x = 0.0;
    } else if lean(x - l) {
        x = l;
    } else if (x / l - 0.5).abs() < 0.065 {
        x = l / 2.0;
        if (h.abs() / l - 0.866).abs() < 0.075 {
            h = 0.866_025_4 * l * h.signum();
        } else if (h.abs() / l - 0.5).abs() < 0.045 {
            h = 0.5 * l * h.signum();
        }
    } else if x > 0.0 && x < l && (between(sub(a, top), sub(b, top)) - FRAC_PI_2).abs() < 0.09 {
        h = (x * (l - x)).sqrt() * h.signum();
    }
    if (h.abs() / l - 1.0).abs() < 0.06 && (x == 0.0 || x == l) {
        h = l * h.signum();
    }
    p[(i + 2) % 3] = add(add(a, u, x), n, h);
}

fn quad(p: &mut [P]) {
    let ang = |i: usize| between(sub(p[(i + 3) % 4], p[i]), sub(p[(i + 1) % 4], p[i]));
    let side = |i: usize| sub(p[(i + 1) % 4], p[i]);
    let len = |d: P| d.0.hypot(d.1);
    let c = p.iter().fold((0.0, 0.0), |s, q| add(s, *q, 0.25));
    // Opposite sides, both the same way round.
    let (s0, s1) = ((side(0), side(2)), (side(1), side(3)));
    let par = |s: (P, P)| PI - between(s.0, s.1);
    if (0..4).all(|i| (ang(i) - FRAC_PI_2).abs() < 0.24) {
        let (w, h) = ((len(s0.0) + len(s0.1)) / 2.0, (len(s1.0) + len(s1.1)) / 2.0);
        let (w, h) = if (w / h - 1.0).abs() < 0.11 { ((w + h) / 2.0, (w + h) / 2.0) } else { (w, h) };
        let u = sub(s0.0, s0.1);
        let t = u.1.atan2(u.0) + to_level(u, 0.14);
        let u = (t.cos(), t.sin());
        let way = (u.0 * s1.0.1 - u.1 * s1.0.0).signum();
        let v = (-u.1 * way, u.0 * way);
        for (i, (x, y)) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].into_iter().enumerate() {
            p[i] = add(add(c, u, x * w), v, y * h);
        }
    } else if par(s0) < 0.17 && par(s1) < 0.17 {
        let (mut u, mut v) = (sub(s0.0, s0.1), sub(s1.0, s1.1));
        (u, v) = ((u.0 / 2.0, u.1 / 2.0), (v.0 / 2.0, v.1 / 2.0));
        let (a, b) = (len(u), len(v));
        if (a / b - 1.0).abs() < 0.12 {
            let m = (a + b) / 2.0;
            (u, v) = ((u.0 * m / a, u.1 * m / a), (v.0 * m / b, v.1 * m / b));
        }
        for (i, (x, y)) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].into_iter().enumerate() {
            p[i] = add(add(c, u, x), v, y);
        }
    } else {
        // One pair of parallel sides.
        for (i, s) in [(0, s0), (1, s1)] {
            if par(s) < 0.13 {
                let u = sub(s.0, s.1);
                let k = len(u);
                let u = (u.0 / k, u.1 / k);
                for j in [i, i + 2] {
                    let (a, b) = (p[j], p[(j + 1) % 4]);
                    let (m, h) = (mid(a, b), dist(a, b) / 2.0 * dot(sub(b, a), u).signum());
                    (p[j], p[(j + 1) % 4]) = (add(m, u, -h), add(m, u, h));
                }
                break;
            }
        }
    }
}

/// Sides that are nearly level or upright become exactly so.
fn settle(v: &mut [P]) {
    let n = v.len();
    let ring = n > 3 && v[0] == v[n - 1];
    for i in 0..n - 1 {
        let (a, b) = (v[i], v[i + 1]);
        let (dx, dy) = ((b.0 - a.0).abs(), (b.1 - a.1).abs());
        if dy < 0.07 * dx {
            let m = (a.1 + b.1) / 2.0;
            (v[i].1, v[i + 1].1) = (m, m);
        } else if dx < 0.07 * dy {
            let m = (a.0 + b.0) / 2.0;
            (v[i].0, v[i + 1].0) = (m, m);
        }
        if ring {
            if i == 0 { v[n - 1] = v[0] } else if i == n - 2 { v[0] = v[n - 1] }
        }
    }
}

// ---------------------------------------------------------------- arcs and parabolas

/// Part of a circle through three points.
pub fn arc(a: P, m: P, b: P) -> Option<Vec<P>> {
    let (p, q) = (sub(m, a), sub(b, a));
    let d = 2.0 * (p.0 * q.1 - p.1 * q.0);
    if d.abs() < 1e-3 * dist(a, b).max(1.0) {
        return None;
    }
    let (pp, qq) = (dot(p, p), dot(q, q));
    let o = ((q.1 * pp - p.1 * qq) / d, (p.0 * qq - q.0 * pp) / d);
    let c = (a.0 + o.0, a.1 + o.1);
    let r = o.0.hypot(o.1);
    let t = |x: P| (x.1 - c.1).atan2(x.0 - c.0);
    let (t0, tm, t1) = (t(a), t(m), t(b));
    let up = (t1 - t0).rem_euclid(TAU);
    let sweep = if (tm - t0).rem_euclid(TAU) <= up { up } else { up - TAU };
    Some((0..=CURVE).map(|i| (t0 + sweep * i as f32 / CURVE as f32).sin_cos()).map(|(s, k)| (c.0 + r * k, c.1 + r * s)).collect())
}

/// Part of an upright or sideways parabola through three points.
pub fn parabola(a: P, m: P, b: P, sideways: bool) -> Option<Vec<P>> {
    let f = |p: P| if sideways { (p.1, p.0) } else { p };
    let (a, m, b) = (f(a), f(m), f(b));
    let (x, y, z) = ((m.0 - b.0) * (a.0 - b.0), (a.0 - m.0) * (b.0 - m.0), (m.0 - a.0) * (b.0 - a.0));
    if x.abs().min(y.abs()).min(z.abs()) < 1.0 || (m.0 - a.0) * (b.0 - m.0) <= 0.0 {
        return None;
    }
    let at = |t: f32| a.1 * (t - m.0) * (t - b.0) / ((a.0 - m.0) * (a.0 - b.0)) + m.1 * (t - a.0) * (t - b.0) / ((m.0 - a.0) * (m.0 - b.0)) + b.1 * (t - a.0) * (t - m.0) / ((b.0 - a.0) * (b.0 - m.0));
    Some((0..=CURVE).map(|i| a.0 + (b.0 - a.0) * i as f32 / CURVE as f32).map(|t| f((t, at(t)))).collect())
}

/// Least squares `y = p x² + q x + r`.
fn fit_square(v: &[P]) -> Option<[f32; 3]> {
    let n = v.len() as f64;
    let mx = v.iter().map(|p| p.0 as f64).sum::<f64>() / n;
    let mut s = [0.0f64; 5];
    let mut t = [0.0f64; 3];
    for p in v {
        let (x, y) = (p.0 as f64 - mx, p.1 as f64);
        let mut k = 1.0;
        for (i, s) in s.iter_mut().enumerate() {
            *s += k;
            if i < 3 {
                t[i] += k * y;
            }
            k *= x;
        }
    }
    let det = |m: [[f64; 3]; 3]| m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let m = [[s[0], s[1], s[2]], [s[1], s[2], s[3]], [s[2], s[3], s[4]]];
    let d = det(m);
    if d.abs() < 1e-6 {
        return None;
    }
    let mut o = [0.0f64; 3];
    for (i, o) in o.iter_mut().enumerate() {
        let mut k = m;
        for j in 0..3 {
            k[j][i] = t[j];
        }
        *o = det(k) / d;
    }
    let [r, q, p] = o;
    Some([p as f32, (q - 2.0 * p * mx) as f32, (p * mx * mx - q * mx + r) as f32])
}

fn curve(v: &[P], diag: f32) -> Option<Vec<P>> {
    let n = v.len() - 1;
    let mut best: Option<(f32, Vec<P>)> = None;
    let mut offer = |c: Option<Vec<P>>| {
        if let Some(c) = c {
            let (mean, max) = miss(v, &c);
            if mean < 0.02 * diag && max < 0.055 * diag && best.as_ref().is_none_or(|b| mean < b.0) {
                best = Some((mean, c));
            }
        }
    };
    // The circle all points agree on: x² + y² = 2 c·p + k, solved about the mean.
    let c = v.iter().fold((0.0, 0.0), |s, p| add(s, *p, 1.0 / v.len() as f32));
    let (mut xx, mut xy, mut yy, mut xz, mut yz) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for p in v {
        let d = sub(*p, c);
        let z = dot(d, d);
        (xx, xy, yy, xz, yz) = (xx + d.0 * d.0, xy + d.0 * d.1, yy + d.1 * d.1, xz + d.0 * z, yz + d.1 * z);
    }
    let det = 2.0 * (xx * yy - xy * xy);
    if det.abs() > 1e-3 {
        let o = ((xz * yy - yz * xy) / det, (yz * xx - xz * xy) / det);
        let r = (dot(o, o) + (xx + yy) / v.len() as f32).sqrt();
        let o = add(c, o, 1.0);
        let on = |p: P| add(o, sub(p, o), r / dist(p, o).max(1e-3));
        offer(arc(on(v[0]), on(v[n / 2]), on(v[n])));
    }
    for sideways in [false, true] {
        let f = |p: P| if sideways { (p.1, p.0) } else { p };
        let w: Vec<P> = v.iter().map(|p| f(*p)).collect();
        // It must run one way along its axis.
        let run = w[n].0 - w[0].0;
        if run.abs() < 0.15 * diag || w.windows(9).any(|s| (s[8].0 - s[0].0) * run < 0.0) {
            continue;
        }
        if let Some([p, q, r]) = fit_square(&w) {
            let at = |x: f32| f((x, (p * x + q) * x + r));
            offer(parabola(at(w[0].0), at((w[0].0 + w[n].0) / 2.0), at(w[n].0), sideways));
        }
    }
    let c = best?.1;
    // A bend one can hardly see is a line gone wrong; leave that to the writer.
    (miss(&c, &[c[0], c[c.len() - 1]]).1 > 0.05 * diag).then_some(c)
}

// ---------------------------------------------------------------- finding what is there

/// What a line may hold on to.
#[derive(Default)]
pub struct Magnets {
    pub points: Vec<P>,
    pub sides: Vec<[P; 2]>,
}

impl Magnets {
    pub fn of<'a>(items: impl Iterator<Item = &'a Arc<Item>>, near: &Rect) -> Self {
        let mut m = Self::default();
        for i in items {
            let Kind::Stroke(s) = &i.kind else { continue };
            if s.brush != Brush::Shape || s.pts.len() < 2 || !i.bbox().hits(near) {
                continue;
            }
            let v: Vec<P> = s.pts.iter().map(|p| (p.x, p.y)).collect();
            match form(&v) {
                Form::Round { c, .. } => m.points.push(c),
                Form::Arc | Form::Parabola(_) => m.points.extend([v[0], v[v.len() - 1]]),
                _ => m.points.extend(&v),
            }
            m.sides.extend(v.windows(2).map(|w| [w[0], w[1]]));
        }
        m
    }

    /// Where a point belongs: a corner, the middle of a side, or on a side.
    pub fn pull(&self, p: P, reach: f32) -> Option<P> {
        let near = |v: &mut dyn Iterator<Item = P>, r: f32| v.filter(|q| dist(*q, p) < r).min_by(|a, b| dist(*a, p).total_cmp(&dist(*b, p)));
        near(&mut self.points.iter().copied(), reach)
            .or_else(|| near(&mut self.sides.iter().filter(|s| dist(s[0], s[1]) > 3.0 * reach).map(|s| mid(s[0], s[1])), 0.6 * reach))
            .or_else(|| near(&mut self.sides.iter().map(|s| foot(p, *s)), 0.6 * reach))
    }

    /// Is this point on a side, and which way does the side run?
    fn along(&self, p: P) -> impl Iterator<Item = P> {
        self.sides.iter().filter(move |s| dist(s[0], s[1]) > 6.0 && seg_dist2(p, s[0], s[1]) < 0.05).map(|s| sub(s[1], s[0]))
    }

    /// Settle a new line among the figures: ends on corners and sides, level, upright, or at right
    /// angles to what it touches.
    pub fn line(&self, l: [P; 2], reach: f32) -> [P; 2] {
        let len = dist(l[0], l[1]);
        let r = reach.min(0.25 * len);
        let got = [self.pull(l[0], r), self.pull(l[1], r)];
        let turn = |from: P, to: P| {
            let d = sub(to, from);
            let t = d.1.atan2(d.0);
            let sides = self.along(from).flat_map(|s| { let a = s.1.atan2(s.0); [a, a + FRAC_PI_2] });
            let mut best = (0.075, t);
            for (q, step) in std::iter::once((0.0, FRAC_PI_4)).chain(sides.map(|a| (a, PI))) {
                let n = q + ((t - q) / step).round() * step;
                if (n - t).abs() < best.0 {
                    best = ((n - t).abs(), n);
                }
            }
            let k = d.0.hypot(d.1);
            add(from, (best.1.cos(), best.1.sin()), k)
        };
        match got {
            [Some(a), Some(b)] if dist(a, b) > 0.5 * len => {
                // From a corner to the side across: a height, if it is close to one.
                for (p, q, back) in [(a, b, false), (b, a, true)] {
                    if self.points.iter().any(|c| dist(*c, q) < 0.05) {
                        continue;
                    }
                    let f = self.sides.iter().filter(|s| seg_dist2(q, s[0], s[1]) < 0.05 && dist(s[0], s[1]) > 6.0).map(|s| foot(p, *s)).find(|f| dist(*f, p) > 1.0 && between(sub(*f, p), sub(q, p)) < 0.075);
                    if let Some(f) = f {
                        return if back { [f, p] } else { [p, f] };
                    }
                }
                [a, b]
            }
            [Some(a), None] => [a, turn(a, l[1])],
            [None, Some(b)] => [turn(b, l[0]), b],
            _ => {
                let m = mid(l[0], l[1]);
                let b = turn(m, l[1]);
                [add(m, sub(b, m), -1.0), b]
            }
        }
    }
}

/// The nearest point of a side.
fn foot(p: P, s: [P; 2]) -> P {
    let d = sub(s[1], s[0]);
    add(s[0], d, (dot(sub(p, s[0]), d) / dot(d, d).max(1e-6)).clamp(0.0, 1.0))
}

// ---------------------------------------------------------------- reshaping

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Form {
    /// Centre, and two half axes.
    Round { c: P, u: P, v: P },
    Arc,
    /// Whether it lies on its side.
    Parabola(bool),
    Corners { ring: bool },
    Other,
}

pub fn form(v: &[P]) -> Form {
    let n = v.len();
    if n < 2 {
        return Form::Other;
    }
    let ring = n > 3 && dist(v[0], v[n - 1]) < 0.05;
    if n <= 14 {
        return Form::Corners { ring };
    }
    let size = box_of(v);
    let ok = 0.01 * size.w().hypot(size.h()) + 0.05;
    if ring && (n - 1) % 4 == 0 {
        let q = (n - 1) / 4;
        let c = mid(v[0], v[2 * q]);
        let (u, w) = (sub(v[0], c), sub(v[q], c));
        let even = v.iter().enumerate().all(|(i, p)| {
            let (s, k) = (i as f32 / (n - 1) as f32 * TAU).sin_cos();
            dist(add(add(c, u, k), w, s), *p) < ok
        });
        if even {
            return Form::Round { c, u, v: w };
        }
    } else if n == CURVE + 1 {
        let same = |c: Option<Vec<P>>| c.is_some_and(|c| c.iter().zip(v).all(|(a, b)| dist(*a, *b) < ok));
        let (a, m, b) = (v[0], v[CURVE / 2], v[CURVE]);
        if same(arc(a, m, b)) {
            return Form::Arc;
        }
        if let Some(s) = [false, true].into_iter().find(|s| same(parabola(a, m, b, *s))) {
            return Form::Parabola(s);
        }
    }
    Form::Other
}

pub fn path(s: &Stroke) -> Vec<P> {
    s.pts.iter().map(|p| (p.x, p.y)).collect()
}

/// Points by which a figure can be reshaped.
pub fn knobs(v: &[P]) -> Vec<P> {
    match form(v) {
        Form::Round { c, u, v } => vec![add(c, u, 1.0), add(c, v, 1.0), add(c, u, -1.0), add(c, v, -1.0)],
        Form::Arc | Form::Parabola(_) => vec![v[0], v[CURVE / 2], v[CURVE]],
        Form::Corners { ring } => v[..v.len() - ring as usize].to_vec(),
        Form::Other => vec![],
    }
}

/// The figure after knob `k` was dragged to `to`. Rectangles stay rectangles.
pub fn reshape(v: &[P], k: usize, to: P) -> Vec<P> {
    match form(v) {
        Form::Round { c, u, v } => {
            let (a, other) = if k % 2 == 0 { (u, v) } else { (v, u) };
            let l = a.0.hypot(a.1).max(1e-3);
            let way = if k > 1 { -1.0 } else { 1.0 };
            let mut r = (dot(sub(to, c), a) / l * way).abs().max(2.0);
            // Close to a circle it is one.
            let o = other.0.hypot(other.1);
            if (r / o - 1.0).abs() < 0.04 {
                r = o;
            }
            let a = (a.0 * r / l, a.1 * r / l);
            if k % 2 == 0 { oval(c, a, v) } else { oval(c, u, a) }
        }
        Form::Arc | Form::Parabola(_) => {
            let mut q = [v[0], v[CURVE / 2], v[CURVE]];
            q[k.min(2)] = to;
            let c = if let Form::Parabola(s) = form(v) { parabola(q[0], q[1], q[2], s) } else { arc(q[0], q[1], q[2]) };
            c.unwrap_or_else(|| v.to_vec())
        }
        Form::Corners { ring } => {
            let mut o = v.to_vec();
            let n = v.len() - ring as usize;
            let square = ring && n == 4 && (0..4).all(|i| (between(sub(v[(i + 3) % 4], v[i]), sub(v[(i + 1) % 4], v[i])) - FRAC_PI_2).abs() < 0.01);
            if square {
                let (far, a, b) = (v[(k + 2) % 4], (k + 1) % 4, (k + 3) % 4);
                let (da, db) = (sub(v[a], far), sub(v[b], far));
                let d = sub(to, far);
                let unit = |x: P| (x.0 / x.0.hypot(x.1).max(1e-3), x.1 / x.0.hypot(x.1).max(1e-3));
                let (ua, ub) = (unit(da), unit(db));
                let (mut x, mut y) = (dot(d, ua), dot(d, ub));
                (x, y) = (if x.abs() < 2.0 { 2.0 } else { x }, if y.abs() < 2.0 { 2.0 } else { y });
                if (x.abs() / y.abs() - 1.0).abs() < 0.04 {
                    y = x.abs() * y.signum();
                }
                o[a] = add(far, ua, x);
                o[b] = add(far, ub, y);
                o[k] = add(o[a], ub, y);
            } else if k < n {
                o[k] = to;
            }
            if ring {
                o[n] = o[0];
            }
            o
        }
        Form::Other => v.to_vec(),
    }
}

/// While the pen still rests on a fresh figure: a line follows with its end, the rest grows from its middle.
pub fn stretch(v: &[P], from: P, to: P) -> Vec<P> {
    if v.len() == 2 {
        let e = add(v[1], sub(to, from), 1.0);
        return vec![v[0], level_from(v[0], e).unwrap_or(e)];
    }
    let b = box_of(v);
    let ring = dist(v[0], v[v.len() - 1]) < 0.05;
    let c = if ring { ((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0) } else { v[0] };
    let k = (dist(to, c) / dist(from, c).max(4.0)).clamp(0.1, 20.0);
    v.iter().map(|p| add(c, sub(*p, c), k)).collect()
}

/// `to`, moved so that the line from `from` runs at a multiple of 15° if it nearly does.
pub fn level_from(from: P, to: P) -> Option<P> {
    let d = sub(to, from);
    let (t, step) = (d.1.atan2(d.0), PI / 12.0);
    let q = (t / step).round() * step;
    ((t - q).abs() < 0.03).then(|| add(from, (q.cos(), q.sin()), d.0.hypot(d.1)))
}

/// Inner angle at corner `i` in degrees, for figures with few corners.
pub fn angles(v: &[P]) -> Vec<(P, P, f32)> {
    let Form::Corners { ring } = form(v) else { return vec![] };
    let n = v.len() - ring as usize;
    if n < 3 {
        return vec![];
    }
    (0..n)
        .filter(|i| ring || (1..n - 1).contains(i))
        .map(|i| {
            let (a, q, b) = (v[(i + n - 1) % n], v[i], v[(i + 1) % n]);
            let (u, w) = (sub(a, q), sub(b, q));
            let (lu, lw) = (u.0.hypot(u.1).max(1e-3), w.0.hypot(w.1).max(1e-3));
            let m = (u.0 / lu + w.0 / lw, u.1 / lu + w.1 / lw);
            let l = m.0.hypot(m.1).max(1e-3);
            (q, (m.0 / l, m.1 / l), between(u, w).to_degrees())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(v: &[P], amp: f32) -> Vec<Pt> {
        let mut o: Vec<Pt> = vec![];
        for w in v.windows(2) {
            let n = (dist(w[0], w[1]) / 3.0).ceil().max(1.0) as usize;
            for k in 0..n {
                let p = add(w[0], sub(w[1], w[0]), k as f32 / n as f32);
                // A slow tremble, like a hand's.
                let i = o.len() as f32;
                o.push(Pt { x: p.0 + amp * (i * 0.31).sin(), y: p.1 + amp * (i * 0.23 + 1.0).cos(), p: 0.5, t: 0 });
            }
        }
        let e = v[v.len() - 1];
        o.push(Pt { x: e.0, y: e.1, p: 0.5, t: 0 });
        o
    }
    fn curve_of(f: impl Fn(f32) -> P) -> Vec<P> {
        (0..=60).map(|i| f(i as f32 / 60.0)).collect()
    }
    fn deg(v: &[P]) -> Vec<f32> {
        angles(v).iter().map(|a| a.2).collect()
    }

    #[test]
    fn lines_and_polygons_become_exact() {
        for amp in [0.0, 0.8, 1.4] {
            assert_eq!(clean(&draw(&[(0.0, 0.0), (150.0, 5.0)], amp), 16.0).map(|v| v.len()), Some(2));
            let t = clean(&draw(&[(0.0, 100.0), (3.0, 0.0), (120.0, 98.0), (4.0, 103.0)], amp), 16.0).unwrap();
            assert_eq!(t.len(), 4);
            assert!(deg(&t).iter().any(|a| (a - 90.0).abs() < 0.1), "{:?}", deg(&t));
            let e = clean(&draw(&[(0.0, 100.0), (59.0, 0.0), (117.0, 98.0), (3.0, 101.0)], amp), 16.0).unwrap();
            assert!(deg(&e).iter().all(|a| (a - 60.0).abs() < 0.2), "{:?}", deg(&e));
            let r = clean(&draw(&[(0.0, 0.0), (160.0, 6.0), (157.0, 74.0), (-2.0, 70.0), (1.0, 3.0)], amp), 16.0).unwrap();
            assert!(r.len() == 5 && deg(&r).iter().all(|a| (a - 90.0).abs() < 0.1), "{:?}", deg(&r));
            assert!(r.windows(2).all(|w| w[0].0 == w[1].0 || w[0].1 == w[1].1), "{r:?}");
            // Leaning on purpose stays leaning, with right angles.
            let d = clean(&draw(&[(60.0, 0.0), (120.0, 58.0), (62.0, 119.0), (0.0, 61.0), (59.0, 2.0)], amp), 16.0).unwrap();
            assert!(d.len() == 5 && deg(&d).iter().all(|a| (a - 90.0).abs() < 0.1), "{:?}", deg(&d));
            let p = clean(&draw(&[(40.0, 0.0), (180.0, 2.0), (142.0, 70.0), (0.0, 69.0), (39.0, 2.0)], amp), 16.0).unwrap();
            let a = deg(&p);
            assert!(p.len() == 5 && (a[0] - a[2]).abs() < 0.5 && (a[1] - a[3]).abs() < 0.5, "{a:?}");
            let six: Vec<P> = (0..=6).map(|i| (i as f32 / 6.0 * TAU).sin_cos()).map(|(s, c)| (100.0 + 60.0 * c, 100.0 + 58.0 * s)).collect();
            let h = clean(&draw(&six, amp), 16.0).unwrap();
            assert!(h.len() == 7 && deg(&h).iter().all(|a| (a - 120.0).abs() < 0.5), "{amp} {:?}", deg(&h));
        }
    }

    #[test]
    fn round_things_stay_round() {
        for amp in [0.0, 0.8, 1.5] {
            let c = clean(&draw(&curve_of(|t| (50.0 * (t * 6.4).cos(), 47.0 * (t * 6.4).sin())), amp), 16.0).unwrap();
            let Form::Round { u, v, .. } = form(&c) else { panic!("{amp} {}", c.len()) };
            assert!((u.0.hypot(u.1) - v.0.hypot(v.1)).abs() < 0.01);
            let lean = clean(&draw(&curve_of(|t| { let (s, c) = (t * 6.2).sin_cos(); (80.0 * c - 20.0 * s, 50.0 * c + 28.0 * s) }), amp), 16.0).unwrap();
            assert!(matches!(form(&lean), Form::Round { .. }));
            // A parabola, an arc and a wave have no corners.
            let p = clean(&draw(&curve_of(|t| ((t - 0.5) * 160.0, (t - 0.5).powi(2) * 720.0)), amp), 16.0).unwrap();
            assert!(matches!(form(&p), Form::Parabola(false)), "{amp}");
            let a = clean(&draw(&curve_of(|t| (70.0 * (t * 2.8).cos(), 70.0 * (t * 2.8).sin())), amp), 16.0).unwrap();
            // With a very shaky hand the two can hardly be told apart.
            assert!(form(&a) == Form::Arc || amp > 1.0 && matches!(form(&a), Form::Parabola(_)), "{amp} {:?} {}", form(&a), a.len());
            let w = clean(&draw(&curve_of(|t| (t * 260.0, 35.0 * (t * 12.0).sin())), amp), 16.0);
            assert!(w.is_none(), "{amp} {w:?}");
        }
    }

    #[test]
    fn root_signs_become_straight() {
        // Two that were really written, on lines 24 points apart.
        let k = |v: &[P]| -> Vec<P> { v.iter().map(|p| (p.0 / 1.7, p.1 / 1.7)).collect() };
        let one = k(&[(43.0, 127.0), (50.0, 139.0), (56.0, 154.0), (55.0, 130.0), (55.0, 111.0), (78.0, 109.0), (100.0, 104.0), (125.0, 107.0), (150.0, 111.0), (178.0, 115.0), (187.0, 112.0)]);
        let two = k(&[(310.0, 94.0), (314.0, 94.0), (327.0, 114.0), (333.0, 98.0), (338.0, 74.0), (360.0, 75.0), (385.0, 78.0), (420.0, 79.0), (433.0, 79.0), (441.0, 77.0)]);
        for (v, w) in [(&one, 82.0), (&two, 70.0)] {
            for amp in [0.0, 0.7] {
                let r = clean(&draw(v, amp), 14.4).unwrap();
                assert!(r.len() == 4 && r[2].1 == r[3].1 && r[2].0 >= r[1].0 && r[3].0 - r[2].0 > w - 10.0, "{amp} {r:?}");
            }
        }
        // The tick and the bar as two strokes.
        let t = tick(&spaced(&draw(&one[..5], 0.4))).unwrap();
        assert_eq!(root(t, &spaced(&draw(&one[4..], 0.4))).map(|r| r.len()), Some(4));
        assert!(tick(&spaced(&draw(&[(0.0, 0.0), (10.0, 24.0)], 0.4))).is_none());
    }

    #[test]
    fn a_line_drawn_twice_is_a_line() {
        let f = crate::text::formula("\\frac{x+1}{2}").unwrap();
        let p = vello_cpu::kurbo::Affine::scale(26.0) * &f.path;
        let bar = crate::hwr::sample::trace(&p, 1.2).into_iter().find(|i| crate::assist::path_box(i).w() > 40.0).unwrap();
        let Kind::Stroke(s) = &bar.kind else { panic!() };
        assert_eq!(clean(&s.pts, 16.0).map(|v| v.len()), Some(2), "{:?}", even(&s.pts, 120));
        assert_eq!(clean(&draw(&[(0.0, 0.0), (90.0, 1.0), (4.0, 2.0)], 0.4), 16.0).map(|v| v.len()), Some(2));
    }

    #[test]
    fn angles_keep_their_corners() {
        let v = clean(&draw(&[(0.0, 0.0), (4.0, 100.0), (120.0, 102.0)], 0.8), 16.0).unwrap();
        assert_eq!(v.len(), 3);
        assert!((deg(&v)[0] - 90.0).abs() < 0.1);
        for amp in [0.0, 0.8, 1.4] {
            for top in [40.0, 70.0, 130.0] {
                let v = clean(&draw(&[(0.0, 0.0), (80.0, top), (160.0, 0.0)], amp), 16.0).unwrap();
                assert_eq!(v.len(), 3, "{amp} {top}");
            }
        }
    }

    #[test]
    fn writing_is_left_alone() {
        for font in ["Mali", "Sriracha", "Itim"] {
            for i in crate::hwr::sample::pen("0123456789+-=xyabcOl กขคงดตนมรวสอ", font, 0.0, 0.0, 34.0) {
                let Kind::Stroke(s) = &i.kind else { continue };
                assert!(clean(&s.pts, 20.0).is_none(), "{font} {:?}", i.bbox());
            }
        }
    }

    #[test]
    fn lines_find_corners_middles_and_heights() {
        let t: Vec<P> = vec![(0.0, 100.0), (60.0, 0.0), (150.0, 100.0), (0.0, 100.0)];
        let m = Magnets { points: t.clone(), sides: t.windows(2).map(|w| [w[0], w[1]]).collect() };
        // From the top straight down: the height.
        let h = m.line([(63.0, 4.0), (64.0, 96.0)], 12.0);
        assert!(h[0] == (60.0, 0.0) && dist(h[1], (60.0, 100.0)) < 0.01, "{h:?}");
        // To the middle of the base: the median.
        let l = m.line([(58.0, 3.0), (77.0, 97.0)], 12.0);
        assert!(dist(l[1], (75.0, 100.0)) < 0.01, "{l:?}");
        // Far from everything it is merely levelled.
        let f = m.line([(300.0, 300.0), (400.0, 305.0)], 12.0);
        assert!((f[0].1 - f[1].1).abs() < 0.01);
    }

    #[test]
    fn figures_can_be_reshaped() {
        let r = vec![(0.0, 0.0), (100.0, 0.0), (100.0, 50.0), (0.0, 50.0), (0.0, 0.0)];
        let o = reshape(&r, 2, (140.0, 90.0));
        assert_eq!(o, vec![(0.0, 0.0), (140.0, 0.0), (140.0, 90.0), (0.0, 90.0), (0.0, 0.0)]);
        let o = reshape(&r, 0, (-20.0, -10.0));
        assert!(o[0] == o[4] && dist(o[0], (-20.0, -10.0)) < 0.01 && o[2] == (100.0, 50.0));
        let c = oval((0.0, 0.0), (40.0, 0.0), (0.0, 40.0));
        let Form::Round { u, v, .. } = form(&reshape(&c, 0, (70.0, 9.0))) else { panic!() };
        assert!((u.0 - 70.0).abs() < 0.1 && (v.1 - 40.0).abs() < 0.1);
        let p = parabola((-50.0, 100.0), (0.0, 0.0), (50.0, 100.0), false).unwrap();
        let q = reshape(&p, 1, (0.0, 30.0));
        assert!(matches!(form(&q), Form::Parabola(false)) && dist(q[24], (0.0, 30.0)) < 0.01);
    }
}
