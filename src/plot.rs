//! The graph window: type equations, look around, place the result on the page.

use crate::{
    app::{App, Tool},
    canvas::color_image,
    graph::{self, COLORS, Curve, Graph, Mark, number},
    icons as ic,
    model::{Id, Item, Kind},
    render::{Assets, Scene},
    ui as look,
};
use eframe::egui::*;
use std::{collections::HashSet, path::PathBuf, sync::Arc};

/// Side of the preview, and the room around it for the names of the axes.
const SIDE: f32 = 300.0;
const EDGE: f32 = 24.0;

#[derive(Default)]
pub struct Plot {
    pub g: Graph,
    /// The graph on the page being changed.
    pub from: Option<(Id, Id)>,
    seen: Option<(Graph, bool, TextureHandle)>,
    samples: Vec<TextureHandle>,
}

const SAMPLES: [(&str, &str, &str, &str); 10] = [
    ("y = 2x + 1", "2x-1", "เส้นตรง", "Straight line"),
    ("y = x^2 - 4", "x^2-3", "พาราโบลาหงาย", "Parabola, opening up"),
    ("y = -(x-1)^2 + 4", "-x^2+3", "พาราโบลาคว่ำ เลื่อนจุดยอด", "Parabola, opening down, moved"),
    ("y = x^3 - 3x", "x^3-3x", "กำลังสาม", "Cubic"),
    ("x^2 + y^2 = 9", "x^2+y^2=9", "วงกลม", "Circle"),
    ("x^2/16 + y^2/4 = 1", "x^2/14+y^2/4=1", "วงรี", "Ellipse"),
    ("y = |x|", "|x|-2", "ค่าสัมบูรณ์", "Absolute value"),
    ("y = 2^x", "2^x-3", "เอกซ์โพเนนเชียล", "Exponential"),
    ("y = 1/x", "1/x", "ไฮเพอร์โบลา", "Hyperbola"),
    ("y = sin x", "2sin(1.6x)", "คลื่นไซน์", "Sine wave"),
];

fn picture(ctx: &Context, items: Vec<Arc<Item>>, size: f32, k: f32, dark: bool) -> TextureHandle {
    let sc = Scene { size: [size; 2], bg: None, items: Arc::new(items), hide: Arc::default(), assets: Assets::new(PathBuf::new()), dark, night: false };
    let px = (size * k).ceil() as u16;
    ctx.load_texture("graph", color_image(&sc.raster(k, [0.0; 2], px, px)), TextureOptions::LINEAR)
}

impl App {
    /// Open the window for a new graph, or for the graph or equations that are selected.
    pub fn start_plot(&mut self) {
        let Some(tab) = self.open.and_then(|i| self.tabs.get(i)) else { return };
        let page = tab.nb.pages[tab.cur].id;
        let sel = tab.selected();
        let mut p = Plot::default();
        p.g.font = "Sarabun".into();
        if let Some((id, g)) = sel.iter().find_map(|i| if let Kind::Graph(g) = &i.kind { Some((i.id, g.clone())) } else { None }) {
            (p.g, p.from) = (g, Some((page, id)));
        } else {
            for i in &sel {
                let src = match &i.kind {
                    Kind::Math(m) => &m.latex,
                    Kind::Text(t) => &t.text,
                    _ => continue,
                };
                for l in src.split(['\n', ',', ';']) {
                    if graph::parse(l).is_ok() {
                        let color = COLORS[p.g.curves.len() % COLORS.len()];
                        p.g.curves.push(Curve { src: l.trim().into(), color });
                    }
                }
            }
            if p.g.curves.is_empty() {
                p.g.curves.push(Curve { src: "y = x^2".into(), color: COLORS[0] });
            }
        }
        self.plot = Some(p);
    }

    pub fn plot_ui(&mut self, ctx: &Context) {
        let Some(mut p) = self.plot.take() else { return };
        let t = look::theme(ctx);
        let (mut open, mut place) = (true, false);
        let wide = ctx.content_rect().width() > 720.0;
        let title = self.s.t("กราฟสมการ", "Graph of an equation");
        Window::new(title).open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            let body = |ui: &mut Ui| {
                ui.vertical(|ui| {
                    ui.set_width(SIDE + 2.0 * EDGE);
                    self.plot_view(ui, &mut p, &t);
                });
                ui.vertical(|ui| {
                    ui.set_width(300.0);
                    place = self.plot_side(ui, &mut p, &t);
                });
            };
            if wide {
                ui.horizontal_top(body);
            } else {
                ScrollArea::vertical().show(ui, body);
            }
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            open = false;
        }
        if place {
            self.place_plot(p);
        } else if open {
            self.plot = Some(p);
        }
    }

    fn plot_view(&mut self, ui: &mut Ui, p: &mut Plot, t: &look::Theme) {
        let (r, resp) = ui.allocate_exact_size(Vec2::splat(SIDE + 2.0 * EDGE), Sense::click_and_drag());
        let [w, h] = [p.g.x[1] - p.g.x[0], p.g.y[1] - p.g.y[0]];
        let d = resp.drag_delta() / SIDE;
        if d != Vec2::ZERO {
            p.g.x = p.g.x.map(|v| v - d.x as f64 * w);
            p.g.y = p.g.y.map(|v| v + d.y as f64 * h);
        }
        if let Some(at) = resp.hover_pos() {
            ui.ctx().set_cursor_icon(if resp.dragged() { CursorIcon::Grabbing } else { CursorIcon::Grab });
            let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
            let k = (zoom as f64).recip() * (-scroll as f64 / 300.0).exp();
            if (k - 1.0).abs() > 1e-4 {
                let q = (at - r.min - Vec2::splat(EDGE)) / SIDE;
                p.g.zoom(k, [p.g.x[0] + q.x as f64 * w, p.g.y[1] - q.y as f64 * h]);
            }
        }
        // Shown square, whatever its size on the page.
        let shown = Graph { pos: [EDGE; 2], size: [SIDE; 2], ..p.g.clone() };
        if p.seen.as_ref().is_none_or(|s| s.0 != shown || s.1 != t.dark) {
            let k = ui.ctx().pixels_per_point().max(1.5);
            p.seen = Some((shown.clone(), t.dark, picture(ui.ctx(), shown.items(), SIDE + 2.0 * EDGE, k, t.dark)));
        }
        ui.painter().rect_filled(r, 10.0, ui.visuals().extreme_bg_color);
        if let Some((_, _, tex)) = &p.seen {
            ui.painter().image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let mid = [(p.g.x[0] + p.g.x[1]) / 2.0, (p.g.y[0] + p.g.y[1]) / 2.0];
            if look::tool(ui, ic::ZOOM_IN, false, self.s.t("ซูมเข้า (หรือหมุนล้อบนกราฟ)", "Zoom in (or turn the wheel over the graph)")).clicked() {
                p.g.zoom(0.7, mid);
            }
            if look::tool(ui, ic::ZOOM_OUT, false, self.s.t("ซูมออก", "Zoom out")).clicked() {
                p.g.zoom(1.0 / 0.7, mid);
            }
            if look::tool(ui, ic::ARROWS_OUT, false, self.s.t("ปรับความสูงให้เห็นจุดสำคัญครบ", "Fit the height to what matters")).clicked() {
                p.g.fit();
            }
            if look::tool(ui, "1:1", false, self.s.t("สองแกนมาตราส่วนเท่ากัน (วงกลมจะกลม)", "Same scale on both axes (circles stay round)")).clicked() {
                p.g.even();
            }
            if look::tool(ui, ic::TARGET, false, self.s.t("กลับไปที่จุดกำเนิด", "Back to the origin")).clicked() {
                (p.g.x, p.g.y) = ([-5.0, 5.0], [-5.0, 5.0]);
            }
            look::sep(ui);
            for (v, g, tip) in [
                (&mut p.g.grid, ic::GRID, self.s.t("เส้นตาราง", "Grid")),
                (&mut p.g.numbers, "12", self.s.t("ตัวเลขบนแกน", "Numbers on the axes")),
            ] {
                if look::tool(ui, g, *v, tip).clicked() {
                    *v = !*v;
                }
            }
        });
    }

    fn plot_side(&mut self, ui: &mut Ui, p: &mut Plot, t: &look::Theme) -> bool {
        let mut gone = None;
        let n = p.g.curves.len();
        for (i, c) in p.g.curves.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let s = look::dot(ui, c.color, false).on_hover_text(self.s.t("เปลี่ยนสี", "Change colour"));
                Popup::menu(&s).show(|ui| {
                    ui.horizontal(|ui| {
                        for k in COLORS {
                            if look::dot(ui, k, c.color == k).clicked() {
                                c.color = k;
                            }
                        }
                    });
                });
                ui.add(TextEdit::singleline(&mut c.src).id_salt(("eq", i)).hint_text("y = x^2 - 4x + 3").font(FontId::proportional(17.0)).desired_width(200.0).margin(Margin::symmetric(8, 7)));
                if n > 1 && look::tool_sized(ui, ic::X, false, self.s.t("เอาสมการนี้ออก", "Remove this equation"), 34.0).clicked() {
                    gone = Some(i);
                }
            });
            match graph::parse(&c.src) {
                Err(graph::Bad::Empty) => {}
                Err(e) => {
                    let s = match e {
                        graph::Bad::Sign(k) => format!("{} “{k}”", self.s.t("ไม่รู้จัก", "Can't read")),
                        _ => self.s.t("ยังเขียนไม่จบ", "Not finished yet").into(),
                    };
                    ui.label(RichText::new(s).small().color(t.danger));
                }
                Ok(e) => {
                    let s = self.facts(&e, p.g.x);
                    if !s.is_empty() {
                        ui.label(RichText::new(s).size(13.5).color(t.dim));
                    }
                }
            }
        }
        if let Some(i) = gone {
            p.g.curves.remove(i);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if n < 6 && look::tool(ui, ic::PLUS, false, self.s.t("เพิ่มอีกสมการ", "Another equation")).clicked() {
                let used: HashSet<_> = p.g.curves.iter().map(|c| c.color).collect();
                p.g.curves.push(Curve { src: String::new(), color: COLORS.into_iter().find(|c| !used.contains(c)).unwrap_or(COLORS[0]) });
            }
            for (v, g, tip) in [
                (&mut p.g.points, ic::TARGET, self.s.t("แสดงจุดตัดแกน จุดยอด และจุดที่กราฟตัดกัน", "Show crossings, turning points and meetings")),
                (&mut p.g.names, ic::TEXT_T, self.s.t("เขียนสมการกำกับ", "Write the equations")),
            ] {
                if look::tool(ui, g, *v, tip).clicked() {
                    *v = !*v;
                }
            }
        });
        ui.add_space(4.0);
        if p.samples.is_empty() {
            p.samples = SAMPLES
                .iter()
                .map(|s| {
                    let g = Graph { pos: [2.0; 2], size: [36.0; 2], grid: false, numbers: false, points: false, names: false, curves: vec![Curve { src: s.1.into(), color: COLORS[1] }], ..Graph::default() };
                    // Only the curve: axes would be a blur at this size.
                    let mut v = g.items();
                    v.retain(|i| matches!(&i.kind, Kind::Stroke(s) if s.color == COLORS[1]));
                    v.iter_mut().for_each(|i| if let Kind::Stroke(s) = &mut Arc::make_mut(i).kind { s.width = 2.2 });
                    picture(ui.ctx(), v, 40.0, 2.0, t.dark)
                })
                .collect();
        }
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(290.0);
            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
            for (s, tex) in SAMPLES.iter().zip(&p.samples) {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(50.0), Sense::click());
                ui.painter().rect_filled(r, 9.0, if resp.hovered() { t.soft } else { ui.visuals().extreme_bg_color });
                ui.painter().image(tex.id(), r.shrink(5.0), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, self.s.t(s.2, s.3)));
                if resp.on_hover_text(format!("{} · {}", self.s.t(s.2, s.3), s.0)).clicked() {
                    // Into the empty line, or in place of the last one.
                    if let Some(c) = p.g.curves.last_mut() {
                        c.src = s.0.into();
                    }
                }
            }
        });
        ui.add_space(8.0);
        let ok = p.g.curves.iter().any(|c| graph::parse(&c.src).is_ok());
        ui.add_enabled_ui(ok, |ui| look::primary(ui, if p.from.is_some() { self.s.t("แก้บนหน้า", "Update") } else { self.s.t("วางลงหน้า", "Place on page") }).clicked()).inner
    }

    /// What a pupil would want to know about a curve.
    fn facts(&self, e: &graph::Eq, x: [f64; 2]) -> String {
        let q = graph::quadratic(e);
        // Roots and the vertex may lie outside the part that is shown.
        let far = [x[0].min(-50.0), x[1].max(50.0)];
        let m = graph::marks(e, if q.is_some() { far } else { x });
        let mut out = vec![];
        let at = |x: f64, y: f64| format!("({}, {})", number(x), number(y));
        match q {
            Some([0.0, 0.0, _]) => return self.s.t("เส้นแนวนอน", "Level line").into(),
            Some([0.0, b, c]) => out.push(format!("{} {} · {} {}", self.s.t("ความชัน", "slope"), number(b), self.s.t("ตัดแกน y ที่", "crosses y at"), number(c))),
            Some([a, ..]) => {
                if let Some(v) = m.iter().find(|m| matches!(m.0, Mark::Low | Mark::High)) {
                    out.push(format!("{} · {} {} · {} x = {}", if a > 0.0 { self.s.t("หงาย", "opens up") } else { self.s.t("คว่ำ", "opens down") }, self.s.t("จุดยอด", "vertex"), at(v.1, v.2), self.s.t("แกนสมมาตร", "axis"), number(v.1)));
                }
            }
            None => {
                let v: Vec<_> = m.iter().filter(|m| matches!(m.0, Mark::Low | Mark::High)).take(4).map(|m| at(m.1, m.2)).collect();
                if !v.is_empty() {
                    out.push(format!("{} {}", self.s.t("จุดวกกลับ", "turns at"), v.join(" ")));
                }
            }
        }
        let touch = m.iter().filter(|m| matches!(m.0, Mark::Low | Mark::High) && m.2.abs() < 1e-6);
        let r: Vec<_> = m.iter().filter(|m| m.0 == Mark::Root).chain(touch).take(6).map(|m| number(m.1)).collect();
        if !r.is_empty() {
            out.push(format!("{} x = {}", self.s.t("ตัดแกน x ที่", "crosses x at"), r.join(", ")));
        } else if matches!(q, Some([a, ..]) if a != 0.0) {
            out.push(self.s.t("ไม่ตัดแกน x", "never meets the x axis").into());
        }
        out.join("\n")
    }

    fn place_plot(&mut self, p: Plot) {
        let Some(tab) = self.open.and_then(|i| self.tabs.get_mut(i)) else { return };
        let mut g = p.g;
        g.curves.retain(|c| graph::parse(&c.src).is_ok());
        if let Some((page, id)) = p.from
            && let Some(k) = tab.nb.pages.iter().position(|q| q.id == page)
            && tab.nb.pages[k].items().iter().any(|i| i.id == id)
        {
            let v = tab.nb.pages[k].items().iter().map(|i| if i.id == id { Arc::new(Item { id, ink: vec![], kind: Kind::Graph(g.clone()) }) } else { i.clone() }).collect();
            tab.put(k, v);
            tab.select(k, [id].into());
        } else {
            let (page, at) = tab.middle();
            g.pos = [at.0 - g.size[0] / 2.0, at.1 - g.size[1] / 2.0];
            let it = Item::new(Kind::Graph(g));
            let id = it.id;
            tab.add(page, vec![it]);
            tab.select(page, [id].into());
        }
        self.s.pick_tool(Tool::Lasso);
    }
}
