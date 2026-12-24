//! A ruler lying on the paper: move it, turn it, and draw along its edges.

use crate::ui::Theme;
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Shape, Stroke, Vec2, vec2};

/// Points in a centimetre.
pub const CM: f32 = 72.0 / 2.54;
/// Half its width on screen, which does not change with the zoom.
const HALF: f32 = 32.0;
const LEN: f32 = 24.0 * CM;

#[derive(Clone, Copy, Debug)]
pub struct Ruler {
    /// Middle, in document space.
    pub at: Pos2,
    pub angle: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Close,
    Turn,
    Body,
    /// Which edge: -1 above, 1 below.
    Edge(f32),
}

impl Ruler {
    fn along(&self) -> Vec2 {
        Vec2::angled(self.angle)
    }
    /// Downwards, as long as the ruler is level.
    fn across(&self) -> Vec2 {
        let u = self.along();
        vec2(-u.y, u.x)
    }
    /// Along and across, from the middle.
    pub fn local(&self, p: Pos2) -> (f32, f32) {
        let (d, u) = (p - self.at, self.along());
        (d.dot(u), d.dot(self.across()))
    }
    fn world(&self, u: f32, v: f32) -> Pos2 {
        self.at + self.along() * u + self.across() * v
    }

    pub fn hit(&self, p: Pos2, zoom: f32) -> Option<Hit> {
        let (u, v) = self.local(p);
        let px = v.abs() * zoom;
        if u.abs() > LEN / 2.0 || px > HALF + 24.0 {
            return None;
        }
        if px > HALF - 7.0 {
            return Some(Hit::Edge(v.signum()));
        }
        Some(if (u * zoom - 58.0).abs() < 18.0 {
            Hit::Close
        } else if (LEN / 2.0 - u.abs()) * zoom < 48.0 {
            Hit::Turn
        } else {
            Hit::Body
        })
    }

    /// The point on an edge level with `p`, a line of width `w` away from it.
    pub fn on_edge(&self, p: Pos2, side: f32, w: f32, zoom: f32) -> Pos2 {
        let u = self.local(p).0.clamp(-LEN / 2.0, LEN / 2.0);
        self.world(u, side * (HALF / zoom + w / 2.0))
    }

    /// Turn to face a point; settles on every fifteenth degree.
    pub fn turn_to(&mut self, p: Pos2, grab: f32) {
        let a = (p - self.at).angle() - grab;
        let step = 15f32.to_radians();
        let near = (a / step).round() * step;
        self.angle = if (a - near).abs() < 2.2f32.to_radians() { near } else { a };
    }

    /// Degrees from level, counted the way it is taught: up to the right is positive.
    pub fn degrees(&self) -> f32 {
        let d = (-self.angle.to_degrees()).rem_euclid(180.0);
        // A level ruler reads 0, never 180 or minus 0.
        if !(0.05..179.95).contains(&d) { 0.0 } else { d }
    }

    pub fn draw(&self, painter: &Painter, to_screen: impl Fn(Pos2) -> Pos2, zoom: f32, t: &Theme) {
        let h = HALF / zoom;
        let at = |u: f32, v: f32| to_screen(self.world(u, v));
        let body = if t.dark { Color32::from_rgba_unmultiplied(70, 84, 88, 225) } else { Color32::from_rgba_unmultiplied(250, 252, 252, 225) };
        let l = LEN / 2.0;
        painter.add(Shape::convex_polygon(vec![at(-l, -h), at(l, -h), at(l, h), at(-l, h)], body, Stroke::new(1.2, t.dim)));
        let upright = self.along().x < -1e-3;
        // Millimetres only where they can be told apart.
        let fine = if zoom * CM / 10.0 > 4.0 { 1 } else { 5 };
        let start = -l + CM * 0.5;
        for mm in (0..=230).step_by(fine) {
            let u = start + mm as f32 * CM / 10.0;
            let n = if mm % 10 == 0 { 13.0 } else if mm % 5 == 0 { 9.0 } else { 5.5 } / zoom;
            let s = Stroke::new(if mm % 10 == 0 { 1.4 } else { 1.0 }, if mm % 10 == 0 { t.ink } else { t.dim });
            painter.line_segment([at(u, -h), at(u, -h + n)], s);
            painter.line_segment([at(u, h), at(u, h - n)], s);
            if mm % 10 == 0 && (zoom > 0.6 || mm % 50 == 0) && (u * zoom).abs() > 84.0 {
                let g = painter.layout_no_wrap((mm / 10).to_string(), FontId::proportional(11.0), t.ink);
                let a = if upright { self.angle + std::f32::consts::PI } else { self.angle };
                let half = g.size() / 2.0;
                let turned = vec2(half.x * a.cos() - half.y * a.sin(), half.x * a.sin() + half.y * a.cos());
                painter.add(eframe::egui::epaint::TextShape::new(at(u, -9.0 / zoom) - turned, g, t.ink).with_angle(a));
            }
        }
        for s in [-1.0, 1.0] {
            painter.text(at(s * (l - 18.0 / zoom), 10.0 / zoom), Align2::CENTER_CENTER, crate::icons::ARROW_CLOCKWISE, FontId::proportional(15.0), t.accent);
        }
        painter.circle(at(0.0, 0.0), 21.0, t.card, Stroke::new(1.2, t.line));
        let d = self.degrees();
        let s = if (d - d.round()).abs() < 0.05 { format!("{d:.0}°") } else { format!("{d:.1}°") };
        painter.text(at(0.0, 0.0), Align2::CENTER_CENTER, s, FontId::proportional(13.0), t.ink);
        painter.text(at(58.0 / zoom, 0.0), Align2::CENTER_CENTER, crate::icons::X, FontId::proportional(18.0), t.dim);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn edges_are_straight_and_angles_settle() {
        let mut r = Ruler { at: pos2(100.0, 100.0), angle: 0.0 };
        assert_eq!(r.hit(pos2(100.0, 100.0), 1.0), Some(Hit::Body));
        assert_eq!(r.hit(pos2(100.0, 100.0 - HALF - 5.0), 1.0), Some(Hit::Edge(-1.0)));
        assert_eq!(r.hit(pos2(100.0, 200.0), 1.0), None);
        assert_eq!(r.hit(pos2(100.0 + LEN / 2.0 - 10.0, 100.0), 1.0), Some(Hit::Turn));
        r.turn_to(pos2(200.0, 100.0 - 101.0), 0.0);
        assert!((r.degrees() - 45.0).abs() < 1e-3, "{}", r.degrees());
        // However unsteady the hand, the line stays on the edge.
        let v: Vec<_> = (0..20).map(|i| r.on_edge(pos2(80.0 + 4.0 * i as f32, 60.0 - 4.0 * i as f32 + (i % 3) as f32), -1.0, 2.0, 1.0)).collect();
        assert!(v.iter().all(|p| (r.local(*p).1 + HALF + 1.0).abs() < 1e-2));
    }
}
