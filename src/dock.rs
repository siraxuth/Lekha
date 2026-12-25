//! The floating tools: one bar of icons that holds on to any side of the window, and a second
//! one beside it with the colours and widths of the tool in hand. What stands on the bar is a plain
//! list in the settings, changed in the window at the end of this file.

use crate::{
    app::{App, Cmd, Tool},
    art, canvas::Tab,
    editor::clock,
    hwr::What,
    icons as ic,
    model::Brush,
    sys::{Dock, Help, Preset},
    ui as look,
};
use eframe::egui::{self, Rect, *};
use std::collections::HashMap;

/// The bar before anyone changed it.
const USUAL: [&str; 14] = ["undo", "redo", "-", "pen+pencil", "highlighter", "eraser", "lasso", "shape+ruler+graph", "text+image+elements+tape", "hand+laser", "-", "geometry", "wand", "more"];

/// The usual bar; `pins` get a button of their own instead of a place in a group.
pub fn usual(pins: &[String]) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for s in USUAL {
        let (own, rest): (Vec<&str>, Vec<&str>) = s.split('+').partition(|x| s.contains('+') && pins.iter().any(|p| p == x));
        if !rest.is_empty() {
            v.push(rest.join("+"));
        }
        v.extend(own.into_iter().map(String::from));
    }
    v
}

/// Everything that can be put on the bar, by kind.
const SHELF: [(&str, &str, &[&str]); 5] = [
    ("เขียนและวาด", "Write and draw", &["pen", "pencil", "highlighter", "eraser", "lasso", "shape", "geometry", "ruler", "graph", "text", "image", "elements", "tape", "laser", "hand"]),
    ("แปลงลายมือ", "Handwriting", &["wand", "neat", "convert", "math", "tune"]),
    ("แก้ไข", "Edit", &["undo", "redo", "select-all", "duplicate", "delete", "thinner", "thicker"]),
    ("หน้า", "Pages", &["add-page", "prev-page", "next-page", "sidebar", "bookmark", "find", "paper", "zoom-out", "zoom-in", "zoom-fit"]),
    ("ไฟล์และหน้าจอ", "Files and screen", &["new", "library", "import", "export", "print", "save", "rename", "record", "present", "share", "fullscreen", "dark", "prev-tab", "next-tab", "close-tab", "settings", "tools", "more"]),
];

/// A command by the name it has in the settings.
fn command(id: &str) -> Option<Cmd> {
    Cmd::ALL.iter().find(|x| x.1 == id).map(|x| x.0)
}

fn tool_of(id: &str) -> Option<Tool> {
    [Tool::Pen, Tool::Pencil, Tool::Highlighter, Tool::Eraser, Tool::Shape, Tool::Lasso, Tool::Text, Tool::Image, Tool::Elements, Tool::Tape, Tool::Laser, Tool::Hand].into_iter().find(|t| t.key() == id)
}

fn picture(id: &str) -> Option<&'static str> {
    Some(match id {
        "pen" => ic::PEN_NIB,
        "pencil" => ic::PENCIL_SIMPLE,
        "highlighter" => ic::HIGHLIGHTER,
        "eraser" => ic::ERASER,
        "shape" => ic::SHAPES,
        "lasso" => ic::LASSO,
        "text" => ic::TEXT_T,
        "image" => ic::IMAGE,
        "elements" => ic::STICKER,
        "tape" => ic::TAPE,
        "graph" => ic::GRAPH,
        "ruler" => ic::RULER,
        "laser" => ic::LASER,
        "hand" => ic::HAND,
        "undo" => ic::ARROW_U_UP_LEFT,
        "redo" => ic::ARROW_U_UP_RIGHT,
        "select-all" => ic::SELECTION_ALL,
        "duplicate" => ic::COPY,
        "delete" => ic::TRASH,
        "convert" => ic::WORD,
        "math" => ic::FUNCTION,
        "tune" => ic::SIGNATURE,
        "geometry" => ic::COMPASS,
        "neat" => ic::FEATHER,
        "wand" => ic::WAND,
        "more" => ic::DOTS_THREE,
        "new" => ic::NOTEBOOK,
        "library" => ic::HOUSE,
        "close-tab" => ic::X,
        "next-tab" => ic::ARROW_RIGHT,
        "prev-tab" => ic::ARROW_LEFT,
        "find" => ic::MAGNIFYING_GLASS,
        "save" => ic::CLOUD_ARROW_DOWN,
        "export" => ic::EXPORT,
        "import" => ic::DOWNLOAD_SIMPLE,
        "add-page" => ic::FILE_PLUS,
        "next-page" => ic::CARET_RIGHT,
        "prev-page" => ic::CARET_LEFT,
        "bookmark" => ic::BOOKMARK_SIMPLE,
        "sidebar" => ic::SIDEBAR_SIMPLE,
        "zoom-in" => ic::ZOOM_IN,
        "zoom-out" => ic::ZOOM_OUT,
        "zoom-fit" => ic::ARROWS_IN,
        "dark" => ic::MOON,
        "thinner" => ic::MINUS,
        "thicker" => ic::PLUS,
        "record" => ic::MICROPHONE,
        "present" => ic::PRESENTATION,
        "share" => ic::EYE,
        "fullscreen" => ic::ARROWS_OUT,
        "paper" => ic::FILE,
        "print" => ic::PRINTER,
        "rename" => ic::NOTE_PENCIL,
        "tools" => ic::SLIDERS,
        "settings" => ic::GEAR,
        "-" => ic::DIVIDER,
        _ => return own_pen(id).map(|p| match p.0 {
            Tool::Highlighter => ic::HIGHLIGHTER,
            Tool::Pencil => ic::PENCIL_SIMPLE,
            _ => if p.1 == Brush::Brush { ic::PAINT_BRUSH } else { ic::PEN },
        }),
    })
}

const BRUSHES: [(Brush, &str); 5] = [(Brush::Fountain, "fountain"), (Brush::Ball, "ball"), (Brush::Brush, "brush"), (Brush::Pencil, "pencil"), (Brush::Highlighter, "highlighter")];

/// A pen kept with its colour and width: `ink:ball:1f63c4:1.8`.
fn own_pen(id: &str) -> Option<(Tool, Brush, Preset)> {
    let mut f = id.strip_prefix("ink:")?.split(':');
    let (b, c, w) = (f.next()?, u32::from_str_radix(f.next()?, 16).ok()?, f.next()?.parse::<f32>().ok()?);
    let b = BRUSHES.iter().find(|x| x.1 == b)?.0;
    let tool = match b {
        Brush::Pencil => Tool::Pencil,
        Brush::Highlighter => Tool::Highlighter,
        _ => Tool::Pen,
    };
    Some((tool, b, Preset { color: [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255], width: w.is_finite().then_some(w.clamp(0.3, 60.0))? }))
}

fn pen_id(b: Brush, p: Preset) -> Option<String> {
    let [r, g, bl, _] = p.color;
    BRUSHES.iter().find(|x| x.0 == b).map(|x| format!("ink:{}:{r:02x}{g:02x}{bl:02x}:{:.1}", x.1, p.width))
}

/// The known parts of a slot; a newer version may have written others.
fn parts(slot: &str) -> Vec<&str> {
    slot.split('+').filter(|x| picture(x).is_some()).collect()
}

#[derive(Default)]
pub struct DockState {
    /// Entry last used in each group.
    last: HashMap<String, String>,
    /// The bar as it was drawn last.
    rect: Option<Rect>,
    /// Where it is being dragged.
    held: Option<Pos2>,
    /// The window for arranging the bar.
    pub edit: bool,
    /// The slot being changed there.
    pick: Option<usize>,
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
        let bar = self.dock.rect.map_or(56.0, |r| r.width().min(r.height())) + 14.0;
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
        // Everything must fit along the side, whatever the size of the window: smaller buttons first,
        // then more than one row.
        let slots = self.slots();
        let room = if up { view.height() } else { view.width() } - 40.0;
        let long = |s: &String, b: f32| if s == "-" { 8.0 } else { b + 1.0 };
        let end = |b: f32| if self.recorder.is_some() { 2.0 * b + 4.0 } else { 0.0 };
        let total = |b: f32| slots.iter().map(|s| long(s, b)).sum::<f32>() + 0.5 * b + 12.0 + end(b);
        let want = 42.0 * self.s.cfg.dock_size.clamp(0.7, 1.6);
        let small = want.min(32.0);
        let mut b = want;
        while b > small && total(b) > room {
            b -= 0.5;
        }
        let mut rows: Vec<Vec<String>> = vec![vec![]];
        let mut at_x = 0.5 * b + 12.0 + end(b);
        for s in &slots {
            if at_x + long(s, b) > room && rows.last().is_some_and(|r| !r.is_empty()) {
                rows.push(vec![]);
                at_x = 12.0;
            }
            at_x += long(s, b);
            if let Some(r) = rows.last_mut() {
                r.push(s.clone());
            }
        }
        let bar = Area::new(egui::Id::unique(("dock", up))).order(Order::Middle).fixed_pos(at).pivot(pivot).show(ctx, |ui| {
            self.frame(&t).show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(1.0);
                let mut run = vec![];
                let mut line = |ui: &mut Ui, i: usize| {
                    if i == 0 {
                        self.grip(ui, b, view);
                    }
                    for s in &rows[i] {
                        self.slot(ui, b, s, &mut run);
                    }
                    if i == 0 {
                        self.stop_button(ui, b, &mut run);
                    }
                };
                if up {
                    ui.horizontal_top(|ui| (0..rows.len()).for_each(|i| drop(ui.vertical(|ui| line(ui, i)))));
                } else {
                    ui.vertical(|ui| (0..rows.len()).for_each(|i| drop(ui.horizontal(|ui| line(ui, i)))));
                }
                for c in run {
                    self.press(ctx, &c);
                }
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

    /// What stands on the bar, in order.
    fn slots(&self) -> Vec<String> {
        let v = self.s.cfg.bar.clone().unwrap_or_else(|| usual(&[]));
        v.into_iter().filter(|s| !parts(s).is_empty()).collect()
    }

    fn name(&self, id: &str) -> String {
        if let Some((_, _, p)) = own_pen(id) {
            return format!("{} {:.1} pt", self.s.t("ปากกาของฉัน", "My pen"), p.width);
        }
        match id {
            "wand" => self.s.t("ตัวช่วยจัดเส้นและแปลงลายมือ", "Figures, neat writing and conversion").into(),
            "more" => self.s.t("เพิ่มเติม", "More").into(),
            "-" => self.s.t("เส้นคั่น", "Divider").into(),
            _ => command(id).map(|c| self.tip(c)).unwrap_or_default(),
        }
    }

    fn lit(&self, id: &str) -> bool {
        let tab = self.open.and_then(|i| self.tabs.get(i));
        if let Some((t, b, p)) = own_pen(id) {
            return self.s.tool == t && self.s.preset(t) == p && (t != Tool::Pen || self.s.pen_brush == b);
        }
        match id {
            "ruler" => tab.is_some_and(|t| t.ruler.is_some()),
            "bookmark" => tab.is_some_and(|t| t.nb.pages[t.cur].bookmarked),
            "geometry" => self.s.cfg.help() == Help::Figures,
            "neat" | "wand" => self.s.cfg.help() == Help::Everything,
                        "sidebar" => self.panel.is_some(),
            "record" => self.recorder.is_some(),
            "tools" => self.dock.edit,
            "share" => crate::share::on(),
            _ => tool_of(id) == Some(self.s.tool),
        }
    }

    /// Do what a button stands for.
    fn press(&mut self, ctx: &Context, id: &str) {
        if let Some((t, b, p)) = own_pen(id) {
            self.s.set_preset(t, p);
            if t == Tool::Pen {
                self.s.pen_brush = b;
            }
            let c = match t { Tool::Pencil => Cmd::Pencil, Tool::Highlighter => Cmd::Highlighter, _ => Cmd::Pen };
            self.cmd(ctx, c);
        } else if let Some(c) = command(id) {
            self.cmd(ctx, c);
        }
    }

    fn shows(&self, part: &str) -> bool {
        !self.s.cfg.dock_hide.iter().any(|x| x == part)
    }

    fn cell(&self, ui: &mut Ui, b: f32, id: &str, on: bool, more: bool) -> Response {
        let r = look::tool_sized(ui, picture(id).unwrap_or(ic::X), on, &self.name(id), b);
        self.dress(ui, r.rect, id, on, more);
        r
    }

    /// The colour of a pen, and the mark of a button that holds more.
    fn dress(&self, ui: &Ui, r: Rect, id: &str, on: bool, more: bool) {
        let t = look::theme(ui.ctx());
        let (p, b) = (ui.painter(), r.width());
        // What the pen would leave on this page.
        let color = match (own_pen(id), tool_of(id)) {
            (Some((tool, _, p)), _) => Some(if tool == Tool::Highlighter { p.color } else { crate::render::ink_on(p.color, self.page_dark()) }).map(|c| Color32::from_rgb(c[0], c[1], c[2])),
            (_, Some(tool @ (Tool::Pen | Tool::Pencil | Tool::Highlighter | Tool::Shape | Tool::Tape))) => Some(self.nib(tool, self.page_dark())),
            _ => None,
        };
        if let Some(c) = color {
            let h = own_pen(id).map_or(3.0, |p| (p.2.width * 1.3).clamp(2.0, 6.0));
            p.rect_filled(Rect::from_center_size(r.center_bottom() - vec2(0.0, b * 0.12), vec2(b * 0.42, h)), 1.5, c);
        }
        if more {
            let c = r.right_bottom() - vec2(b * 0.1, b * 0.1);
            p.add(Shape::convex_polygon(vec![c, c - vec2(5.0, 0.0), c - vec2(0.0, 5.0)], if on { t.accent } else { t.dim }, epaint::Stroke::NONE));
        }
    }

    fn grip(&mut self, ui: &mut Ui, b: f32, view: Rect) {
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        let up = self.upright();
        let (r, grip) = ui.allocate_exact_size(if up { vec2(b, b * 0.5) } else { vec2(b * 0.5, b) }, Sense::click_and_drag());
        ui.painter().text(r.center(), Align2::CENTER_CENTER, if up { ic::GRIP_H } else { ic::GRIP_V }, FontId::new(b * 0.42, FontFamily::Name("line".into())), if grip.hovered() { t.accent } else { t.dim });
        let tip = self.s.t("ลากไปไว้ซ้าย ขวา บน หรือล่าง · คลิกเพื่อซ่อนหรือแสดงสีและขนาด · คลิกขวาเพื่อจัดปุ่ม", "Drag to any side · click to hide or show colours and widths · right-click to arrange the buttons");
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
        if grip.secondary_clicked() {
            self.dock.edit = true;
        }
        if self.dock.held.is_none() {
            grip.on_hover_cursor(CursorIcon::Grab).on_hover_text(tip);
        }
    }

    fn slot(&mut self, ui: &mut Ui, b: f32, s: &str, run: &mut Vec<String>) {
        if s == "-" {
            line(ui, self.upright(), b);
            return;
        }
        let v = parts(s);
        let on = v.iter().copied().find(|x| self.lit(x));
        if let Some(x) = on {
            self.dock.last.insert(s.into(), x.into());
        }
        let shown = on.or_else(|| v.iter().copied().find(|x| self.dock.last.get(s).is_some_and(|l| l == x))).unwrap_or(v[0]);
        let menus = matches!(shown, "wand" | "more");
        // Pens are picked in the bar beside, so their button simply takes the pen up.
        let pens = v.iter().all(|x| matches!(*x, "pen" | "pencil")) && self.s.cfg.dock_options && self.shows("brushes");
        let more = v.len() > 1 && !pens;
        let r = ui.push_id(s, |ui| {
            let ok = self.open.and_then(|i| self.tabs.get(i)).is_some_and(|t| match shown {
                "undo" => t.hist.can_undo(),
                "redo" => t.hist.can_redo(),
                "delete" | "duplicate" => t.sel.is_some(),
                _ => true,
            });
            ui.add_enabled_ui(ok || more, |ui| self.cell(ui, b, shown, on.is_some(), more)).inner
        }).inner;
        if r.secondary_clicked() {
            self.dock.edit = true;
            self.dock.pick = self.slots().iter().position(|x| x == s);
        }
        if more {
            Popup::menu(&r).align(self.fly()).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for x in &v {
                        let r = self.cell(ui, 46.0, x, self.lit(x), false);
                        if matches!(*x, "wand" | "more") {
                            self.menu(&r, x, run);
                        } else if r.clicked() {
                            self.dock.last.insert(s.into(), x.to_string());
                            run.push(x.to_string());
                            ui.close();
                        }
                    }
                });
            });
        } else if menus {
            self.menu(&r, shown, run);
        } else if r.clicked() {
            if on.is_some() && tool_of(shown).is_some() {
                self.s.cfg.dock_options = !self.s.cfg.dock_options;
                self.s.cfg_dirty = true;
            }
            run.push(shown.into());
        }
    }

    fn menu(&mut self, r: &Response, id: &str, run: &mut Vec<String>) {
        let mut v = vec![];
        Popup::menu(r).align(self.fly()).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| if id == "wand" { self.wand_menu(ui, &mut v) } else { self.more_menu(ui, &mut v) });
        run.extend(v.into_iter().map(|c| self::id(c).to_string()));
    }

    /// While recording there is always a way to stop.
    fn stop_button(&mut self, ui: &mut Ui, b: f32, run: &mut Vec<String>) {
        let t = look::theme(ui.ctx());
        if let Some((r, _)) = &self.recorder {
            let (level, time) = (r.level(), clock(r.ms()));
            if look::tool_sized(ui, ic::STOP, true, &self.tip(Cmd::Record), b).clicked() {
                run.push("record".into());
            }
            let (r, _) = ui.allocate_exact_size(vec2(b, if self.upright() { 20.0 } else { b }), Sense::hover());
            ui.painter().text(r.center(), Align2::CENTER_CENTER, time, FontId::proportional(12.5), t.danger);
            ui.painter().rect_filled(Rect::from_min_size(r.left_bottom() - vec2(0.0, 4.0), vec2(r.width() * level.clamp(0.05, 1.0), 3.0)), 1.5, t.danger);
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
            for (h, g, tip) in [(Help::Nothing, ic::PEN, l("เก็บเส้นไว้ตามที่เขียน", "Keep ink exactly as written")), (Help::Figures, ic::COMPASS, l("โหมดเรขาคณิต: เส้นตรง สามเหลี่ยม สี่เหลี่ยม วงกลม เส้นโค้ง จัดให้ทันทีที่ยกปากกา ไม่แปลงตัวหนังสือ", "Geometry: lines, triangles, rectangles, circles and curves become exact as you lift the pen; writing stays")), (Help::Everything, ic::WAND, l("สวยอัตโนมัติ: หยุดเขียนครู่หนึ่งแล้วแปลงตัวหนังสือ สมการ และรูปให้ · Ctrl+Z เอาลายมือเดิมกลับ", "Neat writing: pause and words, formulas and figures are converted · Ctrl+Z brings your ink back"))] {
                if look::tool_sized(ui, g, c.help() == h, tip, 52.0).clicked() {
                    c.set_help(h);
                }
            }
            look::sep(ui);
            flip(ui, &mut c.level, ic::LEVEL, l("ช่วยให้เขียนตรงบรรทัด", "Keep writing level"));
            flip(ui, &mut c.hold_to_shape, ic::SHAPES, l("ค้างปากกาไว้เพื่อแปลงเป็นรูปทรง แล้วลากต่อเพื่อปรับขนาด", "Hold the pen still to make a figure, then pull it to size"));
        });
        ui.horizontal(|ui| {
            ui.add_enabled_ui(c.help() == Help::Everything, |ui| {
                for (v, n, tip) in [(0, ic::STRICT_LOW, l("แปลงทุกอย่างที่อ่านได้ชัด", "Convert whatever reads clearly")), (1, ic::STRICT_MID, l("แปลงเมื่อเป็นคำที่มีจริงเท่านั้น", "Convert only real words")), (2, ic::STRICT_HIGH, l("แปลงเมื่อเป็นประโยค ตั้งแต่สองคำขึ้นไป", "Convert only sentences of two words or more"))] {
                    if look::tool(ui, n, c.strict == v, tip).clicked() {
                        c.strict = v;
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            ui.add_enabled_ui(c.help() == Help::Everything, |ui| {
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
        ui.spacing_mut().item_spacing = Vec2::splat(3.0);
        let marked = self.open.and_then(|i| self.tabs.get(i)).is_some_and(|t| t.nb.pages[t.cur].bookmarked);
        let rec = self.recorder.is_some();
        let v: [&[(Cmd, &str, bool)]; 2] = [
            &[(Cmd::Find, ic::MAGNIFYING_GLASS, false), (Cmd::Bookmark, ic::BOOKMARK_SIMPLE, marked), (Cmd::Record, if rec { ic::STOP } else { ic::MICROPHONE }, rec), (Cmd::Import, ic::DOWNLOAD_SIMPLE, false), (Cmd::Export, ic::EXPORT, false)],
            &[(Cmd::Present, ic::PRESENTATION, false), (Cmd::Fullscreen, ic::ARROWS_OUT, false), (Cmd::Share, ic::EYE, crate::share::on())],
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
                    for (c, g) in [(Cmd::Paper, ic::FILE), (Cmd::Print, ic::PRINTER), (Cmd::Rename, ic::NOTE_PENCIL)] {
                        if look::tool(ui, g, false, &self.tip(c)).clicked() {
                            run.push(c);
                            ui.close();
                        }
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
        if look::entry(ui, ic::SLIDERS, self.s.t("จัดแถบเครื่องมือ…", "Arrange the tool bar…")) {
            self.dock.edit = true;
            ui.close();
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
                if matches!(tool, Tool::Pen | Tool::Pencil) && self.shows("brushes") {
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
                if self.shows("colors") {
                    self.colors(ui, tool);
                    gap(ui, self.upright());
                }
                if self.shows("widths") {
                    self.widths(ui, tool);
                }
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
                let r = ui.add(Slider::new(&mut self.s.cfg.laser_hold, 0.5..=10.0).show_value(false));
                self.s.cfg_dirty |= r.changed();
                r.on_hover_text(format!("{} {:.1} s", self.s.t("เขียนต่อได้เรื่อย ๆ · หายพร้อมกันเมื่อยกปากกานานเกิน", "Keep adding to it · it all goes once the pen is away for"), self.s.cfg.laser_hold));
            }
            Tool::Hand | Tool::Image => {}
        }
    }
}

impl App {
    /// The window in which everything on the bar can be added, moved, grouped and taken away.
    pub fn tools_ui(&mut self, ctx: &Context) {
        if !self.dock.edit {
            return;
        }
        let mut open = true;
        let was = self.slots();
        let mut v = was.clone();
        let t = look::theme(ctx);
        let title = self.s.t("จัดแถบเครื่องมือ", "Arrange the tool bar");
        Window::new(title).open(&mut open).collapsible(false).resizable(false).pivot(Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).show(ctx, |ui| {
            let w = 560.0f32.min(ctx.content_rect().width() - 60.0);
            ui.set_width(w);
            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
            ui.label(RichText::new(self.s.t("ลากเพื่อย้าย · วางทับกันเพื่อรวมเป็นปุ่มเดียว · ลากออกนอกกรอบเพื่อเอาออก", "Drag to move · drop on another to share a button · drag out to remove")).small().color(t.dim));
            self.strip(ui, w, &mut v);
            ui.horizontal(|ui| self.slot_actions(ui, &mut v));
            ui.separator();
            ScrollArea::vertical().max_height((ctx.content_rect().height() - 330.0).max(120.0)).auto_shrink([false, true]).show(ui, |ui| {
                for (th, en, ids) in SHELF {
                    ui.label(RichText::new(self.s.t(th, en)).small().color(t.dim));
                    ui.horizontal_wrapped(|ui| {
                        for id in ids {
                            let has = v.iter().position(|s| parts(s).contains(id));
                            if self.cell(ui, 40.0, id, has.is_some(), false).clicked() {
                                match has {
                                    Some(i) => {
                                        take(&mut v, i, id);
                                        self.dock.pick = None;
                                    }
                                    None => self.insert(&mut v, id.to_string()),
                                }
                            }
                        }
                    });
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                if look::tool(ui, ic::DIVIDER, false, self.s.t("เพิ่มเส้นคั่น", "Add a divider")).clicked() {
                    self.insert(&mut v, "-".into());
                }
                let tool = self.s.tool;
                let brush = match tool { Tool::Pencil => Brush::Pencil, Tool::Highlighter => Brush::Highlighter, _ => self.s.pen_brush };
                let kept = pen_id(brush, self.s.preset(if matches!(tool, Tool::Pencil | Tool::Highlighter) { tool } else { Tool::Pen }));
                if let Some(p) = kept {
                    let r = look::tool(ui, picture(&p).unwrap_or(ic::PEN), false, self.s.t("เพิ่มปากกาที่ถืออยู่ พร้อมสีและขนาดนี้ เป็นปุ่มของตัวเอง", "Add the pen in hand, with this colour and width, as a button"));
                    self.dress(ui, r.rect, &p, false, false);
                    ui.painter().text(r.rect.right_top() + vec2(-9.0, 9.0), Align2::CENTER_CENTER, ic::PLUS, FontId::new(13.0, FontFamily::Name("line".into())), t.accent);
                    if r.clicked() && !v.contains(&p) {
                        self.insert(&mut v, p);
                    }
                }
                look::sep(ui);
                for (id, g, th, en) in [("brushes", ic::PEN_NIB, "แสดงชนิดปากกาในแถบสี", "Show the kinds of pen beside the colours"), ("colors", ic::PALETTE, "แสดงสี", "Show colours"), ("widths", ic::SLIDERS, "แสดงขนาดเส้น", "Show widths")] {
                    let on = self.shows(id);
                    if look::tool(ui, g, on, self.s.t(th, en)).clicked() {
                        if on { self.s.cfg.dock_hide.push(id.into()) } else { self.s.cfg.dock_hide.retain(|x| x != id) }
                        self.s.cfg_dirty = true;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(format!("{}  {}", ic::ARROW_COUNTER_CLOCKWISE, self.s.t("กลับเป็นค่าเริ่มต้น", "Back to the usual"))).clicked() {
                        v = usual(&[]);
                        self.dock.pick = None;
                        self.s.cfg.bar = None;
                        self.s.cfg.dock_hide.clear();
                        self.s.cfg_dirty = true;
                    }
                });
            });
        });
        if v != was {
            self.s.cfg.bar = if v == usual(&[]) { None } else { Some(v) };
            self.s.cfg_dirty = true;
        }
        if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.dock.edit = false;
            self.dock.pick = None;
        }
    }

    /// Put something after the picked slot, or at the end.
    fn insert(&mut self, v: &mut Vec<String>, s: String) {
        let at = self.dock.pick.map_or(v.len(), |i| (i + 1).min(v.len()));
        v.insert(at, s);
        self.dock.pick = Some(at);
    }

    /// The bar laid out large, to be rearranged by dragging.
    fn strip(&mut self, ui: &mut Ui, w: f32, v: &mut Vec<String>) {
        const B: f32 = 44.0;
        let t = look::theme(ui.ctx());
        let per = ((w - 12.0) / B).floor().max(1.0) as usize;
        let rows = v.len().max(1).div_ceil(per);
        let (area, _) = ui.allocate_exact_size(vec2(w, rows as f32 * B + 12.0), Sense::hover());
        ui.painter().rect_filled(area, 10.0, ui.visuals().extreme_bg_color);
        let place = |i: usize| Rect::from_min_size(area.min + vec2(6.0 + (i % per) as f32 * B, 6.0 + (i / per) as f32 * B), Vec2::splat(B));
        let mut dropped = None;
        for (i, s) in v.iter().enumerate() {
            let r = place(i);
            let p = parts(s);
            let resp = ui.interact(r, ui.scope_id().with(("slot", i)), Sense::click_and_drag());
            let on = self.dock.pick == Some(i);
            ui.painter().rect(r.shrink(2.0), 9.0, if on { t.soft } else { t.card }, epaint::Stroke::new(1.0, if on { t.accent } else { t.line }), StrokeKind::Inside);
            let held = resp.dragged();
            let c = if held { t.dim.gamma_multiply(0.4) } else if on { t.accent } else { t.ink };
            ui.painter().text(r.center(), Align2::CENTER_CENTER, picture(p[0]).unwrap_or(""), FontId::new(B * 0.5, FontFamily::Name("line".into())), c);
            self.dress(ui, r.shrink(2.0), p[0], on, p.len() > 1);
            let name = p.iter().map(|x| self.name(x)).collect::<Vec<_>>().join(" + ");
            resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &name));
            if resp.clicked() {
                self.dock.pick = if on { None } else { Some(i) };
            }
            let Some(at) = resp.interact_pointer_pos().filter(|_| held || resp.drag_stopped()) else {
                resp.on_hover_cursor(CursorIcon::Grab).on_hover_text(name);
                continue;
            };
            let to = landing(v, i, at, area, &place);
            if resp.drag_stopped() {
                dropped = Some((i, to));
            } else {
                let fg = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, egui::Id::unique("held-tool")));
                match to {
                    Landing::Gap(g) => {
                        let q = place(g.min(v.len() - 1));
                        let x = if g < v.len() { q.left() } else { q.right() };
                        fg.vline(x, q.y_range().shrink(3.0), epaint::Stroke::new(3.0, t.accent));
                    }
                    Landing::With(j) => drop(fg.rect_stroke(place(j).shrink(1.0), 9.0, epaint::Stroke::new(2.5, t.accent), StrokeKind::Inside)),
                    Landing::Out => {}
                }
                let out = to == Landing::Out;
                fg.circle(at, 23.0, if out { t.danger } else { t.card }, epaint::Stroke::new(1.0, t.line));
                fg.text(at, Align2::CENTER_CENTER, if out { ic::TRASH } else { picture(p[0]).unwrap_or("") }, FontId::new(22.0, FontFamily::Name("line".into())), if out { Color32::WHITE } else { t.accent });
            }
        }
        if let Some((i, to)) = dropped {
            self.dock.pick = move_slot(v, i, to);
        }
    }

    /// The same without dragging, and what a shared button holds.
    fn slot_actions(&mut self, ui: &mut Ui, v: &mut Vec<String>) {
        let i = self.dock.pick.filter(|i| *i < v.len());
        let s = i.map(|i| v[i].clone()).unwrap_or_default();
        let has = |on: bool| i.is_some() && on;
        let at = i.unwrap_or(0);
        let mut go = None;
        for (g, on, to, th, en) in [
            (ic::ARROW_LEFT, has(at > 0), Landing::Gap(at.saturating_sub(1)), "ย้ายไปก่อนหน้า", "Move back"),
            (ic::ARROW_RIGHT, has(at + 1 < v.len()), Landing::Gap(at + 2), "ย้ายไปถัดไป", "Move on"),
            (ic::GROUP, has(at > 0 && s != "-" && v[at.saturating_sub(1)] != "-"), Landing::With(at.saturating_sub(1)), "รวมกับปุ่มก่อนหน้า", "Share a button with the one before"),
            (ic::TRASH, i.is_some(), Landing::Out, "เอาออกจากแถบ", "Take off the bar"),
        ] {
            if ui.add_enabled_ui(on, |ui| look::tool(ui, g, false, self.s.t(th, en))).inner.clicked() {
                go = Some(to);
            }
        }
        if let (Some(i), Some(to)) = (i, go) {
            self.dock.pick = move_slot(v, i, to);
            return;
        }
        let p = parts(&s);
        if let Some(i) = i.filter(|_| p.len() > 1) {
            look::sep(ui);
            ui.label(look::icon(ic::UNGROUP, 18.0).color(look::theme(ui.ctx()).dim)).on_hover_text(self.s.t("คลิกเพื่อแยกออกเป็นปุ่มของตัวเอง", "Click one to give it a button of its own"));
            for x in &p {
                if self.cell(ui, 38.0, x, false, false).clicked() {
                    take(v, i, x);
                    v.insert(i + 1, x.to_string());
                    self.dock.pick = Some(i + 1);
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Landing {
    /// Before the slot with this number.
    Gap(usize),
    With(usize),
    Out,
}

fn landing(v: &[String], i: usize, at: Pos2, area: Rect, place: &impl Fn(usize) -> Rect) -> Landing {
    if !area.expand(24.0).contains(at) {
        return Landing::Out;
    }
    let Some(j) = (0..v.len()).min_by(|a, b| place(*a).distance_sq_to_pos(at).total_cmp(&place(*b).distance_sq_to_pos(at))) else { return Landing::Gap(0) };
    let r = place(j);
    let x = (at.x - r.left()) / r.width();
    if j != i && (0.3..0.7).contains(&x) && v[i] != "-" && v[j] != "-" {
        Landing::With(j)
    } else {
        Landing::Gap(if x < 0.5 { j } else { j + 1 })
    }
}

/// Returns where the slot is now.
fn move_slot(v: &mut Vec<String>, i: usize, to: Landing) -> Option<usize> {
    let s = v.remove(i);
    match to {
        Landing::Out => None,
        Landing::Gap(g) => {
            let g = if g > i { g - 1 } else { g }.min(v.len());
            v.insert(g, s);
            Some(g)
        }
        Landing::With(j) => {
            let j = if j > i { j - 1 } else { j };
            v[j] = format!("{}+{s}", v[j]);
            Some(j)
        }
    }
}

/// Take one tool out of a slot, and the slot with it if nothing is left.
fn take(v: &mut Vec<String>, i: usize, id: &str) {
    let rest: Vec<&str> = v[i].split('+').filter(|x| *x != id).collect();
    if rest.is_empty() {
        v.remove(i);
    } else {
        v[i] = rest.join("+");
    }
}

fn id(c: Cmd) -> &'static str {
    Cmd::ALL.iter().find(|x| x.0 == c).map_or("", |x| x.1)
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
    fn every_command_can_stand_on_the_bar() {
        let shelf: Vec<&str> = SHELF.iter().flat_map(|s| s.2.iter().copied()).collect();
        for c in Cmd::ALL.iter().filter(|c| !matches!(c.0, Cmd::Redo2 | Cmd::ZoomIn2)) {
            assert!(picture(c.1).is_some() && shelf.contains(&c.1), "{}", c.1);
        }
        assert!(shelf.iter().chain(USUAL.iter().filter(|s| !s.contains('+'))).all(|x| picture(x).is_some()));
    }

    #[test]
    fn the_bar_can_be_rearranged() {
        let mut v = usual(&["ruler".into(), "pencil".into()]);
        assert!(v.contains(&"pen".into()) && v.contains(&"pencil".into()) && v.contains(&"shape+graph".into()) && v.contains(&"ruler".into()));
        let n = v.len();
        assert_eq!(move_slot(&mut v, 0, Landing::Gap(2)), Some(1));
        assert_eq!(v[..2], ["redo", "undo"]);
        assert_eq!(move_slot(&mut v, 1, Landing::With(0)), Some(0));
        assert_eq!((v[0].as_str(), v.len()), ("redo+undo", n - 1));
        take(&mut v, 0, "redo");
        assert_eq!(v[0], "undo");
        while !v.is_empty() {
            move_slot(&mut v, 0, Landing::Out);
        }
        assert_eq!(parts("pen+from-the-future"), ["pen"]);
        assert!(parts("ink:ball:zz:1").is_empty() && parts("ink:ball:102030:NaN").is_empty());
        let p = Preset { color: [31, 99, 196, 255], width: 1.8 };
        assert_eq!(own_pen(&pen_id(Brush::Ball, p).unwrap()), Some((Tool::Pen, Brush::Ball, p)));
    }

    #[test]
    fn the_bar_goes_to_the_nearest_side() {
        let v = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 500.0));
        assert_eq!(nearest(v, pos2(20.0, 250.0)), Dock::Left);
        assert_eq!(nearest(v, pos2(990.0, 200.0)), Dock::Right);
        assert_eq!(nearest(v, pos2(500.0, 30.0)), Dock::Top);
        assert_eq!(nearest(v, pos2(480.0, 480.0)), Dock::Bottom);
    }
}
