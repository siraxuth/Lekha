//! Pictures for the tool bar, drawn rather than stored: the nib always shows the colour in use.

use crate::{app::Tool, icons as ic, ui as look};
use eframe::egui::{epaint::PathShape, *};

fn poly(p: &Painter, v: &[Pos2], c: Color32) {
    p.add(PathShape::convex_polygon(v.to_vec(), c, Stroke::NONE));
}

/// Draw `tool` into `r`. Pens stand upright and rise when chosen.
pub fn tool(p: &Painter, r: Rect, tool: Tool, c: Color32, on: bool, t: &look::Theme) {
    let p = &p.with_clip_rect(r.intersect(p.clip_rect()));
    let (x, top) = (r.center().x, r.top() + if on { 2.0 } else { 9.0 });
    let at = |dx: f32, dy: f32| pos2(x + dx, top + dy);
    let bar = |x0: f32, y0: f32, x1: f32, y1: f32, c: Color32| p.rect_filled(Rect::from_min_max(at(x0, y0), at(x1, y1)), 0.0, c);
    let rgb = Color32::from_rgb;
    let edge = if t.dark { rgb(120, 132, 138) } else { rgb(176, 188, 192) };
    let body = if t.dark { rgb(74, 84, 90) } else { rgb(250, 251, 252) };
    let shade = if t.dark { rgb(58, 66, 71) } else { rgb(222, 229, 231) };
    // An upright barrel with light from the left.
    let barrel = |w: f32, y: f32, a: Color32, b: Color32| {
        bar(-w, y, w, 80.0, a);
        bar(w * 0.35, y, w, 80.0, b);
        for s in [-w, w] {
            p.vline(at(s, 0.0).x, at(0.0, y).y..=r.bottom(), Stroke::new(1.0, edge));
        }
    };
    match tool {
        Tool::Pen => {
            barrel(8.5, 20.0, body, shade);
            poly(p, &[at(-8.5, 20.0), at(8.5, 20.0), at(4.0, 9.0), at(-4.0, 9.0)], shade);
            poly(p, &[at(-4.0, 9.0), at(4.0, 9.0), at(0.0, 0.0)], c);
            p.line_segment([at(-4.0, 9.0), at(0.0, 0.0)], Stroke::new(1.0, edge));
            p.line_segment([at(4.0, 9.0), at(0.0, 0.0)], Stroke::new(1.0, edge));
            bar(-8.5, 25.0, 8.5, 30.0, c);
        }
        Tool::Pencil => {
            barrel(8.0, 17.0, rgb(246, 190, 62), rgb(224, 160, 40));
            poly(p, &[at(-8.0, 17.0), at(8.0, 17.0), at(0.0, 0.0)], rgb(243, 215, 176));
            poly(p, &[at(-3.0, 6.4), at(3.0, 6.4), at(0.0, 0.0)], c);
        }
        Tool::Highlighter => {
            barrel(11.0, 19.0, body, shade);
            poly(p, &[at(-11.0, 19.0), at(11.0, 19.0), at(7.0, 11.0), at(-7.0, 11.0)], shade);
            poly(p, &[at(-6.0, 11.0), at(6.0, 11.0), at(6.0, 0.0), at(-6.0, 6.0)], c);
            bar(-11.0, 25.0, 11.0, 33.0, c);
        }
        Tool::Eraser => {
            p.rect_filled(Rect::from_min_max(at(-11.0, 2.0), at(11.0, 80.0)), 6.0, rgb(240, 138, 150));
            bar(-11.0, 18.0, 11.0, 80.0, body);
            bar(4.0, 18.0, 11.0, 80.0, shade);
            bar(-11.0, 18.0, 11.0, 22.0, rgb(70, 120, 200));
        }
        _ => {
            let m = r.center() + vec2(0.0, 1.0);
            let k = if on { 1.08 } else { 1.0 };
            let q = |dx: f32, dy: f32| m + vec2(dx, dy) * k;
            let (blue, red, green, gold) = (rgb(66, 133, 214), rgb(226, 92, 92), rgb(58, 166, 118), rgb(243, 178, 62));
            match tool {
                Tool::Lasso => {
                    let v: Vec<Pos2> = (0..=48).map(|i| i as f32 / 48.0 * std::f32::consts::TAU).map(|a| q(a.cos() * 16.0, a.sin() * 11.0 - 3.0)).collect();
                    p.extend(Shape::dashed_line(&v, Stroke::new(2.6, t.accent), 5.0, 3.5));
                    p.line(vec![q(-6.0, 7.0), q(-9.0, 12.0), q(-5.0, 17.0)], Stroke::new(2.6, t.accent));
                }
                Tool::Shape => {
                    p.rect_filled(Rect::from_min_max(q(-17.0, 0.0), q(-1.0, 16.0)), 2.0, blue);
                    p.circle_filled(q(9.0, 7.0), 9.0 * k, red);
                    poly(p, &[q(-10.0, -1.0), q(8.0, -1.0), q(-1.0, -17.0)], gold);
                }
                Tool::Text => {
                    p.rect_filled(Rect::from_center_size(m, vec2(38.0, 30.0) * k), 5.0, body);
                    p.rect_stroke(Rect::from_center_size(m, vec2(38.0, 30.0) * k), 5.0, Stroke::new(1.0, edge), StrokeKind::Inside);
                    p.text(m, Align2::CENTER_CENTER, "กA", FontId::new(19.0 * k, FontFamily::Name("bold".into())), t.ink);
                }
                Tool::Image => {
                    let f = Rect::from_center_size(m, vec2(38.0, 30.0) * k);
                    p.rect_filled(f, 5.0, rgb(160, 208, 240));
                    p.circle_filled(q(10.0, -7.0), 4.0, gold);
                    poly(p, &[q(-18.0, 14.0), q(6.0, 14.0), q(-7.0, -5.0)], green);
                    poly(p, &[q(-3.0, 14.0), q(18.0, 14.0), q(8.0, 1.0)], rgb(40, 136, 96));
                    p.rect_stroke(f, 5.0, Stroke::new(1.5, body), StrokeKind::Inside);
                }
                Tool::Elements => {
                    let v: Vec<Pos2> = (0..10).map(|i| (i as f32 * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2, if i % 2 == 0 { 18.0 } else { 8.5 })).map(|(a, r)| q(a.cos() * r, a.sin() * r)).collect();
                    for i in 0..5 {
                        poly(p, &[v[(2 * i + 9) % 10], v[2 * i], v[2 * i + 1], m], gold);
                    }
                    p.circle_filled(q(-3.5, -1.0), 1.6, rgb(80, 56, 16));
                    p.circle_filled(q(3.5, -1.0), 1.6, rgb(80, 56, 16));
                    p.line(vec![q(-4.0, 3.5), q(0.0, 5.5), q(4.0, 3.5)], Stroke::new(1.6, rgb(80, 56, 16)));
                }
                Tool::Tape => {
                    for (i, y) in [-9.0, 0.0, 9.0].into_iter().enumerate() {
                        p.hline(q(-17.0, y).x..=q(if i == 1 { 17.0 } else { 10.0 }, y).x, q(0.0, y).y, Stroke::new(2.0, edge));
                    }
                    p.rect_filled(Rect::from_min_max(q(-14.0, -5.0), q(17.0, 5.0)), 1.0, c);
                }
                Tool::Laser => {
                    for (r, a) in [(16.0, 40), (10.0, 80)] {
                        p.circle_filled(m, r * k, Color32::from_rgba_unmultiplied(255, 60, 50, a));
                    }
                    p.circle_filled(m, 5.0 * k, rgb(255, 64, 54));
                    p.circle_filled(m, 2.0 * k, Color32::WHITE);
                }
                _ => {
                    p.text(m, Align2::CENTER_CENTER, ic::HAND, FontId::new(32.0 * k, FontFamily::Name(if on { "fill" } else { "line" }.into())), if on { t.accent } else { t.ink });
                }
            }
        }
    }
}

/// Large button: a picture with its name below.
pub fn tile(ui: &mut Ui, size: Vec2, on: bool, name: &str, tip: &str, draw: impl FnOnce(&Painter, Rect)) -> Response {
    let t = look::theme(ui.ctx());
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let bg = if on { t.soft } else if resp.hovered() { t.accent.gamma_multiply(0.10) } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(r.shrink(1.0), 12.0, bg);
    if on || resp.has_focus() {
        ui.painter().rect_stroke(r.shrink(1.0), 12.0, Stroke::new(1.8, t.accent), StrokeKind::Inside);
    }
    draw(ui.painter(), Rect::from_min_max(r.min + vec2(4.0, 5.0), r.max - vec2(4.0, 22.0)));
    let c = if on { t.accent } else { t.ink };
    let p = ui.painter().with_clip_rect(r.shrink(2.0));
    let mut g = p.layout_no_wrap(name.into(), FontId::proportional(13.0), c);
    if g.size().x > size.x - 6.0 {
        g = p.layout_no_wrap(name.into(), FontId::proportional(13.0 * (size.x - 6.0) / g.size().x), c);
    }
    p.galley(pos2(r.center().x - g.size().x / 2.0, r.bottom() - 12.0 - g.size().y / 2.0), g, c);
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
    resp.on_hover_text(tip)
}

/// The same, with an icon for the picture.
pub fn icon_tile(ui: &mut Ui, size: Vec2, on: bool, glyph: &str, name: &str, tip: &str) -> Response {
    let t = look::theme(ui.ctx());
    tile(ui, size, on, name, tip, |p, r| {
        p.text(r.center(), Align2::CENTER_CENTER, glyph, FontId::new(28.0, FontFamily::Name(if on { "fill" } else { "line" }.into())), if on { t.accent } else { t.ink });
    })
}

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
