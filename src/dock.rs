//! The floating tools: one bar of icons that holds on to any side of the window, and a second
//! one beside it with the colours and widths of the tool in hand.

use crate::{
    app::{App, Cmd, NewDlg, Tool},
    art, canvas::Tab,
    editor::clock,
    hwr::What,
    icons as ic,
    model::Brush,
    sys::Dock,
    ui as look,
};
use eframe::egui::{self, Rect, *};

struct Entry {
    cmd: Cmd,
    tool: Option<Tool>,
    icon: &'static str,
}
const fn e(cmd: Cmd, tool: Option<Tool>, icon: &'static str) -> Entry {
    Entry { cmd, tool, icon }
}

/// Tools that share one button, unless pinned.
const GROUPS: [&[Entry]; 7] = [
    &[e(Cmd::Pen, Some(Tool::Pen), ic::PEN_NIB), e(Cmd::Pencil, Some(Tool::Pencil), ic::PENCIL_SIMPLE)],
    &[e(Cmd::Highlighter, Some(Tool::Highlighter), ic::HIGHLIGHTER)],
    &[e(Cmd::Eraser, Some(Tool::Eraser), ic::ERASER)],
    &[e(Cmd::Lasso, Some(Tool::Lasso), ic::LASSO)],
    &[e(Cmd::Shape, Some(Tool::Shape), ic::SHAPES), e(Cmd::Ruler, None, ic::RULER), e(Cmd::Graph, None, ic::GRAPH)],
    &[e(Cmd::Text, Some(Tool::Text), ic::TEXT_T), e(Cmd::Image, Some(Tool::Image), ic::IMAGE), e(Cmd::Elements, Some(Tool::Elements), ic::STICKER), e(Cmd::Tape, Some(Tool::Tape), ic::TAPE)],
    &[e(Cmd::Hand, Some(Tool::Hand), ic::HAND), e(Cmd::Laser, Some(Tool::Laser), ic::LASER)],
];

fn id(c: Cmd) -> &'static str {
    Cmd::ALL.iter().find(|x| x.0 == c).map_or("", |x| x.1)
}

#[derive(Default)]
pub struct DockState {
    /// Entry last used in each group.
    last: [usize; GROUPS.len()],
    /// The bar as it was drawn last.
    rect: Option<Rect>,
    /// Where it is being dragged.
    held: Option<Pos2>,
}

/// Width of the second bar when it stands upright.
const SIDE: f32 = 92.0;

impl App {
    fn upright(&self) -> bool {
        matches!(self.s.cfg.dock, Dock::Left | Dock::Right)
    }

    /// Side on which menus open: towards the page.
    fn fly(&self) -> RectAlign {
        match self.s.cfg.dock {
            Dock::Top => RectAlign::BOTTOM,
            Dock::Bottom => RectAlign::TOP,
            Dock::Left => RectAlign::RIGHT,
            Dock::Right => RectAlign::LEFT,
        }
    }

    /// Room the tools take from the page: left, top, right, bottom.
    pub fn dock_inset(&self) -> [f32; 4] {
        if self.present {
            return [0.0; 4];
        }
        let c = &self.s.cfg;
        let bar = self.dock.rect.map_or(56.0, |r| if self.upright() { r.width() } else { r.height() }) + 14.0;
        let more = if !c.dock_options { 0.0 } else if self.upright() { SIDE + 18.0 } else { 54.0 };
        let mut v = [0.0; 4];
        v[match c.dock {
            Dock::Left => 0,
            Dock::Top => 1,
            Dock::Right => 2,
            Dock::Bottom => 3,
        }] = bar + more;
        v
    }

    fn frame(&self, t: &look::Theme) -> Frame {
        let sh = Shadow { offset: [0, 3], blur: 14, spread: 0, color: Color32::from_black_alpha(if t.dark { 90 } else { 30 }) };
        Frame::new().fill(t.card.gamma_multiply(0.98)).corner_radius(15).stroke(epaint::Stroke::new(1.0, t.line)).shadow(sh).inner_margin(5)
    }

    pub fn dock_ui(&mut self, ctx: &Context, view: Rect) {
        if self.present || self.open.is_none() {
            return;
        }
        let t = look::theme(ctx);
        let up = self.upright();
        let (at, pivot) = match (self.dock.held, self.s.cfg.dock) {
            (Some(p), _) => (p, Align2::CENTER_CENTER),
            (_, Dock::Top) => (view.center_top() + vec2(0.0, 8.0), Align2::CENTER_TOP),
            (_, Dock::Bottom) => (view.center_bottom() - vec2(0.0, 8.0), Align2::CENTER_BOTTOM),
            (_, Dock::Left) => (view.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER),
            (_, Dock::Right) => (view.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER),
        };
        // Everything must fit along the side, whatever the size of the window.
        let pins = GROUPS.iter().filter(|g| g.len() > 1).flat_map(|g| g.iter()).filter(|e| self.pinned(e.cmd)).count();
        let cells = 11.6 + pins as f32 + if self.recorder.is_some() { 2.0 } else { 0.0 };
        let room = if up { view.height() } else { view.width() } - 62.0;
        let b = (42.0 * self.s.cfg.dock_size.clamp(0.7, 1.6)).min(room / cells).max(24.0);
        let bar = Area::new(egui::Id::unique(("dock", up))).order(Order::Middle).fixed_pos(at).pivot(pivot).show(ctx, |ui| {
            self.frame(&t).show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(1.0);
                if up { ui.vertical(|ui| self.bar(ui, b, view)) } else { ui.horizontal(|ui| self.bar(ui, b, view)) }
            });
        });
        let r = bar.response.rect;
        self.dock.rect = Some(r);
        if let Some(p) = self.dock.held {
            // Show where it would land.
            let near = nearest(view, p);
            let edge = match near {
                Dock::Top => Rect::from_min_size(view.min, vec2(view.width(), 6.0)),
                Dock::Bottom => Rect::from_min_max(view.left_bottom() - vec2(0.0, 6.0), view.max),
                Dock::Left => Rect::from_min_size(view.min, vec2(6.0, view.height())),
                Dock::Right => Rect::from_min_max(view.right_top() - vec2(6.0, 0.0), view.max),
            };
            ctx.layer_painter(LayerId::new(Order::Foreground, egui::Id::unique("dock-edge"))).rect_filled(edge, 0.0, t.accent.gamma_multiply(0.7));
            return;
        }
        if !self.s.cfg.dock_options || matches!(self.s.tool, Tool::Hand | Tool::Image) {
            return;
        }
        let (at, pivot) = match self.s.cfg.dock {
            Dock::Top => (r.center_bottom() + vec2(0.0, 6.0), Align2::CENTER_TOP),
            Dock::Bottom => (r.center_top() - vec2(0.0, 6.0), Align2::CENTER_BOTTOM),
            Dock::Left => (r.right_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER),
            Dock::Right => (r.left_center() - vec2(6.0, 0.0), Align2::RIGHT_CENTER),
        };
        let tool = self.s.tool;
        Area::new(egui::Id::unique(("dock-options", up, tool.key()))).order(Order::Middle).fixed_pos(at).pivot(pivot).constrain_to(view.shrink(4.0)).show(ctx, |ui| {
            self.frame(&t).show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(2.0);
                let w = if up { SIDE } else { view.width() - 40.0 };
                ui.set_max_width(w);
                ui.horizontal_wrapped(|ui| {
                    ui.set_max_width(w);
                    self.options(ui, tool);
                });
            });
        });
    }

    fn pinned(&self, c: Cmd) -> bool {
        self.s.cfg.pins.iter().any(|p| p == id(c))
    }

    fn cell(&self, ui: &mut Ui, b: f32, x: &Entry, on: bool, more: bool) -> Response {
        let r = look::tool_sized(ui, x.icon, on, &self.tip(x.cmd), b);
        let t = look::theme(ui.ctx());
        let p = ui.painter();
        // What the pen would leave on this page.
        if let Some(tool) = x.tool.filter(|t| matches!(t, Tool::Pen | Tool::Pencil | Tool::Highlighter | Tool::Shape | Tool::Tape)) {
            let c = self.nib(tool, self.page_dark());
            p.rect_filled(Rect::from_center_size(r.rect.center_bottom() - vec2(0.0, b * 0.12), vec2(b * 0.42, 3.0)), 1.5, c);
        }
        if more {
            let c = r.rect.right_bottom() - vec2(b * 0.1, b * 0.1);
            p.add(Shape::convex_polygon(vec![c, c - vec2(5.0, 0.0), c - vec2(0.0, 5.0)], if on { t.accent } else { t.dim }, epaint::Stroke::NONE));
        }
        r
    }

    fn bar(&mut self, ui: &mut Ui, b: f32, view: Rect) {
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        let up = self.upright();
        let mut run: Vec<Cmd> = vec![];
        let Some(tab) = self.open.and_then(|i| self.tabs.get(i)) else { return };
        let (undo, redo, ruler) = (tab.hist.can_undo(), tab.hist.can_redo(), tab.ruler.is_some());

        let (r, grip) = ui.allocate_exact_size(if up { vec2(b, b * 0.5) } else { vec2(b * 0.5, b) }, Sense::click_and_drag());
        ui.painter().text(r.center(), Align2::CENTER_CENTER, if up { ic::GRIP_H } else { ic::GRIP_V }, FontId::new(b * 0.42, FontFamily::Name("line".into())), if grip.hovered() { t.accent } else { t.dim });
        let tip = self.s.t("ลากไปไว้ซ้าย ขวา บน หรือล่าง · คลิกเพื่อซ่อนหรือแสดงสีและขนาด", "Drag to any side · click to hide or show colours and widths");
        grip.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
        if grip.dragged() {
            self.dock.held = ctx.pointer_interact_pos();
        } else if let Some(p) = self.dock.held.take() {
            self.s.cfg.dock = nearest(view, p);
            self.s.cfg_dirty = true;
        }
        if grip.clicked() {
            self.s.cfg.dock_options = !self.s.cfg.dock_options;
            self.s.cfg_dirty = true;
        }
        if self.dock.held.is_none() {
            grip.on_hover_cursor(CursorIcon::Grab).on_hover_text(tip);
        }

        for (c, g, on) in [(Cmd::Undo, ic::ARROW_U_UP_LEFT, undo), (Cmd::Redo, ic::ARROW_U_UP_RIGHT, redo)] {
            if ui.add_enabled_ui(on, |ui| look::tool_sized(ui, g, false, &self.tip(c), b)).inner.clicked() {
                run.push(c);
            }
        }
        line(ui, up, b);
        for (gi, g) in GROUPS.iter().enumerate() {
            let lit = |s: &Self, x: &Entry| x.tool.map_or(x.cmd == Cmd::Ruler && ruler, |t| t == s.s.tool);
            let rest: Vec<usize> = (0..g.len()).filter(|i| g.len() == 1 || !self.pinned(g[*i].cmd)).collect();
            if let Some(i) = rest.iter().copied().find(|i| g[*i].tool == Some(self.s.tool)) {
                self.dock.last[gi] = i;
            }
            let shown = rest.iter().copied().find(|i| *i == self.dock.last[gi]).or(rest.first().copied());
            if let Some(i) = shown {
                let x = &g[i];
                let on = lit(self, x);
                // Pens are picked in the bar beside, so their button simply takes the pen up.
                let menu = rest.len() > 1 && gi > 0;
                let r = self.cell(ui, b, x, on, menu);
                if menu {
                    Popup::menu(&r).align(self.fly()).show(|ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for k in &rest {
                                if self.cell(ui, 46.0, &g[*k], lit(self, &g[*k]), false).clicked() {
                                    self.dock.last[gi] = *k;
                                    run.push(g[*k].cmd);
                                    ui.close();
                                }
                            }
                        });
                    });
                } else if r.clicked() {
                    if on && x.tool.is_some() {
                        self.s.cfg.dock_options = !self.s.cfg.dock_options;
                        self.s.cfg_dirty = true;
                    }
                    run.push(x.cmd);
                }
            }
            for x in g.iter().filter(|x| g.len() > 1 && self.pinned(x.cmd)) {
                if self.cell(ui, b, x, lit(self, x), false).clicked() {
                    run.push(x.cmd);
                }
            }
        }
        line(ui, up, b);
        let w = look::tool_sized(ui, ic::WAND, self.s.cfg.neat, self.s.t("สวยอัตโนมัติ และการแปลงลายมือ", "Neat writing and conversion"), b);
        Popup::menu(&w).align(self.fly()).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.wand_menu(ui, &mut run));
        let m = look::tool_sized(ui, ic::DOTS_THREE, false, self.s.t("เพิ่มเติม และปรับแต่งแถบเครื่องมือ", "More, and tool bar settings"), b);
        Popup::menu(&m).align(self.fly()).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.more_menu(ui, &mut run));
        if let Some((r, _)) = &self.recorder {
            let (level, time) = (r.level(), clock(r.ms()));
            if look::tool_sized(ui, ic::STOP, true, &self.tip(Cmd::Record), b).clicked() {
                run.push(Cmd::Record);
            }
            let (r, _) = ui.allocate_exact_size(vec2(b, if up { 20.0 } else { b }), Sense::hover());
            ui.painter().text(r.center(), Align2::CENTER_CENTER, time, FontId::proportional(12.5), t.danger);
            ui.painter().rect_filled(Rect::from_min_size(r.left_bottom() - vec2(0.0, 4.0), vec2(r.width() * level.clamp(0.05, 1.0), 3.0)), 1.5, t.danger);
        }
        for c in run {
            self.cmd(&ctx, c);
        }
    }

    /// What is made neat, and how careful to be about it.
    fn wand_menu(&mut self, ui: &mut Ui, run: &mut Vec<Cmd>) {
        ui.spacing_mut().item_spacing = Vec2::splat(3.0);
        let th = self.s.cfg.lang == crate::sys::Lang::Th;
        let l = move |a: &'static str, b: &'static str| if th { a } else { b };
        let c = &mut self.s.cfg;
        let was = serde_json::to_string(&*c).unwrap_or_default();
        let flip = |ui: &mut Ui, v: &mut bool, g: &str, tip: &str| {
            if look::tool(ui, g, *v, tip).clicked() {
                *v = !*v;
            }
        };
        ui.horizontal(|ui| {
            flip(ui, &mut c.neat, ic::WAND, l("สวยอัตโนมัติ: หยุดเขียนครู่หนึ่งแล้วจัดให้ · Ctrl+Z เอาลายมือเดิมกลับ", "Neat writing: pause and it tidies up · Ctrl+Z brings your ink back"));
            flip(ui, &mut c.level, ic::LEVEL, l("ช่วยให้เขียนตรงบรรทัด", "Keep writing level"));
            look::sep(ui);
            ui.add_enabled_ui(c.neat, |ui| {
                for (v, n, tip) in [(0, ic::STRICT_LOW, l("แปลงทุกอย่างที่อ่านได้ชัด", "Convert whatever reads clearly")), (1, ic::STRICT_MID, l("แปลงเมื่อเป็นคำที่มีจริงเท่านั้น", "Convert only real words")), (2, ic::STRICT_HIGH, l("แปลงเมื่อเป็นประโยค ตั้งแต่สองคำขึ้นไป", "Convert only sentences of two words or more"))] {
                    if look::tool(ui, n, c.strict == v, tip).clicked() {
                        c.strict = v;
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            ui.add_enabled_ui(c.neat, |ui| {
                flip(ui, &mut c.conv_thai, "ก", l("แปลงภาษาไทย", "Convert Thai"));
                flip(ui, &mut c.conv_latin, "Aa", l("แปลงภาษาอังกฤษ", "Convert English"));
                flip(ui, &mut c.conv_digits, "12", l("แปลงตัวเลข", "Convert numbers"));
                flip(ui, &mut c.conv_math, ic::FUNCTION, l("แปลงสมการคณิตศาสตร์", "Convert formulas"));
                flip(ui, &mut c.conv_figures, ic::TRIANGLE, l("ทำเส้นตรง วงกลม และรูปเรขาคณิตให้เรียบ", "Clean up lines, circles and figures"));
            });
        });
        let dirty = serde_json::to_string(&*c).unwrap_or_default() != was;
        self.s.cfg_dirty |= dirty;
        ui.separator();
        ui.horizontal(|ui| {
            for (c, g) in [(Cmd::Tune, ic::SIGNATURE), (Cmd::Convert, ic::TEXT_T), (Cmd::Math, ic::FUNCTION)] {
                if look::tool(ui, g, false, &self.tip(c)).clicked() {
                    run.push(c);
                    ui.close();
                }
            }
        });
    }

    fn more_menu(&mut self, ui: &mut Ui, run: &mut Vec<Cmd>) {
        let ctx = ui.ctx().clone();
        ui.spacing_mut().item_spacing = Vec2::splat(3.0);
        let marked = self.open.and_then(|i| self.tabs.get(i)).is_some_and(|t| t.nb.pages[t.cur].bookmarked);
        let rec = self.recorder.is_some();
        let v: [&[(Cmd, &str, bool)]; 2] = [
            &[(Cmd::Find, ic::MAGNIFYING_GLASS, false), (Cmd::Bookmark, ic::BOOKMARK_SIMPLE, marked), (Cmd::Record, if rec { ic::STOP } else { ic::MICROPHONE }, rec), (Cmd::Import, ic::DOWNLOAD_SIMPLE, false), (Cmd::Export, ic::EXPORT, false)],
            &[(Cmd::Present, ic::PRESENTATION, false), (Cmd::Fullscreen, ic::ARROWS_OUT, false)],
        ];
        for (n, row) in v.into_iter().enumerate() {
            ui.horizontal(|ui| {
                for (c, g, on) in row {
                    if look::tool(ui, g, *on, &self.tip(*c)).clicked() {
                        run.push(*c);
                        ui.close();
                    }
                }
                if n == 1 {
                    if look::tool(ui, ic::NOTEBOOK, false, self.s.t("เปลี่ยนกระดาษ", "Change paper")).clicked() {
                        self.template_dlg = Some(NewDlg::default());
                        ui.close();
                    }
                    if look::tool(ui, ic::PRINTER, false, self.s.t("พิมพ์", "Print")).clicked() {
                        self.print(&ctx);
                        ui.close();
                    }
                    if look::tool(ui, ic::NOTE_PENCIL, false, self.s.t("เปลี่ยนชื่อสมุด", "Rename notebook")).clicked() {
                        if let Some(t) = self.open.and_then(|i| self.tabs.get(i)) {
                            self.lib.rename = Some((t.path.clone(), t.title()));
                        }
                        ui.close();
                    }
                }
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            for (d, g, th, en) in [(Dock::Left, ic::DOCK_LEFT, "แถบเครื่องมือไว้ซ้าย", "Tools on the left"), (Dock::Top, ic::DOCK_TOP, "แถบเครื่องมือไว้บน", "Tools at the top"), (Dock::Bottom, ic::DOCK_BOTTOM, "แถบเครื่องมือไว้ล่าง", "Tools at the bottom"), (Dock::Right, ic::DOCK_RIGHT, "แถบเครื่องมือไว้ขวา", "Tools on the right")] {
                if look::tool(ui, g, self.s.cfg.dock == d, self.s.t(th, en)).clicked() {
                    self.s.cfg.dock = d;
                    self.s.cfg_dirty = true;
                    ui.close();
                }
            }
            if look::tool(ui, ic::PALETTE, self.s.cfg.dock_options, self.s.t("แสดงสีและขนาดข้างแถบเครื่องมือ", "Show colours and widths beside the tools")).clicked() {
                self.s.cfg.dock_options = !self.s.cfg.dock_options;
                self.s.cfg_dirty = true;
            }
        });
        ui.horizontal(|ui| {
            for (g, k, th, en) in [(ic::MINUS, -0.1, "ปุ่มเล็กลง", "Smaller buttons"), (ic::PLUS, 0.1, "ปุ่มใหญ่ขึ้น", "Larger buttons")] {
                if look::tool(ui, g, false, self.s.t(th, en)).clicked() {
                    self.s.cfg.dock_size = (self.s.cfg.dock_size + k).clamp(0.7, 1.6);
                    self.s.cfg_dirty = true;
                }
            }
            if look::tool(ui, ic::SIDEWAYS, self.s.cfg.horizontal, self.s.t("เลื่อนหน้าแนวนอน", "Scroll pages sideways")).clicked() {
                self.s.cfg.horizontal = !self.s.cfg.horizontal;
                self.s.cfg_dirty = true;
                run.push(Cmd::ZoomFit);
            }
            if look::tool(ui, ic::GEAR, false, &self.tip(Cmd::Settings)).clicked() {
                run.push(Cmd::Settings);
                ui.close();
            }
        });
        ui.separator();
        ui.label(RichText::new(format!("{} {}", ic::PIN, self.s.t("แยกออกมาเป็นปุ่มของตัวเอง", "Give a button of its own"))).small().color(look::theme(&ctx).dim));
        let all: Vec<&Entry> = GROUPS.iter().filter(|g| g.len() > 1).flat_map(|g| g.iter()).filter(|e| !matches!(e.cmd, Cmd::Pen)).collect();
        for row in all.chunks(5) {
            ui.horizontal(|ui| {
                for x in row {
                    let on = self.pinned(x.cmd);
                    if look::tool(ui, x.icon, on, &self.tip(x.cmd)).clicked() {
                        if on { self.s.cfg.pins.retain(|p| p != id(x.cmd)) } else { self.s.cfg.pins.push(id(x.cmd).into()) }
                        self.s.cfg_dirty = true;
                    }
                }
            });
        }
    }

    // ------------------------------------------------------------ colours, widths and switches

    fn switch_icon(&self, ui: &mut Ui, on: bool, g: &str, th: &'static str, en: &'static str) -> bool {
        look::tool(ui, g, on, self.s.t(th, en)).clicked()
    }

    fn options(&mut self, ui: &mut Ui, tool: Tool) {
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        ui.spacing_mut().slider_width = if self.upright() { SIDE - 10.0 } else { 120.0 };
        match tool {
            Tool::Pen | Tool::Pencil | Tool::Highlighter | Tool::Shape => {
                if matches!(tool, Tool::Pen | Tool::Pencil) {
                    for (b, th, en) in [(Brush::Fountain, "ปากกาหมึกซึม", "Fountain pen"), (Brush::Ball, "ปากกาลูกลื่น", "Ball pen"), (Brush::Brush, "พู่กัน", "Brush"), (Brush::Pencil, "ดินสอ", "Pencil")] {
                        let pencil = b == Brush::Pencil;
                        let on = if pencil { tool == Tool::Pencil } else { tool == Tool::Pen && self.s.pen_brush == b };
                        let (r, resp) = ui.allocate_exact_size(vec2(42.0, 40.0), Sense::click());
                        let resp = resp.on_hover_text(self.s.t(th, en));
                        let p = ui.painter();
                        p.rect_filled(r.shrink(1.0), 9.0, if on { t.soft } else if resp.hovered() { t.accent.gamma_multiply(0.1) } else { Color32::TRANSPARENT });
                        // The line as it will look.
                        let c = if on { t.accent } else if pencil { t.dim } else { t.ink };
                        art::sample(p, Rect::from_center_size(r.center(), vec2(27.0, 20.0)), b, c);
                        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, self.s.t(th, en)));
                        if resp.clicked() {
                            if pencil {
                                self.s.pick_tool(Tool::Pencil);
                            } else {
                                self.s.pen_brush = b;
                                self.s.pick_tool(Tool::Pen);
                            }
                        }
                    }
                    gap(ui, self.upright());
                }
                self.colors(ui, tool);
                gap(ui, self.upright());
                self.widths(ui, tool);
                if tool == Tool::Shape {
                    gap(ui, self.upright());
                    if self.switch_icon(ui, self.s.shape_fill, ic::FILL, "ระบายพื้นรูปทรง", "Fill shapes") {
                        self.s.shape_fill = !self.s.shape_fill;
                    }
                    if self.switch_icon(ui, self.s.shape_dashed, ic::DASHED, "เส้นประ", "Dashed lines") {
                        self.s.shape_dashed = !self.s.shape_dashed;
                    }
                }
            }
            Tool::Eraser => {
                ui.add(Slider::new(&mut self.s.eraser_size, 6.0..=80.0).show_value(false)).on_hover_text(self.s.t("ขนาดยางลบ", "Eraser size"));
                let (r, _) = ui.allocate_exact_size(vec2(36.0, 40.0), Sense::hover());
                ui.painter().circle_stroke(r.center(), (self.s.eraser_size / 2.0).min(17.0), epaint::Stroke::new(1.5, t.dim));
                gap(ui, self.upright());
                if self.switch_icon(ui, self.s.erase_whole, ic::WHOLE, "ลบทั้งเส้นที่แตะ", "Erase whole strokes") {
                    self.s.erase_whole = !self.s.erase_whole;
                }
                if self.switch_icon(ui, self.s.erase_hl_only, ic::HIGHLIGHTER, "ลบเฉพาะไฮไลต์", "Highlighter only") {
                    self.s.erase_hl_only = !self.s.erase_hl_only;
                }
                if self.switch_icon(ui, self.s.eraser_once, ic::RETURN, "ลบเสร็จแล้วกลับไปปากกา", "Return to the pen afterwards") {
                    self.s.eraser_once = !self.s.eraser_once;
                }
                gap(ui, self.upright());
                if self.switch_icon(ui, false, ic::TRASH, "ล้างทั้งหน้านี้ (Ctrl+Z เอากลับได้)", "Clear this page (Ctrl+Z brings it back)")
                    && let Some(tab) = self.open.and_then(|i| self.tabs.get_mut(i))
                    && !tab.nb.pages[tab.cur].items().is_empty()
                {
                    tab.put(tab.cur, vec![]);
                    self.s.toast(self.s.t("ล้างแล้ว กด Ctrl+Z เพื่อเอากลับ", "Cleared. Press Ctrl+Z to bring it back"));
                }
            }
            Tool::Lasso => {
                for (b, g, th, en) in [(false, ic::LASSO, "วาดรอบสิ่งที่จะเลือก", "Draw around things"), (true, ic::BOX, "ลากกรอบสี่เหลี่ยม", "Drag a rectangle")] {
                    if self.switch_icon(ui, self.s.lasso_box == b, g, th, en) {
                        self.s.lasso_box = b;
                    }
                }
                gap(ui, self.upright());
                for (i, (g, th, en)) in [(ic::PEN, "เลือกลายมือ", "Pick up handwriting"), (ic::HIGHLIGHTER, "เลือกไฮไลต์", "Pick up highlighter"), (ic::IMAGE, "เลือกข้อความ รูป และกราฟ", "Pick up text, images and graphs")].into_iter().enumerate() {
                    if self.switch_icon(ui, self.s.lasso_kinds[i], g, th, en) {
                        self.s.lasso_kinds[i] = !self.s.lasso_kinds[i];
                    }
                }
                gap(ui, self.upright());
                if look::tool(ui, ic::TEXT_T, false, &self.tip(Cmd::Convert)).clicked() {
                    self.start_convert(&ctx, What::Text);
                }
                if look::tool(ui, ic::FUNCTION, false, &self.tip(Cmd::Math)).clicked() {
                    self.start_convert(&ctx, What::Math);
                }
            }
            Tool::Text => self.text_options(ui),
            Tool::Tape => self.colors(ui, tool),
            Tool::Elements => self.element_strip(ui),
            Tool::Laser => {
                ui.label(look::icon(ic::CLOCK, 20.0).color(t.dim));
                let r = ui.add(Slider::new(&mut self.s.cfg.laser_fade, 0.3..=6.0).show_value(false));
                self.s.cfg_dirty |= r.changed();
                r.on_hover_text(format!("{} {:.1} s", self.s.t("ยกปากกาแล้วจางหายใน", "After lifting the pen it fades in"), self.s.cfg.laser_fade));
            }
            Tool::Hand | Tool::Image => {}
        }
    }
}

/// Space between kinds of options.
pub fn gap(ui: &mut Ui, upright: bool) {
    if upright {
        let t = look::theme(ui.ctx());
        ui.end_row();
        let (r, _) = ui.allocate_exact_size(vec2(SIDE - 4.0, 7.0), Sense::hover());
        ui.painter().hline(r.x_range().shrink(6.0), r.center().y, epaint::Stroke::new(1.0, t.line));
        ui.end_row();
    } else {
        look::sep(ui);
    }
}

fn line(ui: &mut Ui, up: bool, b: f32) {
    let t = look::theme(ui.ctx());
    let (r, _) = ui.allocate_exact_size(if up { vec2(b, 7.0) } else { vec2(7.0, b) }, Sense::hover());
    let s = epaint::Stroke::new(1.0, t.line);
    if up { ui.painter().hline(r.x_range().shrink(b * 0.2), r.center().y, s) } else { ui.painter().vline(r.center().x, r.y_range().shrink(b * 0.2), s) };
}

fn nearest(view: Rect, p: Pos2) -> Dock {
    // Shares of the way across, so a wide window does not favour top and bottom.
    let (x, y) = ((p.x - view.left()) / view.width().max(1.0), (p.y - view.top()) / view.height().max(1.0));
    [(x, Dock::Left), (1.0 - x, Dock::Right), (y, Dock::Top), (1.0 - y, Dock::Bottom)].into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).map_or(Dock::Top, |d| d.1)
}

/// Keep the page clear of the tools.
pub fn make_room(tab: &mut Tab, inset: [f32; 4]) {
    if tab.inset != inset {
        // Another side: show the page from its top again. A bar that only grew leaves it alone.
        let side = |v: [f32; 4]| v.map(|x| x > 0.0);
        let moved = side(tab.inset) != side(inset);
        tab.inset = inset;
        if moved && tab.goto.is_none() && tab.fit {
            tab.goto = Some(tab.cur);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_place() {
        for x in GROUPS.iter().flat_map(|g| g.iter()) {
            assert!(!id(x.cmd).is_empty());
        }
        let v = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 500.0));
        assert_eq!(nearest(v, pos2(20.0, 250.0)), Dock::Left);
        assert_eq!(nearest(v, pos2(990.0, 200.0)), Dock::Right);
        assert_eq!(nearest(v, pos2(500.0, 30.0)), Dock::Top);
        assert_eq!(nearest(v, pos2(480.0, 480.0)), Dock::Bottom);
    }
}
