//! Small pictures drawn rather than stored.

use eframe::egui::*;

/// A sample line of a pen, thin to thick, the way it writes.
pub fn sample(p: &Painter, r: Rect, brush: crate::model::Brush, c: Color32) {
    let n = 28;
    for i in 0..n {
        let f = |i: usize| {
            let k = i as f32 / n as f32;
            let pr = (k * std::f32::consts::PI).sin();
            (pos2(r.left() + k * r.width(), r.center().y - (k * 5.4).sin() * r.height() * 0.32), crate::ink::half_width(brush, 3.6, pr) * 2.0)
        };
        let ((a, w), (b, _)) = (f(i), f(i + 1));
        p.line_segment([a, b], Stroke::new(w.max(0.8), c));
        p.circle_filled(b, w.max(0.8) / 2.0, c);
    }
}
