//! Tab strip, toolbars, page panel and dialogs around the writing surface.

use crate::{
    art,
    app::{App, Cmd, Element, Dest, ExportDlg, Job, Msg, NewDlg, Panel, SIZES, Tool},
    audio::Player,
    canvas::color_image,
    hwr::What,
    icons as ic, library,
    model::*,
    render::{Assets, Scene},
    store,
    sys::{self, Lang, Look},
    text, ui as look,
};
use crate::model::{Rgba, Stroke};
use eframe::egui::{self, Rect, *};
use std::{
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
};

/// Tool bar order; what does not fit moves into "More" from the end.
const TOOLS: [(Cmd, Tool, &str, &str); 12] = [
    (Cmd::Pen, Tool::Pen, "ปากกา", "Pen"),
    (Cmd::Pencil, Tool::Pencil, "ดินสอ", "Pencil"),
    (Cmd::Highlighter, Tool::Highlighter, "ไฮไลต์", "Marker"),
    (Cmd::Eraser, Tool::Eraser, "ยางลบ", "Eraser"),
    (Cmd::Lasso, Tool::Lasso, "เลือก", "Lasso"),
    (Cmd::Shape, Tool::Shape, "รูปทรง", "Shapes"),
    (Cmd::Text, Tool::Text, "พิมพ์", "Text"),
    (Cmd::Hand, Tool::Hand, "เลื่อน", "Pan"),
    (Cmd::Image, Tool::Image, "รูปภาพ", "Image"),
    (Cmd::Elements, Tool::Elements, "สติกเกอร์", "Stickers"),
    (Cmd::Tape, Tool::Tape, "เทปปิด", "Tape"),
    (Cmd::Laser, Tool::Laser, "เลเซอร์", "Laser"),
];

const PAPER_NAMES: [(&str, &str); 12] = [
    ("เปล่า", "Blank"),
    ("เส้นบรรทัด", "Ruled"),
    ("บรรทัดแคบ", "Narrow ruled"),
    ("จุด", "Dotted"),
    ("ตาราง", "Grid"),
    ("กราฟ", "Graph"),
    ("ไอโซเมตริก", "Isometric"),
    ("คอร์เนลล์", "Cornell"),
    ("ลีกัล", "Legal pad"),
    ("โน้ตดนตรี", "Music"),
    ("สิ่งที่ต้องทำ", "To-do"),
    ("รายสัปดาห์", "Weekly"),
];

fn scene(items: Vec<Arc<Item>>, bg: Option<Background>, size: [f32; 2], dir: PathBuf) -> Scene {
    Scene { size, bg, items: Arc::new(items), hide: Arc::default(), assets: Assets::new(dir), dark: false, night: false }
}

fn shape(pts: &[(f32, f32)], color: Rgba, width: f32, fill: Option<Rgba>) -> Arc<Item> {
    let pts = pts.iter().map(|p| Pt { x: p.0, y: p.1, p: 0.5, t: 0 }).collect();
    Item::new(Kind::Stroke(Stroke { brush: Brush::Shape, color, width, fill, dashed: false, pts, at: 0 }))
}

/// Built-in stickers followed by the user's own.
pub fn elements() -> Vec<Element> {
    let note = |fill: Rgba| {
        vec![Item::new(Kind::Text(Text {
            pos: [10.0, 10.0],
            width: 150.0,
            text: "โน้ต\n\n\n".into(),
            font: "Mali".into(),
            size: 16.0,
            color: [40, 44, 52, 255],
            bold: false,
            underline: false,
            align: 0,
            fill: Some(fill),
        }))]
    };
    let round = |r: f32, n: usize| -> Vec<(f32, f32)> {
        (0..=n).map(|i| (i as f32 / n as f32 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| (40.0 + c * r, 40.0 + s * r)).collect()
    };
    let star: Vec<(f32, f32)> = (0..=10)
        .map(|i| {
            let (s, c) = (i as f32 * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2).sin_cos();
            let r = if i % 2 == 0 { 36.0 } else { 15.0 };
            (40.0 + c * r, 40.0 + s * r)
        })
        .collect();
    let (red, green, blue, gold) = ([206, 52, 58, 255], [22, 140, 96, 255], [31, 99, 196, 255], [240, 170, 30, 255]);
    let mut v: Vec<Vec<Arc<Item>>> = vec![
        note([255, 236, 150, 255]),
        note([200, 232, 214, 255]),
        note([250, 208, 214, 255]),
        vec![shape(&star, gold, 1.5, Some([255, 214, 80, 255]))],
        vec![shape(&round(34.0, 40), green, 3.0, None), shape(&[(24.0, 42.0), (36.0, 54.0), (58.0, 28.0)], green, 5.0, None)],
        vec![shape(&round(34.0, 40), red, 3.0, None), shape(&[(28.0, 28.0), (52.0, 52.0)], red, 5.0, None), shape(&[(52.0, 28.0), (28.0, 52.0)], red, 5.0, None)],
        vec![shape(&[(6.0, 40.0), (110.0, 40.0)], blue, 3.0, None), shape(&[(92.0, 28.0), (110.0, 40.0), (92.0, 52.0)], blue, 3.0, None)],
        vec![shape(&[(10.0, 10.0), (170.0, 10.0), (170.0, 70.0), (10.0, 70.0), (10.0, 10.0)], blue, 2.0, Some([31, 99, 196, 30]))],
        vec![shape(&[(20.0, 10.0), (20.0, 130.0)], [24, 28, 36, 255], 1.6, None), shape(&[(10.0, 120.0), (190.0, 120.0)], [24, 28, 36, 255], 1.6, None), shape(&[(15.0, 18.0), (20.0, 10.0), (25.0, 18.0)], [24, 28, 36, 255], 1.6, None), shape(&[(182.0, 115.0), (190.0, 120.0), (182.0, 125.0)], [24, 28, 36, 255], 1.6, None)],
    ];
    let mut out: Vec<Element> = v.drain(..).map(|items| Element { items, file: None, tex: None }).collect();
    let mut files: Vec<PathBuf> = std::fs::read_dir(sys::elements_dir()).map(|r| r.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect()).unwrap_or_default();
    files.sort();
    for f in files {
        if let Some(items) = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<Vec<Arc<Item>>>(&b).ok()) {
            out.push(Element { items, file: Some(f), tex: None });
        }
    }
    out
}

/// "1-3, 7" to page numbers counted from zero. Empty means every page.
pub fn parse_range(s: &str, n: usize) -> Option<Vec<usize>> {
    if s.trim().is_empty() {
        return Some((0..n).collect());
    }
    let mut v = Vec::new();
    for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        let (a, b): (usize, usize) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
        if a == 0 || b < a || b > n {
            return None;
        }
        v.extend(a - 1..b);
    }
    (!v.is_empty()).then_some(v)
}

/// Hand a file to the system's default program.
pub fn open_external(p: &std::path::Path) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    let mut c = std::process::Command::new("xdg-open");
    #[cfg(target_os = "macos")]
    let mut c = std::process::Command::new("open");
    #[cfg(windows)]
    let mut c = std::process::Command::new("explorer");
    let mut child = c.arg(p).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

impl App {
    pub fn save_element(&mut self, items: Vec<Arc<Item>>) {
        let dir = sys::elements_dir();
        let b = crate::ink::bounds(&items);
        let items: Vec<_> = items.iter().map(|i| i.shifted(8.0 - b.x0, 8.0 - b.y0)).collect();
        let r = (|| -> std::io::Result<PathBuf> {
            std::fs::create_dir_all(dir.join("assets"))?;
            if let Some(t) = self.open.and_then(|i| self.tabs.get(i)) {
                for i in &items {
                    if let Kind::Picture(p) = &i.kind {
                        std::fs::copy(t.assets.path(&p.asset), dir.join("assets").join(&p.asset))?;
                    }
                }
            }
            let f = dir.join(format!("{:013}.json", now_ms()));
            store::write_atomic(&f, &serde_json::to_vec(&items)?)?;
            Ok(f)
        })();
        match r {
            Ok(f) => {
                self.elements.push(Element { items, file: Some(f), tex: None });
                self.s.toast(self.s.t("เก็บเป็นสติกเกอร์แล้ว", "Saved to elements"));
            }
            Err(e) => self.s.fail(e.to_string()),
        }
    }

    // ------------------------------------------------------------ bars

    pub fn top_bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        egui::Panel::top("tabs").exact_size(52.0).frame(Frame::new().fill(t.bar).inner_margin(Margin::symmetric(8, 4))).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if look::tool(ui, ic::HOUSE, self.open.is_none(), &self.tip(Cmd::Library)).clicked() {
                    self.switch(None);
                }
                let mut close = None;
                let mut go = None;
                let room = (ui.available_width() - 260.0).max(120.0);
                let w = (room / self.tabs.len().max(1) as f32 - 4.0).clamp(64.0, 200.0);
                for (i, tab) in self.tabs.iter().enumerate() {
                    let on = self.open == Some(i);
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
                    let title = tab.title();
                    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &title));
                    let p = ui.painter().with_clip_rect(r);
                    p.rect_filled(r, 9.0, if on { t.soft } else if resp.hovered() { t.accent.gamma_multiply(0.08) } else { Color32::TRANSPARENT });
                    let c = look::COVERS[tab.nb.cover as usize % look::COVERS.len()];
                    p.rect_filled(Rect::from_center_size(r.left_center() + vec2(14.0, 0.0), vec2(8.0, 14.0)), 2.0, Color32::from_rgb(c[0], c[1], c[2]));
                    p.with_clip_rect(r.with_max_x(r.right() - 28.0)).text(r.left_center() + vec2(26.0, 0.0), Align2::LEFT_CENTER, &title, FontId::proportional(15.0), t.ink);
                    let x = Rect::from_center_size(r.right_center() - vec2(15.0, 0.0), vec2(22.0, 22.0));
                    let xr = ui.interact(x, resp.id.with("x"), Sense::click()).on_hover_text(self.tip(Cmd::CloseTab));
                    if xr.hovered() {
                        ui.painter().rect_filled(x, 6.0, t.line);
                    }
                    ui.painter().text(x.center(), Align2::CENTER_CENTER, ic::X, FontId::proportional(12.0), t.dim);
                    if xr.clicked() || resp.middle_clicked() {
                        close = Some(i);
                    } else if resp.on_hover_text(title).clicked() {
                        go = Some(i);
                    }
                }
                if look::tool(ui, ic::PLUS, false, &self.tip(Cmd::NewNote)).clicked() {
                    self.new_dlg = Some(NewDlg::default());
                }
                if let Some(i) = go {
                    self.switch(Some(i));
                }
                if let Some(i) = close {
                    self.close_tab(i);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if look::tool(ui, ic::GEAR, self.settings, &self.tip(Cmd::Settings)).clicked() {
                        self.settings = !self.settings;
                    }
                    if look::tool(ui, if t.dark { ic::SUN } else { ic::MOON }, false, &self.tip(Cmd::Dark)).clicked() {
                        self.cmd(&ctx, Cmd::Dark);
                    }
                    if self.restart {
                        if look::primary(ui, self.s.t("เปิดใหม่เพื่ออัปเดต", "Restart to update")).clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                    } else if let Some(n) = &self.installing {
                        ui.spinner();
                        ui.label(format!("{:.0} MB", n.load(Ordering::Relaxed) as f32 / 1_048_576.0));
                    } else if let Some(r) = &self.release {
                        let l = format!("{} {}", self.s.t("อัปเดต", "Update to"), r.version);
                        let b = look::primary(ui, l).on_hover_text(&r.notes);
                        if b.clicked() {
                            if sys::self_updatable() {
                                self.install_update(&ctx);
                            } else {
                                self.s.toast(self.s.t("ติดตั้งผ่านตัวจัดการแพ็กเกจ ให้อัปเดตจากที่นั่น", "Installed by a package manager; update it there"));
                            }
                        }
                    }
                });
            });
        });
    }

    pub fn editor(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        if !self.present {
            let f = Frame::new().fill(t.bar).inner_margin(Margin::symmetric(8, 3));
            if self.s.cfg.toolbar_bottom {
                egui::Panel::bottom("tools").exact_size(136.0).frame(f).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    self.option_row(ui);
                    self.tool_row(ui);
                });
            } else {
                egui::Panel::top("tools").exact_size(136.0).frame(f).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    self.tool_row(ui);
                    self.option_row(ui);
                });
            }
            if self.panel.is_some() {
                egui::Panel::left("pages").exact_size(228.0).resizable(false).frame(Frame::new().fill(t.bar).inner_margin(8)).show(ui, |ui| self.side_panel(ui));
            }
        }
        CentralPanel::no_frame().show(ui, |ui| {
            if let Some(tab) = self.open.and_then(|i| self.tabs.get_mut(i)) {
                tab.show(ui, &mut self.s);
            }
            self.overlays(ui);
        });
    }

    fn tool_row(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        let mut run: Vec<Cmd> = vec![];
        let Some(tab) = self.open.and_then(|i| self.tabs.get(i)) else { return };
        let (undo, redo, marked) = (tab.hist.can_undo(), tab.hist.can_redo(), tab.nb.pages[tab.cur].bookmarked);
        ui.horizontal(|ui| {
            ui.set_height(78.0);
            ui.spacing_mut().item_spacing.x = 2.0;
            for (c, g, on) in [(Cmd::Sidebar, ic::SIDEBAR_SIMPLE, self.panel.is_some())] {
                if look::tool(ui, g, on, &self.tip(c)).clicked() {
                    run.push(c);
                }
            }
            look::sep(ui);
            for (c, g, on) in [(Cmd::Undo, ic::ARROW_U_UP_LEFT, undo), (Cmd::Redo, ic::ARROW_U_UP_RIGHT, redo)] {
                if ui.add_enabled_ui(on, |ui| look::tool(ui, g, false, &self.tip(c))).inner.clicked() {
                    run.push(c);
                }
            }
            // As many big tools as fit; the others wait behind "More".
            let all = TOOLS;
            let room = ui.available_width() - 2.0 * 44.0 - if self.recorder.is_some() { 130.0 } else { 12.0 };
            let w = (room / 8.0).clamp(56.0, 74.0);
            let n = ((room / w) as usize).saturating_sub(1).clamp(7, all.len());
            let shown = if n == all.len() { n } else { n.min(all.len() - 1) };
            let used = (shown + (shown < all.len()) as usize) as f32 * (w + 2.0);
            let mid = ui.max_rect().center().x - used / 2.0;
            ui.add_space((mid - ui.cursor().left()).clamp(2.0, (ui.available_width() - used - 100.0).max(2.0)));
            let dark = self.page_dark();
            for (c, tool, th, en) in &all[..shown] {
                let on = self.s.tool == *tool;
                let ink = self.nib(*tool, dark);
                let r = art::tile(ui, vec2(w, 76.0), on, self.s.t(th, en), &self.tip(*c), |p, r| art::tool(p, r, *tool, ink, on, &t));
                if r.clicked() {
                    run.push(*c);
                }
            }
            if shown < all.len() {
                let hidden = all[shown..].iter().find(|x| x.1 == self.s.tool);
                let m = match hidden {
                    Some((_, tool, th, en)) => {
                        let ink = self.nib(*tool, dark);
                        art::tile(ui, vec2(w, 76.0), true, self.s.t(th, en), self.s.t("เครื่องมืออื่น", "More tools"), |p, r| art::tool(p, r, *tool, ink, true, &t))
                    }
                    None => art::icon_tile(ui, vec2(w, 76.0), false, ic::SQUARES_FOUR, self.s.t("เพิ่มเติม", "More"), self.s.t("เครื่องมืออื่น", "More tools")),
                };
                Popup::menu(&m).show(|ui| {
                    ui.horizontal(|ui| {
                        for (c, tool, th, en) in &all[shown..] {
                            let on = self.s.tool == *tool;
                            let ink = self.nib(*tool, dark);
                            if art::tile(ui, vec2(84.0, 84.0), on, self.s.t(th, en), &self.tip(*c), |p, r| art::tool(p, r, *tool, ink, on, &t)).clicked() {
                                run.push(*c);
                                ui.close();
                            }
                        }
                    });
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let m = look::tool(ui, ic::DOTS_THREE, false, self.s.t("เพิ่มเติม", "More"));
                Popup::menu(&m).show(|ui| {
                    let size = vec2(98.0, 78.0);
                    let mut extra = 0;
                    Grid::new("more").spacing([4.0, 4.0]).show(ui, |ui| {
                        let v = [
                            (Some(Cmd::Find), ic::MAGNIFYING_GLASS, "ค้นหา", "Search"),
                            (Some(Cmd::Bookmark), ic::BOOKMARK_SIMPLE, "คั่นหน้า", "Bookmark"),
                            (Some(Cmd::Record), if self.recorder.is_some() { ic::STOP } else { ic::MICROPHONE }, "อัดเสียง", "Record"),
                            (None, ic::NOTEBOOK, "เปลี่ยนกระดาษ", "Paper"),
                            (Some(Cmd::Convert), ic::MAGIC_WAND, "แปลงข้อความ", "To text"),
                            (Some(Cmd::Math), ic::FUNCTION, "แปลงสมการ", "To math"),
                            (Some(Cmd::Import), ic::DOWNLOAD_SIMPLE, "นำเข้า", "Import"),
                            (Some(Cmd::Export), ic::EXPORT, "ส่งออก", "Export"),
                            (None, ic::PRINTER, "พิมพ์", "Print"),
                            (Some(Cmd::Present), ic::PRESENTATION, "นำเสนอ", "Present"),
                            (Some(Cmd::Fullscreen), ic::ARROWS_OUT, "เต็มจอ", "Full screen"),
                            (None, ic::PENCIL_SIMPLE, "เปลี่ยนชื่อ", "Rename"),
                        ];
                        for (i, (c, g, th, en)) in v.into_iter().enumerate() {
                            let name = self.s.t(th, en);
                            let on = match c {
                                Some(Cmd::Bookmark) => marked,
                                Some(Cmd::Record) => self.recorder.is_some(),
                                _ => false,
                            };
                            if art::icon_tile(ui, size, on, g, name, &c.map_or(name.to_string(), |c| self.tip(c))).clicked() {
                                match c {
                                    Some(c) => run.push(c),
                                    None => extra = i,
                                }
                                ui.close();
                            }
                            if i % 4 == 3 {
                                ui.end_row();
                            }
                        }
                    });
                    match extra {
                        3 => self.template_dlg = Some(NewDlg::default()),
                        8 => self.print(&ctx),
                        11 => {
                            if let Some(t) = self.open.and_then(|i| self.tabs.get(i)) {
                                self.lib.rename = Some((t.path.clone(), t.title()));
                            }
                        }
                        _ => {}
                    }
                    let h = self.s.cfg.horizontal;
                    if look::checkmark(ui, h, self.s.t("เลื่อนหน้าแนวนอน", "Scroll pages sideways")) {
                        self.s.cfg.horizontal = !h;
                        self.s.cfg_dirty = true;
                        run.push(Cmd::ZoomFit);
                        ui.close();
                    }
                });
                if look::tool(ui, ic::FILE_PLUS, false, &self.tip(Cmd::AddPage)).clicked() {
                    run.push(Cmd::AddPage);
                }
                if self.recorder.is_some() && look::tool(ui, ic::STOP, true, &self.tip(Cmd::Record)).clicked() {
                    run.push(Cmd::Record);
                }
                if let Some((r, _)) = &self.recorder {
                    ui.label(RichText::new(clock(r.ms())).color(t.danger));
                    let (b, _) = ui.allocate_exact_size(vec2(5.0, 22.0), Sense::hover());
                    ui.painter().rect_filled(b.with_min_y(b.bottom() - 22.0 * r.level().clamp(0.05, 1.0)), 2.0, t.danger);
                }
            });
        });
        for c in run {
            self.cmd(&ctx, c);
        }
    }

    /// Is the current page shown dark?
    fn page_dark(&self) -> bool {
        self.open.and_then(|i| self.tabs.get(i)).and_then(|t| t.nb.pages.get(t.cur)).is_some_and(|p| crate::render::page_dark(&p.bg, self.s.night))
    }

    /// Colour a tool writes in, as it will look on the page.
    fn nib(&self, tool: Tool, dark: bool) -> Color32 {
        let c = self.s.preset(tool).color;
        let c = if matches!(tool, Tool::Highlighter | Tool::Tape) { c } else { crate::render::ink_on(c, dark) };
        Color32::from_rgb(c[0], c[1], c[2])
    }

    fn option_row(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let tool = self.s.tool;
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            ui.spacing_mut().item_spacing.x = 3.0;
            // Start the row at its measured centre from the previous frame.
            let id = ui.scope_id().with(("opt-w", tool.key()));
            let w: f32 = ctx.data(|d| d.get_temp(id)).unwrap_or(0.0);
            ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
            let x0 = ui.cursor().left();
            self.options(ui, tool);
            let now = ui.min_rect().right() - x0;
            if (now - w).abs() > 1.0 {
                ctx.data_mut(|d| d.insert_temp(id, now));
                ctx.request_repaint();
            }
        });
    }

    fn colors(&mut self, ui: &mut Ui, tool: Tool) {
        let mut p = self.s.preset(tool);
        let old = p;
        let dark = self.page_dark();
        for (i, c) in self.s.cfg.colors.clone().into_iter().enumerate() {
            let shown = if matches!(tool, Tool::Highlighter | Tool::Tape) { c } else { crate::render::ink_on(c, dark) };
            let r = look::swatch(ui, shown, p.color == c).on_hover_text(self.s.t("คลิกขวาเพื่อแก้สี", "Right-click to change this colour"));
            if r.clicked() {
                p.color = c;
            }
            r.context_menu(|ui| {
                let mut x = Color32::from_rgb(c[0], c[1], c[2]);
                if color_picker::color_picker_color32(ui, &mut x, color_picker::Alpha::Opaque) {
                    self.s.cfg.colors[i] = [x.r(), x.g(), x.b(), 255];
                    p.color = self.s.cfg.colors[i];
                }
                if self.s.cfg.colors.len() > 2 && look::entry(ui, ic::TRASH, self.s.t("เอาสีนี้ออก", "Remove this colour")) {
                    self.s.cfg.colors.remove(i);
                    self.s.cfg_dirty = true;
                }
            });
        }
        let add = look::tool(ui, ic::PLUS, false, self.s.t("สีเพิ่มเติม", "More colours"));
        Popup::menu(&add).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            let mut x = Color32::from_rgb(p.color[0], p.color[1], p.color[2]);
            if color_picker::color_picker_color32(ui, &mut x, color_picker::Alpha::Opaque) {
                p.color = [x.r(), x.g(), x.b(), 255];
            }
            if !self.s.cfg.colors.contains(&p.color) && self.s.cfg.colors.len() < 12 && ui.button(self.s.t("เก็บไว้ในแถบสี", "Keep in the colour bar")).clicked() {
                self.s.cfg.colors.push(p.color);
                self.s.cfg_dirty = true;
            }
        });
        if (p.color, p.width) != (old.color, old.width) {
            self.s.set_preset(tool, p);
        }
    }

    fn widths(&mut self, ui: &mut Ui, tool: Tool) {
        let t = look::theme(ui.ctx());
        let mut p = self.s.preset(tool);
        let mut ws = self.s.cfg.widths.get(tool.key()).copied().unwrap_or(tool.default_widths());
        let max = if tool == Tool::Highlighter { 40.0 } else { 16.0 };
        for i in 0..3 {
            let on = (ws[i] - p.width).abs() < 0.01;
            let (r, resp) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::click());
            ui.painter().rect_filled(r.shrink(2.0), 8.0, if on { t.soft } else if resp.hovered() { t.accent.gamma_multiply(0.1) } else { Color32::TRANSPARENT });
            let h = (ws[i] * if max > 20.0 { 0.6 } else { 2.0 }).clamp(1.5, 20.0);
            ui.painter().rect_filled(Rect::from_center_size(r.center(), vec2(26.0, h)), h / 2.0, if on { t.accent } else { t.ink });
            resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, format!("{:.1} pt", ws[i])));
            let resp = resp.on_hover_text(format!("{:.1} pt — {}", ws[i], self.s.t("คลิกซ้ำเพื่อปรับ", "click again to adjust")));
            if resp.clicked() && !on {
                p.width = ws[i];
                self.s.set_preset(tool, p);
            }
            let open = (resp.clicked() && on).then_some(SetOpenCommand::Toggle);
            Popup::from_response(&resp).open_memory(open).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                if ui.add(Slider::new(&mut ws[i], 0.3..=max).logarithmic(true).suffix(" pt").fixed_decimals(1)).changed() {
                    p.width = ws[i];
                    self.s.cfg.widths.insert(tool.key().into(), ws);
                    self.s.set_preset(tool, p);
                }
            });
        }
        if ws.iter().all(|w| (w - p.width).abs() >= 0.01) {
            ui.label(RichText::new(format!("{:.1} pt", p.width)).small().color(t.dim));
        }
    }

    fn options(&mut self, ui: &mut Ui, tool: Tool) {
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        let chip = |ui: &mut Ui, on: bool, l: &str| ui.add(Button::selectable(on, l).min_size(vec2(0.0, 40.0))).clicked();
        match tool {
            Tool::Pen | Tool::Pencil | Tool::Highlighter | Tool::Shape => {
                if tool == Tool::Pen {
                    for (b, th, en) in [(Brush::Fountain, "หมึกซึม", "Fountain"), (Brush::Ball, "ลูกลื่น", "Ball"), (Brush::Brush, "พู่กัน", "Brush")] {
                        let on = self.s.pen_brush == b;
                        let c = self.nib(tool, self.page_dark());
                        let (r, resp) = ui.allocate_exact_size(vec2(58.0, 44.0), Sense::click());
                        let resp = resp.on_hover_text(self.s.t(th, en));
                        let p = ui.painter();
                        p.rect_filled(r.shrink(1.0), 10.0, if on { t.soft } else if resp.hovered() { t.accent.gamma_multiply(0.1) } else { Color32::TRANSPARENT });
                        // The line as it will look, on a scrap of the paper it goes on.
                        art::sample(p, Rect::from_center_size(r.center() - vec2(0.0, 7.0), vec2(38.0, 18.0)), b, if self.page_dark() == t.dark { c } else { t.ink });
                        p.text(r.center_bottom() - vec2(0.0, 9.0), Align2::CENTER_CENTER, self.s.t(th, en), FontId::proportional(11.5), if on { t.accent } else { t.dim });
                        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, self.s.t(th, en)));
                        if resp.clicked() {
                            self.s.pen_brush = b;
                        }
                    }
                    look::sep(ui);
                }
                self.colors(ui, tool);
                look::sep(ui);
                self.widths(ui, tool);
                if matches!(tool, Tool::Pen | Tool::Pencil) {
                    look::sep(ui);
                    let (neat, level) = (self.s.cfg.neat, self.s.cfg.level);
                    let l = format!("{} {}", ic::MAGIC_WAND, self.s.t("สวยอัตโนมัติ", "Neat"));
                    if ui.add(Button::selectable(neat, l).min_size(vec2(0.0, 40.0))).on_hover_text(self.s.t("หยุดเขียนครู่หนึ่ง แล้วตัวหนังสือ ตัวเลข สมการ และรูปเรขาคณิตจะสวยขึ้นเอง\nกด Ctrl+Z เพื่อเอาลายมือเดิมกลับ", "Pause for a moment and words, numbers, formulas and figures become neat.\nCtrl+Z brings your ink back")).clicked() {
                        self.cmd(&ctx, Cmd::Neat);
                    }
                    let l = format!("{} {}", ic::ROWS, self.s.t("ตรงบรรทัด", "Level"));
                    if ui.add(Button::selectable(level, l).min_size(vec2(0.0, 40.0))).on_hover_text(self.s.t("แสดงเส้นนำ และดึงตัวที่ลอยขึ้นหรือตกลงกลับมาอยู่ในบรรทัดเดียวกัน", "Shows a guide and brings letters that drift up or down back onto one line")).clicked() {
                        self.s.cfg.level = !level;
                        self.s.cfg_dirty = true;
                    }
                }
                if tool == Tool::Shape {
                    look::sep(ui);
                    if chip(ui, self.s.shape_fill, self.s.t("ระบายพื้น", "Fill")) {
                        self.s.shape_fill = !self.s.shape_fill;
                    }
                    if chip(ui, self.s.shape_dashed, self.s.t("เส้นประ", "Dashed")) {
                        self.s.shape_dashed = !self.s.shape_dashed;
                    }
                }
            }
            Tool::Eraser => {
                ui.add(Slider::new(&mut self.s.eraser_size, 6.0..=80.0).show_value(false));
                let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                ui.painter().circle_stroke(r.center(), (self.s.eraser_size / 2.0).min(17.0), epaint::Stroke::new(1.5, t.dim));
                look::sep(ui);
                if chip(ui, self.s.erase_whole, self.s.t("ลบทั้งเส้น", "Whole stroke")) {
                    self.s.erase_whole = !self.s.erase_whole;
                }
                if chip(ui, self.s.erase_hl_only, self.s.t("เฉพาะไฮไลต์", "Highlighter only")) {
                    self.s.erase_hl_only = !self.s.erase_hl_only;
                }
                if chip(ui, self.s.eraser_once, self.s.t("ลบแล้วกลับไปปากกา", "Return to pen after")) {
                    self.s.eraser_once = !self.s.eraser_once;
                }
                look::sep(ui);
                if ui.button(self.s.t("ล้างหน้านี้", "Clear page")).clicked()
                    && let Some(tab) = self.open.and_then(|i| self.tabs.get_mut(i))
                    && !tab.nb.pages[tab.cur].items().is_empty()
                {
                    tab.put(tab.cur, vec![]);
                    self.s.toast(self.s.t("ล้างแล้ว กด Ctrl+Z เพื่อเอากลับ", "Cleared. Press Ctrl+Z to bring it back"));
                }
            }
            Tool::Lasso => {
                for (b, th, en) in [(false, "วาดรอบ", "Freehand"), (true, "กรอบ", "Rectangle")] {
                    if chip(ui, self.s.lasso_box == b, self.s.t(th, en)) {
                        self.s.lasso_box = b;
                    }
                }
                look::sep(ui);
                for (i, (th, en)) in [("ลายมือ", "Handwriting"), ("ไฮไลต์", "Highlighter"), ("ข้อความและรูป", "Text and images")].into_iter().enumerate() {
                    if chip(ui, self.s.lasso_kinds[i], self.s.t(th, en)) {
                        self.s.lasso_kinds[i] = !self.s.lasso_kinds[i];
                    }
                }
                look::sep(ui);
                if ui.button(format!("{} {}", ic::MAGIC_WAND, self.s.t("แปลงลายมือ", "To text"))).clicked() {
                    self.start_convert(&ctx, What::Text);
                }
                if ui.button(format!("{} {}", ic::FUNCTION, self.s.t("แปลงสมการ", "To math"))).clicked() {
                    self.start_convert(&ctx, What::Math);
                }
            }
            Tool::Text => self.text_options(ui),
            Tool::Tape => {
                self.colors(ui, tool);
                look::sep(ui);
                ui.label(RichText::new(self.s.t("ลากเพื่อปิดคำตอบ แตะเทปเพื่อเปิดดู", "Drag to cover an answer, tap the tape to reveal it")).color(t.dim));
            }
            Tool::Elements => self.element_strip(ui),
            Tool::Laser => {
                ui.label(RichText::new(self.s.t("ชี้หรือวาด เส้นจะจางหายไปเอง", "Point or draw; the trail fades by itself")).color(t.dim));
            }
            Tool::Hand | Tool::Image => {
                ui.label(RichText::new(self.s.t("ลากเพื่อเลื่อน แตะเทปเพื่อเปิดดู", "Drag to move, tap a tape to reveal it")).color(t.dim));
            }
        }
    }

    fn text_options(&mut self, ui: &mut Ui) {
        let mut p = self.s.preset(Tool::Text);
        let before = p.color;
        self.colors(ui, Tool::Text);
        p = self.s.preset(Tool::Text);
        look::sep(ui);
        let cfg = &mut self.s.cfg;
        let Some(tab) = self.open.and_then(|i| self.tabs.get_mut(i)) else { return };
        let (mut font, mut size) = match &tab.edit {
            Some(e) => (e.text.font.clone(), e.text.size),
            None => (cfg.text_font.clone(), cfg.text_size),
        };
        ComboBox::from_id_salt("font").selected_text(RichText::new(&font).family(FontFamily::Name(font.as_str().into()))).width(150.0).show_ui(ui, |ui| {
            for f in &text::FACES[..text::TEXT_FONTS] {
                ui.selectable_value(&mut font, f.name.into(), RichText::new(format!("{}  กขค", f.name)).family(FontFamily::Name(f.name.into())).size(16.0));
            }
        });
        ui.add(DragValue::new(&mut size).range(6.0..=200.0).speed(0.3).suffix(" pt").max_decimals(1));
        if font != cfg.text_font || size != cfg.text_size {
            (cfg.text_font, cfg.text_size) = (font.clone(), size);
            self.s.cfg_dirty = true;
        }
        let Some(e) = &mut tab.edit else { return };
        (e.text.font, e.text.size) = (font, size);
        if p.color != before {
            e.text.color = p.color;
        }
        look::sep(ui);
        let x = &mut e.text;
        if look::tool(ui, ic::TEXT_B, x.bold, "Bold").clicked() {
            x.bold = !x.bold;
        }
        if look::tool(ui, ic::TEXT_UNDERLINE, x.underline, "Underline").clicked() {
            x.underline = !x.underline;
        }
        for (n, g) in [ic::TEXT_ALIGN_LEFT, ic::TEXT_ALIGN_CENTER, ic::TEXT_ALIGN_RIGHT].into_iter().enumerate() {
            if look::tool(ui, g, x.align as usize == n, "").clicked() {
                x.align = n as u8;
            }
        }
        for f in [None, Some([255, 236, 150, 255]), Some([200, 232, 214, 255]), Some([250, 208, 214, 255])] {
            if look::swatch(ui, f.unwrap_or([255; 4]), x.fill == f).clicked() {
                x.fill = f;
            }
        }
    }

    fn element_strip(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        let (mut put, mut del) = (None, None);
        for (i, e) in self.elements.iter_mut().enumerate() {
            let tex = e.tex.get_or_insert_with(|| {
                let b = crate::ink::bounds(&e.items).grow(4.0);
                let sc = scene(e.items.clone(), None, [b.x1, b.y1], sys::elements_dir());
                let k = 72.0 / b.w().max(b.h()).max(1.0);
                let pm = sc.raster(k, [b.x0 * k, b.y0 * k], (b.w() * k).ceil() as u16, (b.h() * k).ceil() as u16);
                ctx.load_texture("element", color_image(&pm), TextureOptions::LINEAR)
            });
            let (r, resp) = ui.allocate_exact_size(vec2(40.0, 38.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r, 8.0, t.soft);
            }
            let s = tex.resolution_vec2() * (34.0 / tex.resolution_vec2().max_elem());
            ui.painter().image(tex.id(), Rect::from_center_size(r.center(), s), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            if resp.clicked() {
                put = Some(e.items.clone());
            }
            if e.file.is_some() {
                resp.context_menu(|ui| {
                    if look::entry(ui, ic::TRASH, self.s.t("เอาออก", "Remove")) {
                        del = Some(i);
                    }
                });
            }
        }
        if let Some(v) = put
            && let Some(tab) = self.open.and_then(|i| self.tabs.get_mut(i))
        {
            let [w, h] = tab.nb.pages[tab.cur].size;
            tab.paste_from(&v, &sys::elements_dir(), Some((tab.cur, (w / 2.0, h / 3.0))));
            self.s.pick_tool(Tool::Lasso);
        }
        if let Some(i) = del {
            let e = self.elements.remove(i);
            if let Some(f) = e.file {
                let _ = std::fs::remove_file(f);
            }
        }
    }

    // ------------------------------------------------------------ side panel

    fn side_panel(&mut self, ui: &mut Ui) {
        let Some(panel) = self.panel else { return };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (p, g, l) in [
                (Panel::Pages, ic::SQUARES_FOUR, self.s.t("หน้า", "Pages")),
                (Panel::Outline, ic::LIST_BULLETS, self.s.t("สารบัญ", "Outline")),
                (Panel::Bookmarks, ic::BOOKMARK_SIMPLE, self.s.t("ที่คั่น", "Bookmarks")),
                (Panel::Audio, ic::MICROPHONE, self.s.t("เสียง", "Audio")),
            ] {
                if look::tool(ui, g, panel == p, l).clicked() {
                    self.panel = Some(p);
                }
            }
        });
        ui.add_space(4.0);
        match panel {
            Panel::Pages => self.page_list(ui, false),
            Panel::Bookmarks => self.page_list(ui, true),
            Panel::Outline => self.outline(ui),
            Panel::Audio => self.audio_list(ui),
        }
    }

    fn page_list(&mut self, ui: &mut Ui, marked: bool) {
        enum Op {
            Go(usize),
            Insert(usize),
            Copy(usize),
            Delete(usize),
            Move(usize, usize),
            Mark(usize),
            Heading(usize),
            Paper(usize),
            Import(usize),
        }
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        let mut op = None;
        let s = &self.s;
        let Some(tab) = self.open.and_then(|i| self.tabs.get_mut(i)) else { return };
        let ids: Vec<usize> = (0..tab.nb.pages.len()).filter(|i| !marked || tab.nb.pages[*i].bookmarked).collect();
        if ids.is_empty() {
            ui.label(RichText::new(s.t("ยังไม่มีหน้าที่คั่นไว้", "No bookmarked pages")).color(t.dim));
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for i in ids {
                let [pw, ph] = tab.nb.pages[i].extent();
                let w = 168.0f32.min(210.0 * pw / ph);
                let h = w * ph / pw;
                let (cell, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h + 30.0), Sense::click_and_drag());
                if !ui.is_rect_visible(cell) {
                    continue;
                }
                tab.load(i);
                let page = &tab.nb.pages[i];
                let (id, rev) = (page.id, page.rev * 2 + s.night as u64);
                if let Some(rx) = tab.thumb_rx.get(&id)
                    && let Ok((r, img)) = rx.try_recv()
                {
                    tab.thumbs.insert(id, (r, ctx.load_texture("thumb", img, TextureOptions::LINEAR)));
                    tab.thumb_rx.remove(&id);
                }
                let have = tab.thumbs.get(&id);
                // Refresh once the writer pauses, not after every stroke.
                let stale = have.is_none_or(|x| x.0 != rev);
                if stale && !tab.thumb_rx.contains_key(&id) && (have.is_none() || tab.changed.is_none()) && page.items.is_some() {
                    let mut sc = Scene::of(page, &tab.assets);
                    sc.night = s.night;
                    let (c, px) = (ctx.clone(), w * ctx.pixels_per_point());
                    tab.thumb_rx.insert(id, s.pool.ask(move || c.request_repaint(), move || (rev, color_image(&sc.whole(px)))));
                }
                let r = Rect::from_min_size(pos2(cell.center().x - w / 2.0, cell.top() + 4.0), vec2(w, h));
                let p = ui.painter();
                p.rect_filled(r, 3.0, if s.night { t.card } else { Color32::WHITE });
                if let Some((_, tex)) = tab.thumbs.get(&id) {
                    p.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                let on = tab.cur == i;
                p.rect_stroke(r.expand(1.0), 4.0, epaint::Stroke::new(if on { 2.5 } else { 1.0 }, if on { t.accent } else { t.line }), StrokeKind::Outside);
                p.text(pos2(r.center().x, r.bottom() + 5.0), Align2::CENTER_TOP, i + 1, FontId::proportional(12.0), if on { t.accent } else { t.dim });
                if tab.nb.pages[i].bookmarked {
                    p.text(r.right_top() + vec2(-4.0, -2.0), Align2::RIGHT_TOP, ic::BOOKMARK_SIMPLE, FontId::new(20.0, FontFamily::Name("fill".into())), t.danger);
                }
                resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, format!("{} {}", s.t("หน้า", "Page"), i + 1)));
                if resp.clicked() {
                    op = Some(Op::Go(i));
                }
                if !marked {
                    resp.dnd_set_drag_payload(i);
                    let below = ui.input(|x| x.pointer.hover_pos()).is_some_and(|p| p.y > r.center().y);
                    if resp.dnd_hover_payload::<usize>().is_some() {
                        let y = if below { cell.bottom() - 4.0 } else { cell.top() };
                        ui.painter().hline(cell.x_range(), y, epaint::Stroke::new(3.0, t.accent));
                    }
                    if let Some(from) = resp.dnd_release_payload::<usize>() {
                        op = Some(Op::Move(*from, i + below as usize));
                    }
                }
                resp.context_menu(|ui| {
                    for (g, l, o) in [
                        (ic::FILE_PLUS, s.t("แทรกหน้าก่อนหน้านี้", "Insert page before"), Op::Insert(i)),
                        (ic::FILE_PLUS, s.t("แทรกหน้าถัดไป", "Insert page after"), Op::Insert(i + 1)),
                        (ic::DOWNLOAD_SIMPLE, s.t("แทรก PDF / รูป…", "Insert PDF / image…"), Op::Import(i + 1)),
                        (ic::COPY, s.t("ทำสำเนาหน้า", "Duplicate page"), Op::Copy(i)),
                        (ic::BOOKMARK_SIMPLE, s.t("คั่น / เลิกคั่น", "Toggle bookmark"), Op::Mark(i)),
                        (ic::LIST_BULLETS, s.t("เพิ่มในสารบัญ…", "Add to outline…"), Op::Heading(i)),
                        (ic::NOTEBOOK, s.t("เปลี่ยนกระดาษ…", "Change paper…"), Op::Paper(i)),
                        (ic::TRASH, s.t("ลบหน้านี้", "Delete page"), Op::Delete(i)),
                    ] {
                        if look::entry(ui, g, l) {
                            op = Some(o);
                        }
                    }
                });
            }
        });
        let Some(op) = op else { return };
        let mut go = None;
        match op {
            Op::Go(i) => go = Some(i),
            Op::Insert(i) => {
                tab.hist.edit_pages(&mut tab.nb, |n| n.pages.insert(i, n.blank()));
                go = Some(i);
            }
            Op::Copy(i) => {
                tab.load(i);
                tab.hist.edit_pages(&mut tab.nb, |n| {
                    let mut p = n.pages[i].clone();
                    p.id = new_id();
                    p.set_items(p.items.clone().unwrap_or_default());
                    n.pages.insert(i + 1, p);
                });
                go = Some(i + 1);
            }
            Op::Delete(i) => {
                tab.load(i); // so undo can bring its ink back
                tab.hist.edit_pages(&mut tab.nb, |n| {
                    n.pages.remove(i);
                    if n.pages.is_empty() {
                        n.pages.push(n.blank());
                    }
                });
                go = Some(i.saturating_sub(1));
            }
            Op::Move(a, b) => {
                let b = if b > a { b - 1 } else { b };
                if a != b {
                    tab.hist.edit_pages(&mut tab.nb, |n| {
                        let p = n.pages.remove(a);
                        n.pages.insert(b.min(n.pages.len()), p);
                    });
                    go = Some(b);
                }
            }
            Op::Mark(i) => {
                let p = &mut tab.nb.pages[i];
                p.bookmarked = !p.bookmarked;
                tab.touch();
            }
            Op::Heading(i) => self.heading = Some((i, tab.nb.pages[i].heading.clone())),
            Op::Paper(i) => {
                tab.goto = Some(i);
                self.template_dlg = Some(NewDlg::default());
            }
            Op::Import(i) => self.pick_import(&ctx, Dest::Pages(i)),
        }
        if let (Some(i), Some(tab)) = (go, self.open.and_then(|i| self.tabs.get_mut(i))) {
            if !matches!(tab.nb.pages.get(i), None) {
                tab.goto = Some(i);
            }
            if tab.hist.can_undo() {
                tab.pages_changed();
            }
        }
    }

    fn outline(&mut self, ui: &mut Ui) {
        let t = look::theme(ui.ctx());
        let Some(tab) = self.open.and_then(|i| self.tabs.get_mut(i)) else { return };
        let v: Vec<(usize, String)> = tab.nb.pages.iter().enumerate().filter(|p| !p.1.heading.is_empty()).map(|(i, p)| (i, p.heading.clone())).collect();
        for (i, h) in &v {
            ui.horizontal(|ui| {
                let r = ui.add(Button::selectable(tab.cur == *i, h).truncate().min_size(vec2(170.0, 30.0)));
                ui.label(RichText::new((i + 1).to_string()).color(t.dim));
                if r.clicked() {
                    tab.goto = Some(*i);
                }
                if r.secondary_clicked() {
                    self.heading = Some((*i, h.clone()));
                }
            });
        }
        if v.is_empty() {
            ui.label(RichText::new(self.s.t("ตั้งหัวข้อให้หน้าสำคัญ แล้วกระโดดไปได้จากที่นี่", "Give important pages a heading and jump to them from here")).color(t.dim));
        }
        ui.add_space(6.0);
        if ui.button(format!("{}  {}", ic::PLUS, self.s.t("เพิ่มหน้านี้", "Add this page"))).clicked() {
            self.heading = Some((tab.cur, tab.nb.pages[tab.cur].heading.clone()));
        }
    }

    fn audio_list(&mut self, ui: &mut Ui) {
        let t = look::theme(ui.ctx());
        let Some(tab) = self.open.and_then(|i| self.tabs.get_mut(i)) else { return };
        if tab.nb.recordings.is_empty() {
            ui.label(RichText::new(self.s.t("อัดเสียงระหว่างจด แล้วเล่นย้อนดูว่าตอนนั้นเขียนอะไร", "Record while you write, then replay your ink with the sound")).color(t.dim));
        }
        let mut del = None;
        for (i, r) in tab.nb.recordings.iter_mut().enumerate() {
            Frame::new().fill(t.card).corner_radius(9).inner_margin(8).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let mine = self.player.as_ref().is_some_and(|p| p.asset == r.asset);
                    let playing = mine && self.player.as_ref().is_some_and(|p| p.playing);
                    if look::tool(ui, if playing { ic::PAUSE } else { ic::PLAY }, playing, self.s.t("เล่น / หยุด", "Play / pause")).clicked() {
                        if mine {
                            self.player.iter_mut().for_each(|p| p.toggle());
                        } else {
                            let p = std::fs::read(tab.assets.path(&r.asset)).map_err(|e| e.to_string()).and_then(|b| Player::open(&b, r.started, r.asset.clone()));
                            match p {
                                Ok(mut p) => {
                                    if !p.playing {
                                        p.toggle();
                                    }
                                    self.player = Some(p);
                                }
                                Err(e) => drop(self.tx.send(Msg::Text(e))),
                            }
                        }
                    }
                    ui.vertical(|ui| {
                        ui.add(TextEdit::singleline(&mut r.name).frame(Frame::NONE).desired_width(110.0));
                        ui.label(RichText::new(clock(r.ms)).small().color(t.dim));
                    });
                    if look::tool(ui, ic::TRASH, false, self.s.t("ลบเสียงนี้", "Delete recording")).clicked() {
                        del = Some(i);
                    }
                });
                if let Some(p) = self.player.as_ref().filter(|p| p.asset == r.asset) {
                    let mut at = p.ms() as f32 / 1000.0;
                    ui.spacing_mut().slider_width = 180.0;
                    if ui.add(Slider::new(&mut at, 0.0..=p.total() as f32 / 1000.0).show_value(false)).changed() {
                        p.seek((at * 1000.0) as u64);
                    }
                    ui.label(RichText::new(clock(p.ms())).small().color(t.dim));
                }
            });
        }
        if let Some(i) = del {
            // The sound file itself goes when the notebook is next opened.
            tab.nb.recordings.remove(i);
            tab.touch();
            self.player = None;
        }
    }

    // ------------------------------------------------------------ overlays

    fn overlays(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        let view = ui.max_rect();
        let mut run = None;
        if let Some(tab) = self.open.and_then(|i| self.tabs.get(i)) {
            let label = format!("{} / {}", tab.cur + 1, tab.nb.pages.len());
            let z = format!("{:.0}%", tab.zoom * 100.0);
            Area::new(egui::Id::unique("pager")).order(Order::Middle).fixed_pos(view.right_bottom() - vec2(16.0, 14.0)).pivot(Align2::RIGHT_BOTTOM).show(&ctx, |ui| {
                Frame::new().fill(t.card.gamma_multiply(0.95)).corner_radius(10).stroke(epaint::Stroke::new(1.0, t.line)).inner_margin(Margin::symmetric(4, 1)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if look::tool(ui, ic::CARET_LEFT, false, &self.tip(Cmd::PrevPage)).clicked() {
                            run = Some(Cmd::PrevPage);
                        }
                        ui.label(label);
                        if look::tool(ui, ic::CARET_RIGHT, false, &self.tip(Cmd::NextPage)).clicked() {
                            run = Some(Cmd::NextPage);
                        }
                        if !self.present {
                            look::sep(ui);
                            if look::tool(ui, ic::MINUS, false, &self.tip(Cmd::ZoomOut)).clicked() {
                                run = Some(Cmd::ZoomOut);
                            }
                            if ui.add(Button::new(z).frame_when_inactive(false)).on_hover_text(self.tip(Cmd::ZoomFit)).clicked() {
                                run = Some(Cmd::ZoomFit);
                            }
                            if look::tool(ui, ic::PLUS, false, &self.tip(Cmd::ZoomIn)).clicked() {
                                run = Some(Cmd::ZoomIn);
                            }
                        }
                    });
                });
            });
        }
        if let Some(c) = run {
            self.cmd(&ctx, c);
        }
        if let Some(mut q) = self.find.take() {
            let mut close = false;
            Area::new(egui::Id::unique("find")).order(Order::Middle).fixed_pos(view.left_top() + vec2(14.0, 12.0)).show(&ctx, |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(320.0);
                    ui.horizontal(|ui| {
                        let r = ui.add(TextEdit::singleline(&mut q).hint_text(self.s.t("ค้นหาในสมุดนี้", "Search this notebook")).desired_width(270.0).margin(Margin::symmetric(8, 7)));
                        if std::mem::take(&mut self.find_focus) {
                            r.request_focus();
                        }
                        close = look::tool(ui, ic::X, false, self.s.t("ปิด", "Close")).clicked() || ui.input(|i| i.key_pressed(Key::Escape));
                    });
                    let low = q.trim().to_lowercase();
                    if low.is_empty() {
                        return;
                    }
                    let Some(tab) = self.open.and_then(|i| self.tabs.get_mut(i)) else { return };
                    let hits: Vec<(usize, String)> = tab.nb.pages.iter().enumerate().filter_map(|(i, p)| library::snippet(&p.heading, &low).or_else(|| library::snippet(&p.index, &low)).map(|s| (i, s))).collect();
                    if hits.is_empty() {
                        ui.label(RichText::new(self.s.t("ไม่พบ", "Nothing found")).color(t.dim));
                    }
                    ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        for (i, s) in hits {
                            if ui.add(Button::selectable(tab.cur == i, format!("{}  ·  {s}", i + 1)).truncate().min_size(vec2(300.0, 30.0))).clicked() {
                                tab.goto = Some(i);
                            }
                        }
                    });
                });
            });
            if !close {
                self.find = Some(q);
            }
        }
        if self.s.debug_pen {
            let (b, d, a) = self.hub.with(|s| (s.backend, s.devices.join(", "), s.ambient_pressure));
            let last = self.s.samples.last().copied();
            let id = egui::Id::unique("pen-dbg");
            if let Some(l) = last {
                ctx.data_mut(|m| m.insert_temp(id, format!("x {:.1}  y {:.1}\npressure {:.3}\ndown {}  eraser {}  buttons {:02b}", l.pos.x, l.pos.y, l.p, l.down, l.eraser, l.buttons)));
            }
            let s: String = ctx.data(|m| m.get_temp(id)).unwrap_or_default();
            Area::new(egui::Id::unique("pen-debug")).order(Order::Middle).fixed_pos(view.left_bottom() + vec2(14.0, -14.0)).pivot(Align2::LEFT_BOTTOM).interactable(false).show(&ctx, |ui| {
                Frame::popup(ui.style()).show(ui, |ui| ui.label(RichText::new(format!("{b}\n{d}\nambient {a:?}\n{s}")).monospace()));
            });
        }
    }

    pub fn print(&mut self, ctx: &Context) {
        let Some(t) = self.open.and_then(|i| self.tabs.get(i)) else { return };
        let dir = std::env::temp_dir().join("lekha-print");
        let _ = std::fs::create_dir_all(&dir);
        let to = dir.join(format!("{}.pdf", store::safe_name(&t.title())));
        let n = t.nb.pages.len();
        self.run_export(ctx, to, Job::Print((0..n).collect()));
    }

    // ------------------------------------------------------------ dialogs

    pub fn dialogs(&mut self, ctx: &Context) {
        self.library_dialogs(ctx);
        if let Some((i, mut h)) = self.heading.take() {
            match library::name_dialog(ctx, self.s.t("หัวข้อในสารบัญ", "Outline heading"), self.s.t("ตกลง", "OK"), self.s.t("ยกเลิก", "Cancel"), &mut h) {
                None => self.heading = Some((i, h)),
                Some(false) => {}
                Some(true) => {
                    if let Some(t) = self.open.and_then(|x| self.tabs.get_mut(x))
                        && let Some(p) = t.nb.pages.get_mut(i)
                    {
                        p.heading = h.trim().into();
                        t.touch();
                    }
                }
            }
        }
        if self.template_dlg.is_some() {
            self.paper_dialog(ctx);
        }
        if self.export.is_some() {
            self.export_dialog(ctx);
        }
        if self.settings {
            self.settings_window(ctx);
        }
    }

    fn paper_picker(&self, ui: &mut Ui, d: &mut NewDlg) {
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        let ci = look::PAPER_COLORS.iter().position(|c| *c == d.color).unwrap_or(0) as u8;
        ui.horizontal(|ui| {
            for (endless, th, en, nth, nen) in [(false, "หน้ากระดาษ", "Pages", "เลื่อนสุดแล้วขึ้นหน้าใหม่ให้", "Scroll past the end for a new one"), (true, "ไม่รู้จบ", "Endless", "ขยายไปทางขวาและลงล่างได้เรื่อย ๆ", "Keeps growing right and down")] {
                let on = d.endless == endless;
                let (r, resp) = ui.allocate_exact_size(vec2(272.0, 64.0), Sense::click());
                let p = ui.painter();
                p.rect(r.shrink(1.0), 12.0, if on { t.soft } else { t.card }, epaint::Stroke::new(if on { 2.0 } else { 1.0 }, if on { t.accent } else { t.line }), StrokeKind::Inside);
                let m = r.left_center() + vec2(34.0, 0.0);
                let sheet = |c: Pos2, s: Vec2| {
                    p.rect(Rect::from_center_size(c, s), 2.0, if t.dark { t.desk } else { Color32::WHITE }, epaint::Stroke::new(1.5, t.accent), StrokeKind::Inside);
                };
                if endless {
                    sheet(m, vec2(38.0, 38.0));
                    for v in [vec2(1.0, 0.0), vec2(0.0, 1.0)] {
                        p.arrow(m - v * 4.0 + vec2(-4.0, -4.0) * (vec2(1.0, 1.0) - v), v * 19.0, epaint::Stroke::new(2.0, t.accent));
                    }
                } else {
                    sheet(m + vec2(6.0, -4.0), vec2(28.0, 38.0));
                    sheet(m + vec2(-4.0, 4.0), vec2(28.0, 38.0));
                }
                p.text(r.min + vec2(68.0, 21.0), Align2::LEFT_CENTER, self.s.t(th, en), FontId::proportional(17.0), t.ink);
                p.text(r.min + vec2(68.0, 44.0), Align2::LEFT_CENTER, self.s.t(nth, nen), FontId::proportional(12.0), t.dim);
                resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, self.s.t(th, en)));
                if resp.clicked() {
                    d.endless = endless;
                    if endless && !d.paper.endless() {
                        d.paper = Paper::Dotted;
                    }
                }
            }
        });
        Grid::new("papers").spacing([10.0, 8.0]).show(ui, |ui| {
            for (n, k) in Paper::ALL.into_iter().filter(|k| !d.endless || k.endless()).enumerate() {
                let n = if d.endless { Paper::ALL.iter().position(|x| *x == k).unwrap_or(n) } else { n };
                let tex = d.thumbs.entry((n as u8, ci)).or_insert_with(|| {
                    let pm = scene(vec![], Some(Background::Paper { kind: k, color: d.color }), [298.0, 392.0], PathBuf::new()).raster(0.6, [0.0; 2], 178, 235);
                    ctx.load_texture("paper", color_image(&pm), TextureOptions::LINEAR)
                });
                let id = tex.id();
                let (r, resp) = ui.allocate_exact_size(vec2(82.0, 124.0), Sense::click());
                let a = Rect::from_min_size(r.min + vec2(3.0, 3.0), vec2(76.0, 100.0));
                ui.painter().image(id, a, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                let on = d.paper == k;
                ui.painter().rect_stroke(a, 4.0, epaint::Stroke::new(if on { 2.5 } else { 1.0 }, if on { t.accent } else { t.line }), StrokeKind::Outside);
                let name = self.s.t(PAPER_NAMES[n].0, PAPER_NAMES[n].1);
                ui.painter().text(pos2(a.center().x, a.bottom() + 4.0), Align2::CENTER_TOP, name, FontId::proportional(12.0), if on { t.accent } else { t.ink });
                resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
                if resp.clicked() {
                    d.paper = k;
                }
                if n % 6 == 5 && !d.endless {
                    ui.end_row();
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(self.s.t("สีกระดาษ", "Paper colour"));
            for c in look::PAPER_COLORS {
                if look::swatch(ui, c, d.color == c).clicked() {
                    d.color = c;
                }
            }
            if d.endless {
                return;
            }
            ui.add_space(14.0);
            ui.label(self.s.t("ขนาด", "Size"));
            ComboBox::from_id_salt("size").selected_text(SIZES[d.size].0).width(110.0).show_ui(ui, |ui| {
                for (i, s) in SIZES.iter().enumerate() {
                    ui.selectable_value(&mut d.size, i, s.0);
                }
            });
            ui.checkbox(&mut d.landscape, self.s.t("แนวนอน", "Landscape"));
        });
    }

    pub fn new_dialog(&mut self, ctx: &Context) {
        let Some(mut d) = self.new_dlg.take() else { return };
        let (mut go, mut cancel) = (false, false);
        let m = look::modal(ctx, "new-note").show(ctx, |ui| {
            ui.set_width(556.0);
            ui.label(look::bold(self.s.t("สมุดใหม่", "New notebook")).size(20.0));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(52.0, 68.0), Sense::hover());
                look::cover(ui.painter(), r, d.cover, None);
                ui.vertical(|ui| {
                    let e = ui.add(TextEdit::singleline(&mut d.name).hint_text(self.s.t("ชื่อสมุด", "Notebook name")).desired_width(470.0).margin(Margin::symmetric(10, 8)));
                    if ctx.memory(|m| m.focused().is_none()) && !e.lost_focus() {
                        e.request_focus();
                    }
                    go = e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (i, c) in look::COVERS.iter().enumerate() {
                            if look::swatch(ui, [c[0], c[1], c[2], 255], d.cover as usize == i).clicked() {
                                d.cover = i as u8;
                            }
                        }
                    });
                });
            });
            ui.add_space(6.0);
            self.paper_picker(ui, &mut d);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                go |= look::primary(ui, self.s.t("สร้างสมุด", "Create notebook")).clicked();
                cancel = ui.button(self.s.t("ยกเลิก", "Cancel")).clicked();
            });
        });
        if go {
            let (size, bg) = d.page();
            let name = if d.name.trim().is_empty() { self.s.t("สมุดไม่มีชื่อ", "Untitled").to_string() } else { d.name.clone() };
            let dir = self.lib.dir.clone();
            self.create(&dir, &name, size, bg, d.cover, d.endless);
        } else if !cancel && !m.should_close() {
            self.new_dlg = Some(d);
        }
    }

    fn paper_dialog(&mut self, ctx: &Context) {
        let Some(mut d) = self.template_dlg.take() else { return };
        let mut go = 0;
        let m = look::modal(ctx, "paper").show(ctx, |ui| {
            ui.set_width(556.0);
            ui.label(look::bold(self.s.t("เปลี่ยนกระดาษ", "Change paper")).size(20.0));
            ui.add_space(6.0);
            self.paper_picker(ui, &mut d);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                for (n, th, en) in [(1, "ใช้กับหน้านี้", "This page"), (2, "ใช้กับทุกหน้า", "Every page"), (3, "เฉพาะหน้าที่เพิ่มใหม่", "New pages only")] {
                    if ui.button(self.s.t(th, en)).clicked() {
                        go = n;
                    }
                }
                if ui.button(self.s.t("ยกเลิก", "Cancel")).clicked() {
                    go = 9;
                }
            });
        });
        if go == 0 && !m.should_close() {
            self.template_dlg = Some(d);
            return;
        }
        if let Some(t) = self.open.and_then(|i| self.tabs.get_mut(i))
            && (1..=3).contains(&go)
        {
            let (size, bg) = d.page();
            let cur = t.cur;
            if go != 1 {
                (t.nb.template, t.nb.page_size, t.nb.endless) = (bg.clone(), size, d.endless);
            }
            // PDF and image pages keep their picture unless changed on purpose.
            (0..t.nb.pages.len()).filter(|i| go == 1 && *i == cur || go == 2).for_each(|i| t.load(i));
            if go != 3 {
                t.hist.edit_pages(&mut t.nb, |n| {
                    for (i, p) in n.pages.iter_mut().enumerate() {
                        if (go == 1 && i == cur || go == 2 && matches!(p.bg, Background::Paper { .. })) && p.items.is_some() {
                            (p.bg, p.size, p.endless) = (bg.clone(), size, d.endless);
                            p.set_items(p.items.clone().unwrap_or_default());
                        }
                    }
                });
                t.pages_changed();
            }
            t.touch();
        }
    }

    fn export_dialog(&mut self, ctx: &Context) {
        let Some(mut d) = self.export.take() else { return };
        let Some(t) = self.open.and_then(|i| self.tabs.get(i)) else { return };
        let th = look::theme(ctx);
        let (n, cur) = (t.nb.pages.len(), t.cur);
        let (mut go, mut cancel) = (false, false);
        let pages = parse_range(&d.range, n);
        let m = look::modal(ctx, "export").show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(look::bold(self.s.t("ส่งออก", "Export")).size(20.0));
            for (k, l) in [
                (0, self.s.t("PDF — เส้นเวกเตอร์ คมทุกขนาด", "PDF — vector ink, sharp at any size")),
                (1, self.s.t("รูปภาพ PNG", "PNG images")),
                (2, self.s.t("ไฟล์ Lekha — แก้ไขต่อได้ครบ", "Lekha file — stays fully editable")),
            ] {
                ui.radio_value(&mut d.kind, k, l);
            }
            if d.kind != 2 {
                ui.horizontal(|ui| {
                    ui.label(self.s.t("หน้า", "Pages"));
                    ui.add(TextEdit::singleline(&mut d.range).hint_text(self.s.t("ทุกหน้า หรือ 1-3, 7", "All, or 1-3, 7")).desired_width(170.0));
                    if ui.button(self.s.t("หน้านี้", "This page")).clicked() {
                        d.range = (cur + 1).to_string();
                    }
                });
                if pages.is_none() {
                    ui.label(RichText::new(format!("{} 1–{n}", self.s.t("ใส่เลขหน้าระหว่าง", "Use page numbers from"))).color(th.danger));
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(pages.is_some() || d.kind == 2, |ui| go = look::primary(ui, self.s.t("เลือกที่เก็บ…", "Choose where to save…")).clicked());
                cancel = ui.button(self.s.t("ยกเลิก", "Cancel")).clicked();
            });
        });
        if go {
            let v = pages.unwrap_or_default();
            self.pick_export(ctx, [Job::Pdf(v.clone()), Job::Png(v), Job::Pack][d.kind as usize].clone());
        } else if !cancel && !m.should_close() {
            self.export = Some(ExportDlg { ..d });
        }
    }

    fn settings_window(&mut self, ctx: &Context) {
        let t = look::theme(ctx);
        let mut open = true;
        let before = (self.s.cfg.look, self.s.cfg.ui_scale);
        let snapshot = serde_json::to_string(&self.s.cfg).unwrap_or_default();
        Window::new(self.s.t("ตั้งค่า", "Settings")).open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(600.0);
            ui.horizontal(|ui| {
                for (n, th, en) in [(0, "ทั่วไป", "General"), (1, "ปากกา", "Pen"), (2, "คีย์ลัด", "Shortcuts"), (3, "ตัวอ่านลายมือ", "Handwriting"), (4, "เกี่ยวกับ", "About")] {
                    let l = self.s.t(th, en);
                    if ui.add(Button::selectable(self.settings_tab == n, l)).clicked() {
                        self.settings_tab = n;
                    }
                }
            });
            ui.separator();
            ScrollArea::vertical().max_height(430.0).min_scrolled_height(430.0).auto_shrink(false).show(ui, |ui| match self.settings_tab {
                0 => self.settings_general(ui),
                1 => self.settings_pen(ui),
                2 => self.settings_keys(ui),
                3 => {
                    for (w, name, note) in [
                        (What::Text, self.s.t("ข้อความไทยและอังกฤษ", "Thai and English text"), "openthaigpt/thai-trocr · Apache-2.0"),
                        (What::Math, self.s.t("สมการคณิตศาสตร์", "Math formulas"), "aloudreader/texlet · AGPL-3.0"),
                    ] {
                        ui.horizontal(|ui| {
                            let ok = self.models[w as usize];
                            ui.label(look::icon(if ok { ic::CHECK } else { ic::CLOUD_ARROW_DOWN }, 20.0).color(if ok { t.accent } else { t.dim }));
                            ui.vertical(|ui| {
                                ui.label(name);
                                ui.label(RichText::new(note).small().color(t.dim));
                            });
                            if !ok && ui.button(self.s.t("ติดตั้ง…", "Install…")).clicked() {
                                self.want_model = Some(w);
                            }
                        });
                    }
                    ui.add_space(6.0);
                    let l = self.s.t("อ่านลายมือเบื้องหลังเพื่อให้ค้นหาเจอ", "Read handwriting in the background so it can be searched");
                    ui.checkbox(&mut self.s.cfg.index_ink, l);
                    ui.label(RichText::new(self.s.t("ทุกอย่างทำบนเครื่องนี้ ไม่ส่งลายมือออกไปไหน", "Everything runs on this computer; ink is never uploaded")).small().color(t.dim));
                }
                _ => {
                    ui.label(look::bold(format!("Lekha {}", sys::VERSION)).size(20.0));
                    ui.label(self.s.t("สมุดจดด้วยปากกา เขียนด้วย Rust", "A pen notebook, written in Rust"));
                    ui.hyperlink(format!("https://github.com/{}", sys::REPO));
                    ui.add_space(6.0);
                    let l = self.s.t("ตรวจหารุ่นใหม่เมื่อเปิดแอป", "Check for updates at start");
                    ui.checkbox(&mut self.s.cfg.check_updates, l);
                    if self.updating_check {
                        ui.spinner();
                    } else if ui.button(self.s.t("ตรวจหาอัปเดตตอนนี้", "Check now")).clicked() {
                        self.check_updates(ctx, true);
                    }
                }
            });
        });
        self.settings = open;
        if (self.s.cfg.look, self.s.cfg.ui_scale) != before && !ctx.input(|i| i.pointer.any_down()) {
            look::apply(ctx, &self.s.cfg);
        }
        if serde_json::to_string(&self.s.cfg).unwrap_or_default() != snapshot {
            self.s.cfg_dirty = true;
        }
        if !open {
            look::apply(ctx, &self.s.cfg);
            self.rebind = None;
        }
    }

    fn settings_general(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let th = self.s.cfg.lang == Lang::Th;
        let l = move |a: &'static str, b: &'static str| if th { a } else { b };
        let mut pick = false;
        let c = &mut self.s.cfg;
        Grid::new("general").num_columns(2).spacing([24.0, 12.0]).show(ui, |ui| {
            ui.label(l("ภาษา", "Language"));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut c.lang, Lang::Th, "ไทย");
                ui.selectable_value(&mut c.lang, Lang::En, "English");
            });
            ui.end_row();
            ui.label(l("ธีม", "Theme"));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut c.look, Look::Light, l("สว่าง", "Light"));
                ui.selectable_value(&mut c.look, Look::Dark, l("มืด", "Dark"));
                ui.selectable_value(&mut c.look, Look::Auto, l("ตามระบบ", "System"));
            });
            ui.end_row();
            ui.label(l("ขนาดหน้าจอ", "Interface size"));
            ui.add(Slider::new(&mut c.ui_scale, 0.8..=1.6).step_by(0.05).fixed_decimals(2));
            ui.end_row();
            ui.label(l("ที่เก็บสมุด", "Notes folder"));
            ui.horizontal(|ui| {
                ui.add_sized([300.0, 24.0], Label::new(c.library.display().to_string()).truncate());
                pick = ui.button(l("เปลี่ยน…", "Change…")).clicked();
            });
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.checkbox(&mut c.night_paper, l("โหมดมืด: ให้กระดาษมืดด้วย (ส่งออกยังเป็นกระดาษขาว)", "Dark mode: dark paper too (exports stay light)"));
        ui.checkbox(&mut c.scroll_adds, l("เลื่อนเลยหน้าสุดท้ายเพื่อเพิ่มหน้าใหม่", "Scroll past the last page to add one"));
        ui.checkbox(&mut c.toolbar_bottom, l("วางแถบเครื่องมือไว้ด้านล่าง", "Toolbar at the bottom"));
        ui.checkbox(&mut c.horizontal, l("เลื่อนหน้าแนวนอน", "Scroll pages sideways"));
        if ui.checkbox(&mut c.tray, l("แสดงไอคอนในถาดระบบ", "Show an icon in the system tray")).changed() {
            if c.tray {
                let _ = sys::spawn(&["--tray"]);
            } else {
                sys::send(sys::Role::Tray, "quit");
            }
        }
        if pick {
            self.pick_library(&ctx);
        }
    }

    fn settings_pen(&mut self, ui: &mut Ui) {
        let t = look::theme(ui.ctx());
        let (backend, dev) = self.hub.with(|s| (s.backend, s.devices.join(", ")));
        let th = self.s.cfg.lang == Lang::Th;
        let l = move |a: &'static str, b: &'static str| if th { a } else { b };
        ui.label(if dev.is_empty() { l("ยังไม่พบเมาส์ปากกา", "No pen tablet found").to_string() } else { dev });
        ui.label(RichText::new(backend).small().color(t.dim));
        ui.add_space(8.0);
        let c = &mut self.s.cfg;
        ui.add(Slider::new(&mut c.pressure_curve, 0.4..=2.2).text(l("น้ำหนักมือ (ซ้าย = เบาก็เข้ม)", "Pressure (left = lighter touch)")).show_value(false));
        // Pressure in, line width out.
        let (r, _) = ui.allocate_exact_size(vec2(180.0, 90.0), Sense::hover());
        ui.painter().rect_filled(r, 8.0, ui.visuals().extreme_bg_color);
        let pts: Vec<Pos2> = (0..=30).map(|i| i as f32 / 30.0).map(|x| pos2(r.left() + x * r.width(), r.bottom() - x.powf(c.pressure_curve) * r.height())).collect();
        ui.painter().line(pts, epaint::Stroke::new(2.0, t.accent));
        ui.add(Slider::new(&mut c.stabilize, 0.0..=0.9).text(l("ช่วยให้เส้นนิ่ง", "Stroke stabiliser")).fixed_decimals(2));
        ui.checkbox(&mut c.scratch, l("ขีดฆ่าไปมาหลาย ๆ ที = ลบ", "Scratch back and forth to erase"));
        ui.checkbox(&mut c.level, l("ช่วยให้เขียนตรงบรรทัด", "Keep writing level"));
        ui.checkbox(&mut c.neat, l("สวยอัตโนมัติ: ตัวหนังสือ ตัวเลข สมการ รูปเรขาคณิต", "Neat writing: words, numbers, formulas, figures"));
        ui.add_enabled(c.neat || c.level, Slider::new(&mut c.neat_after, 0.5..=4.0).text(l("วินาทีที่หยุดเขียนก่อนจัดให้", "seconds of rest before tidying")).fixed_decimals(1));
        ui.horizontal_wrapped(|ui| {
            ui.label(l("ลายมือที่ใช้", "Handwriting style"));
            for f in text::HAND_FONTS {
                let rt = RichText::new(format!("สวยงาม Abc · {f}")).family(FontFamily::Name(f.into())).size(17.0);
                if ui.add(Button::selectable(c.hand_font == f, rt)).clicked() {
                    c.hand_font = f.into();
                }
            }
        });
        ui.checkbox(&mut c.hold_to_shape, l("ค้างปากกาไว้เพื่อแปลงเป็นรูปทรง", "Hold still to turn a stroke into a shape"));
        ui.checkbox(&mut c.pen_only, l("เขียนด้วยปากกาเท่านั้น (เมาส์และนิ้วใช้เลื่อน)", "Only the pen writes (mouse and finger pan)"));
        for (i, name) in [l("ปุ่มล่างบนปากกา", "Lower pen button"), l("ปุ่มบนบนปากกา", "Upper pen button")].into_iter().enumerate() {
            let names = [l("ไม่ทำอะไร", "Nothing"), l("ยางลบ", "Eraser"), l("บ่วงเลือก", "Lasso"), l("เลื่อนหน้า", "Pan")];
            ui.horizontal(|ui| {
            ui.add_sized([150.0, 28.0], Label::new(name));
            ComboBox::from_id_salt(("barrel", i)).selected_text(names[c.barrel[i].min(3) as usize]).show_ui(ui, |ui| {
                for (n, x) in names.iter().enumerate() {
                    ui.selectable_value(&mut c.barrel[i], n as u8, *x);
                }
            });
            });
        }
        ui.checkbox(&mut self.s.debug_pen, l("แสดงค่าจากปากกาบนหน้ากระดาษ", "Show live pen readings on the page"));
    }

    fn settings_keys(&mut self, ui: &mut Ui) {
        let t = look::theme(ui.ctx());
        ui.label(RichText::new(self.s.t("คลิกปุ่มแล้วกดคีย์ใหม่ · Backspace = ไม่ใช้ · Esc = ยกเลิก", "Click a key, then press the new one · Backspace clears · Esc cancels")).color(t.dim));
        Grid::new("keys").num_columns(2).spacing([40.0, 6.0]).show(ui, |ui| {
            for c in Cmd::ALL {
                ui.label(self.s.t(c.2, c.3));
                let k = if self.rebind == Some(c.1) { self.s.t("กดคีย์…", "Press a key…").to_string() } else { self.shortcut(c.1).to_string() };
                if ui.add(Button::new(if k.is_empty() { "—".into() } else { k }).min_size(vec2(150.0, 28.0))).clicked() {
                    self.rebind = Some(c.1);
                }
                ui.end_row();
            }
        });
        if ui.button(self.s.t("คืนค่าเริ่มต้นทั้งหมด", "Reset all")).clicked() {
            self.s.cfg.keys.clear();
        }
    }
}

pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{key_text, parse_key};

    #[test]
    fn ranges() {
        assert_eq!(parse_range("", 3), Some(vec![0, 1, 2]));
        assert_eq!(parse_range("1-2, 5", 5), Some(vec![0, 1, 4]));
        assert_eq!(parse_range("4-9", 5), None);
        assert_eq!(parse_range("0", 5), None);
        assert_eq!(parse_range("x", 5), None);
    }

    #[test]
    fn default_shortcuts_parse_and_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for c in Cmd::ALL {
            let k = parse_key(c.4).unwrap_or_else(|| panic!("{}", c.4));
            assert_eq!(parse_key(&key_text(k.modifiers, k.logical_key)), Some(k), "{}", c.4);
            assert!(seen.insert(c.4), "{} used twice", c.4);
        }
    }

    #[test]
    fn clock_text() {
        assert_eq!(clock(61_000), "1:01");
    }
}
