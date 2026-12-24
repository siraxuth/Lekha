//! Geometry of ink: smoothing, outlines, erasing, lasso and shape recognition.

use crate::model::{Brush, Item, Kind, Pt, Rect, Stroke};
use std::sync::Arc;
use vello_cpu::kurbo::BezPath;

/// Streaming smoother for incoming pen samples.
pub struct Smoother {
    amount: f32,
    last: Option<Pt>,
}

impl Smoother {
    /// `amount` 0 = raw input, 1 = strongest stabilisation.
    pub fn new(amount: f32) -> Self {
        Self { amount: amount.clamp(0.0, 1.0) * 0.85, last: None }
    }
    pub fn feed(&mut self, p: Pt) -> Pt {
        let out = match self.last {
            None => p,
            Some(l) => {
                let k = 1.0 - self.amount;
                Pt { x: l.x + (p.x - l.x) * k, y: l.y + (p.y - l.y) * k, p: l.p + (p.p - l.p) * k.max(0.35), t: p.t }
            }
        };
        self.last = Some(out);
        out
    }
}

pub fn half_width(brush: Brush, width: f32, p: f32) -> f32 {
    let k = match brush {
        Brush::Fountain => 0.45 + 1.1 * p.powf(0.8),
        Brush::Brush => 0.12 + 1.9 * p.powf(1.3),
        Brush::Pencil => 0.7 + 0.6 * p,
        Brush::Ball | Brush::Highlighter | Brush::Shape => 1.0,
    };
    width * k * 0.5
}

/// Centripetal Catmull-Rom through the samples, which cannot overshoot at sharp corners
/// however unevenly the points are spaced. `step` is the wanted spacing in points.
pub fn flatten(s: &Stroke, step: f32) -> Vec<[f32; 3]> {
    let w = |p: &Pt| half_width(s.brush, s.width, p.p);
    let pts = &s.pts;
    if s.brush == Brush::Shape || pts.len() < 3 {
        return pts.iter().map(|p| [p.x, p.y, w(p)]).collect();
    }
    let knot = |a: &Pt, b: &Pt| (b.x - a.x).hypot(b.y - a.y).sqrt().max(1e-3);
    let mut out = Vec::with_capacity(pts.len() * 2);
    out.push([pts[0].x, pts[0].y, w(&pts[0])]);
    for i in 0..pts.len() - 1 {
        let (p1, p2) = (&pts[i], &pts[i + 1]);
        let (p0, p3) = (&pts[i.saturating_sub(1)], &pts[(i + 2).min(pts.len() - 1)]);
        let (ta, tb, tc) = (knot(p0, p1), knot(p1, p2), knot(p2, p3));
        // Tangents at both ends, scaled to this segment.
        let m1 = |a: f32, b: f32, c: f32| if i == 0 { c - b } else { tb * ((b - a) / ta - (c - a) / (ta + tb) + (c - b) / tb) };
        let m2 = |b: f32, c: f32, d: f32| if i + 2 == pts.len() { c - b } else { tb * ((c - b) / tb - (d - b) / (tb + tc) + (d - c) / tc) };
        let (mx1, my1) = (m1(p0.x, p1.x, p2.x), m1(p0.y, p1.y, p2.y));
        let (mx2, my2) = (m2(p1.x, p2.x, p3.x), m2(p1.y, p2.y, p3.y));
        let n = (((p2.x - p1.x).hypot(p2.y - p1.y) / step).ceil() as usize).clamp(1, 24);
        for k in 1..=n {
            let t = k as f32 / n as f32;
            let (t2, t3) = (t * t, t * t * t);
            let h = |a: f32, ma: f32, b: f32, mb: f32| (2.0 * t3 - 3.0 * t2 + 1.0) * a + (t3 - 2.0 * t2 + t) * ma + (3.0 * t2 - 2.0 * t3) * b + (t3 - t2) * mb;
            out.push([h(p1.x, mx1, p2.x, mx2), h(p1.y, my1, p2.y, my2), w(p1) + (w(p2) - w(p1)) * t]);
        }
    }
    out
}

pub enum Geom {
    Fill(BezPath),
    Line(BezPath, f32),
}

pub fn geometry(s: &Stroke, scale: f32) -> Geom {
    let pts = flatten(s, (2.5 / scale).max(0.05));
    if matches!(s.brush, Brush::Ball | Brush::Highlighter | Brush::Shape) {
        let mut p = BezPath::new();
        for (i, q) in pts.iter().enumerate() {
            let q = (q[0] as f64, q[1] as f64);
            if i == 0 { p.move_to(q) } else { p.line_to(q) }
        }
        if let [q] = pts[..] {
            p.line_to((q[0] as f64 + 0.01, q[1] as f64));
        }
        if closed(s) {
            p.close_path();
        }
        return Geom::Line(p, s.width);
    }
    Geom::Fill(variable_outline(&pts))
}

/// A shape whose ends meet, so corners join cleanly and it can be filled.
pub fn closed(s: &Stroke) -> bool {
    s.brush == Brush::Shape && s.pts.len() > 3 && s.pts.first().zip(s.pts.last()).is_some_and(|(a, b)| a.x == b.x && a.y == b.y)
}

fn disc(path: &mut BezPath, c: [f32; 3]) {
    // Clockwise in y-down space, the same winding as the strips below, so a non-zero
    // fill never cancels where pieces overlap.
    let (x, y, r) = (c[0] as f64, c[1] as f64, c[2].max(0.05) as f64);
    let k = r * 0.5523;
    path.move_to((x + r, y));
    path.curve_to((x + r, y + k), (x + k, y + r), (x, y + r));
    path.curve_to((x - k, y + r), (x - r, y + k), (x - r, y));
    path.curve_to((x - r, y - k), (x - k, y - r), (x, y - r));
    path.curve_to((x + k, y - r), (x + r, y - k), (x + r, y));
    path.close_path();
}

fn variable_outline(pts: &[[f32; 3]]) -> BezPath {
    let mut path = BezPath::new();
    let mut p: Vec<[f32; 3]> = Vec::with_capacity(pts.len());
    for q in pts {
        if p.last().is_none_or(|l| (l[0] - q[0]).hypot(l[1] - q[1]) > 0.02) {
            p.push(*q);
        }
    }
    if p.len() < 2 {
        if let Some(q) = p.first() {
            disc(&mut path, *q);
        }
        return path;
    }
    let dir = |a: &[f32; 3], b: &[f32; 3]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy).max(1e-6);
        (dx / l, dy / l, l)
    };
    disc(&mut path, p[0]);
    let mut start = 0;
    while start + 1 < p.len() {
        // Extend the strip until it bends too sharply for its width.
        let mut end = start + 1;
        while end + 1 < p.len() {
            let (ax, ay, al) = dir(&p[end - 1], &p[end]);
            let (bx, by, bl) = dir(&p[end], &p[end + 1]);
            let turn = (ax * by - ay * bx).atan2(ax * bx + ay * by).abs();
            if turn * p[end][2] > 0.8 * al.min(bl) || turn > 0.6 {
                break;
            }
            end += 1;
        }
        let side = |i: usize, sgn: f32| {
            let a = if i > start { i - 1 } else { i };
            let b = if i < end { i + 1 } else { i };
            let (dx, dy, _) = dir(&p[a], &p[b]);
            let r = p[i][2] * sgn;
            ((p[i][0] + dy * r) as f64, (p[i][1] - dx * r) as f64)
        };
        path.move_to(side(start, 1.0));
        for i in start + 1..=end {
            path.line_to(side(i, 1.0));
        }
        for i in (start..=end).rev() {
            path.line_to(side(i, -1.0));
        }
        path.close_path();
        disc(&mut path, p[end]);
        start = end;
    }
    path
}

pub fn seg_dist2(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) };
    let (ex, ey) = (p.0 - a.0 - t * dx, p.1 - a.1 - t * dy);
    ex * ex + ey * ey
}

fn segs_cross(a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32)) -> bool {
    let o = |p: (f32, f32), q: (f32, f32), r: (f32, f32)| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    o(a, b, c) * o(a, b, d) < 0.0 && o(c, d, a) * o(c, d, b) < 0.0
}

/// Does an eraser of radius `r` swept from `a` to `b` touch the stroke?
pub fn touches(s: &Stroke, a: (f32, f32), b: (f32, f32), r: f32) -> bool {
    let rr = (r + s.width * 0.5).powi(2);
    let q = |p: &Pt| (p.x, p.y);
    if s.pts.len() == 1 {
        return seg_dist2(q(&s.pts[0]), a, b) <= rr;
    }
    s.pts.windows(2).any(|w| {
        let (c, d) = (q(&w[0]), q(&w[1]));
        seg_dist2(c, a, b) <= rr || seg_dist2(d, a, b) <= rr || seg_dist2(a, c, d) <= rr || seg_dist2(b, c, d) <= rr || segs_cross(a, b, c, d)
    })
}

/// Remove the part of the stroke under the eraser. `None` if nothing was touched.
pub fn cut(s: &Stroke, a: (f32, f32), b: (f32, f32), r: f32) -> Option<Vec<Stroke>> {
    if !touches(s, a, b, r) {
        return None;
    }
    // Long straight segments have few samples; add some so the cut is where the eraser is.
    let step = (r * 0.4).max(0.4);
    let mut dense: Vec<Pt> = Vec::with_capacity(s.pts.len());
    for w in s.pts.windows(2) {
        let n = (((w[1].x - w[0].x).hypot(w[1].y - w[0].y) / step).ceil() as usize).clamp(1, 4000);
        for k in 0..n {
            let t = k as f32 / n as f32;
            let l = |a: f32, b: f32| a + (b - a) * t;
            dense.push(Pt { x: l(w[0].x, w[1].x), y: l(w[0].y, w[1].y), p: l(w[0].p, w[1].p), t: w[0].t });
        }
    }
    dense.extend(s.pts.last());
    let rr = (r + half_width(s.brush, s.width, 0.5) * 0.5).powi(2);
    let mut out: Vec<Vec<Pt>> = vec![vec![]];
    for p in dense {
        if seg_dist2((p.x, p.y), a, b) <= rr {
            if out.last().is_some_and(|l| !l.is_empty()) {
                out.push(vec![]);
            }
        } else if let Some(l) = out.last_mut() {
            l.push(p);
        }
    }
    Some(out.into_iter().filter(|v| v.len() > 1).map(|v| Stroke { pts: thin(v, 0.15), fill: None, ..s.clone() }).collect())
}

/// Drop samples that do not change the line (Ramer-Douglas-Peucker).
pub fn thin(pts: Vec<Pt>, eps: f32) -> Vec<Pt> {
    if pts.len() < 3 {
        return pts;
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut st = vec![(0, pts.len() - 1)];
    while let Some((a, b)) = st.pop() {
        let (pa, pb) = ((pts[a].x, pts[a].y), (pts[b].x, pts[b].y));
        let mut best = (0.0, 0);
        for i in a + 1..b {
            let d = seg_dist2((pts[i].x, pts[i].y), pa, pb).sqrt();
            // Pressure matters too, or the width of a straight line would go flat.
            let t = (i - a) as f32 / (b - a) as f32;
            let dp = (pts[i].p - (pts[a].p + (pts[b].p - pts[a].p) * t)).abs();
            let e = d.max(dp * 2.0);
            if e > best.0 {
                best = (e, i);
            }
        }
        if best.0 > eps {
            keep[best.1] = true;
            st.push((a, best.1));
            st.push((best.1, b));
        }
    }
    pts.into_iter().zip(keep).filter_map(|(p, k)| k.then_some(p)).collect()
}

pub fn inside(poly: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut c = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0 {
            c = !c;
        }
        j = i;
    }
    c
}

/// Lasso test: most of the ink, or the centre of anything else, is inside.
pub fn in_lasso(it: &Item, poly: &[(f32, f32)]) -> bool {
    match &it.kind {
        Kind::Stroke(s) => {
            let n = s.pts.iter().filter(|p| inside(poly, p.x, p.y)).count();
            n * 2 > s.pts.len()
        }
        _ => {
            let b = it.bbox();
            inside(poly, (b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0)
        }
    }
}

pub fn bounds(items: &[Arc<Item>]) -> Rect {
    items.iter().fold(Rect::EMPTY, |r, i| r.union(&i.bbox()))
}

pub fn path_rect(pts: &[Pt]) -> Rect {
    let mut b = Rect::EMPTY;
    pts.iter().for_each(|p| b.add(p.x, p.y));
    b
}

/// Turn a rough drawing into a clean line, polygon or ellipse.
pub fn recognize(pts: &[Pt]) -> Option<Vec<(f32, f32)>> {
    if pts.len() < 4 {
        return None;
    }
    let mut bb = Rect::EMPTY;
    pts.iter().for_each(|p| bb.add(p.x, p.y));
    let diag = bb.w().hypot(bb.h());
    if diag < 8.0 {
        return None;
    }
    let len: f32 = pts.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum();
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let chord = (b.x - a.x).hypot(b.y - a.y);

    if chord > 0.93 * len {
        let (mut e, ang) = ((b.x, b.y), (b.y - a.y).atan2(b.x - a.x));
        // Snap nearly level or upright lines.
        let q = (ang / std::f32::consts::FRAC_PI_4).round() * std::f32::consts::FRAC_PI_4;
        if (ang - q).abs() < 0.07 {
            e = (a.x + chord * q.cos(), a.y + chord * q.sin());
        }
        return Some(vec![(a.x, a.y), e]);
    }

    let is_closed = chord < 0.22 * len;
    let flat: Vec<Pt> = pts.iter().map(|p| Pt { p: 0.5, ..*p }).collect();
    if !is_closed {
        let c = thin(flat, diag * 0.06);
        return (c.len() <= 6).then(|| c.iter().map(|p| (p.x, p.y)).collect());
    }

    let mut c: Vec<(f32, f32)> = {
        // Start from the point farthest from the centre: on a polygon that is a corner.
        let (mx, my) = ((bb.x0 + bb.x1) / 2.0, (bb.y0 + bb.y1) / 2.0);
        let far = (0..flat.len()).max_by(|&i, &j| {
            let d = |k: usize| (flat[k].x - mx).hypot(flat[k].y - my);
            d(i).total_cmp(&d(j))
        })?;
        let mut ring: Vec<Pt> = flat[far..].iter().chain(&flat[..=far]).copied().collect();
        ring = thin(ring, diag * 0.075);
        ring.iter().map(|p| (p.x, p.y)).collect()
    };
    c.pop();
    // Rounded corners give two vertices close together; merge them.
    let mut i = 0;
    while c.len() > 3 && i < c.len() {
        let j = (i + 1) % c.len();
        if (c[i].0 - c[j].0).hypot(c[i].1 - c[j].1) < 0.13 * diag {
            c[i] = ((c[i].0 + c[j].0) / 2.0, (c[i].1 + c[j].1) / 2.0);
            c.remove(j);
        } else {
            i += 1;
        }
    }

    // How far is it from an ellipse filling the same box?
    let (cx, cy, rx, ry) = ((bb.x0 + bb.x1) / 2.0, (bb.y0 + bb.y1) / 2.0, bb.w() / 2.0, bb.h() / 2.0);
    let dev = pts
        .iter()
        .map(|p| (((p.x - cx) / rx.max(0.1)).hypot((p.y - cy) / ry.max(0.1)) - 1.0).abs())
        .sum::<f32>()
        / pts.len() as f32;
    let poly_dev = {
        let n = c.len();
        let e = |p: &Pt| (0..n).map(|i| seg_dist2((p.x, p.y), c[i], c[(i + 1) % n])).fold(f32::MAX, f32::min).sqrt();
        pts.iter().map(e).sum::<f32>() / pts.len() as f32 / (diag / 2.0)
    };
    if rx > 3.0 && ry > 3.0 && dev < 0.11 && (dev < poly_dev * 1.6 || c.len() > 5) {
        let (mut rx, mut ry) = (rx, ry);
        if (rx / ry - 1.0).abs() < 0.15 {
            rx = (rx + ry) / 2.0;
            ry = rx;
        }
        let n = 72;
        let mut v: Vec<_> = (0..n)
            .map(|i| {
                let t = i as f32 / n as f32 * std::f32::consts::TAU;
                (cx + rx * t.cos(), cy + ry * t.sin())
            })
            .collect();
        v.push(v[0]);
        return Some(v);
    }
    if c.len() < 3 || c.len() > 8 {
        return None;
    }
    if c.len() == 4 {
        let ang = |i: usize| {
            let (p, q, r) = (c[(i + 3) % 4], c[i], c[(i + 1) % 4]);
            let (u, v) = ((p.0 - q.0, p.1 - q.1), (r.0 - q.0, r.1 - q.1));
            (u.0 * v.0 + u.1 * v.1) / (u.0.hypot(u.1) * v.0.hypot(v.1)).max(1e-6)
        };
        let square = (0..4).all(|i| ang(i).abs() < 0.33);
        let tilt = (c[1].1 - c[0].1).atan2(c[1].0 - c[0].0).to_degrees().rem_euclid(90.0);
        if square && !(14.0..=76.0).contains(&tilt) {
            let (mut w, mut h) = (bb.w(), bb.h());
            if (w / h - 1.0).abs() < 0.12 {
                w = (w + h) / 2.0;
                h = w;
            }
            let (x0, y0) = (cx - w / 2.0, cy - h / 2.0);
            c = vec![(x0, y0), (x0 + w, y0), (x0 + w, y0 + h), (x0, y0 + h)];
        }
    }
    c.push(c[0]);
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_do_not_overshoot() {
        // Long thinned segments next to very short ones, as at the tip of a 'V'.
        let pts = [(0.0, 40.0), (30.0, 10.0), (59.0, 0.4), (60.0, 0.0), (61.0, 0.6), (120.0, 30.0)];
        let s = Stroke { brush: Brush::Ball, color: [0; 4], width: 2.0, fill: None, dashed: false, pts: pts.iter().map(|p| Pt { x: p.0, y: p.1, p: 0.5, t: 0 }).collect(), at: 0 };
        for q in flatten(&s, 0.5) {
            assert!(q[1] > -0.2, "{q:?}");
        }
    }

    use vello_cpu::kurbo::Shape;

    fn st(brush: Brush, p: &[(f32, f32)]) -> Stroke {
        Stroke {
            brush,
            color: [0, 0, 0, 255],
            width: 2.0,
            fill: None,
            dashed: false,
            pts: p.iter().map(|q| Pt { x: q.0, y: q.1, p: 0.5, t: 0 }).collect(),
            at: 0,
        }
    }
    fn wobble(v: &[(f32, f32)], amp: f32) -> Vec<Pt> {
        let mut out = vec![];
        for w in v.windows(2) {
            for k in 0..25 {
                let t = k as f32 / 25.0;
                let j = amp * ((out.len() * 7919 % 13) as f32 / 6.5 - 1.0);
                out.push(Pt { x: w[0].0 + (w[1].0 - w[0].0) * t + j, y: w[0].1 + (w[1].1 - w[0].1) * t - j, p: 0.5, t: 0 });
            }
        }
        out
    }

    #[test]
    fn eraser_splits_a_line() {
        let s = st(Brush::Ball, &[(0.0, 0.0), (100.0, 0.0)]);
        let v = cut(&s, (50.0, -20.0), (50.0, 20.0), 5.0).unwrap();
        assert_eq!(v.len(), 2);
        assert!(v[0].pts.last().unwrap().x < 46.0 && v[1].pts[0].x > 54.0);
        assert!(cut(&s, (50.0, 30.0), (60.0, 30.0), 5.0).is_none());
    }

    #[test]
    fn fast_eraser_between_samples_still_hits() {
        let s = st(Brush::Ball, &[(0.0, 0.0), (100.0, 0.0)]);
        assert!(touches(&s, (50.0, -300.0), (50.0, 300.0), 1.0));
    }

    #[test]
    fn outline_has_no_holes_at_hairpins() {
        let s = st(Brush::Fountain, &[(0.0, 0.0), (20.0, 1.0), (40.0, 0.0), (20.0, 0.5), (0.0, 1.0), (30.0, 1.5)]);
        let Geom::Fill(p) = geometry(&s, 2.0) else { panic!() };
        for q in flatten(&s, 0.5) {
            assert_ne!(p.winding((q[0] as f64, q[1] as f64).into()), 0, "hole at {q:?}");
        }
    }

    #[test]
    fn shapes() {
        let line = recognize(&wobble(&[(0.0, 0.0), (100.0, 3.0)], 0.3)).unwrap();
        assert_eq!(line.len(), 2);
        assert!((line[1].1 - line[0].1).abs() < 0.01, "not levelled");
        let r = recognize(&wobble(&[(0.0, 0.0), (100.0, 2.0), (101.0, 60.0), (1.0, 61.0), (0.0, 2.0)], 0.6)).unwrap();
        assert_eq!(r.len(), 5, "{r:?}");
        assert_eq!(r[0].1, r[1].1);
        let t = recognize(&wobble(&[(0.0, 80.0), (50.0, 0.0), (100.0, 80.0), (2.0, 79.0)], 0.6)).unwrap();
        assert_eq!(t.len(), 4, "{t:?}");
        let circ: Vec<_> = (0..=40).map(|i| i as f32 / 40.0 * 6.2).map(|a| (50.0 + 41.0 * a.cos(), 50.0 + 39.0 * a.sin())).collect();
        assert_eq!(recognize(&wobble(&circ, 0.4)).unwrap().len(), 73);
    }

    #[test]
    fn lasso() {
        let sq = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        assert!(inside(&sq, 5.0, 5.0) && !inside(&sq, 15.0, 5.0));
    }
}
