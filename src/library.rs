//! The document library: folders, notebooks, search and trash.

use crate::{
    app::{App, Cmd, Dest, NewDlg},
    icons as ic,
    store::{self, Entry},
    sys::Config,
    ui as look,
};
use eframe::egui::{self, *};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(PartialEq, Clone, Copy)]
pub enum Section {
    Docs,
    Favorites,
    Recent,
    Trash,
}

pub struct Hit {
    pub entry: Entry,
    pub page: Option<usize>,
    pub snippet: String,
}

pub struct Library {
    pub root: PathBuf,
    pub dir: PathBuf,
    pub section: Section,
    pub entries: Vec<Entry>,
    pub search: String,
    pub focus_search: bool,
    searched: String,
    typed: Instant,
    hits: Vec<Hit>,
    hits_rx: Option<mpsc::Receiver<Vec<Hit>>>,
    thumbs: HashMap<PathBuf, Option<TextureHandle>>,
    pub rename: Option<(PathBuf, String)>,
    pub new_folder: Option<String>,
    pub moving: Option<PathBuf>,
    pub purge: Option<PathBuf>,
}

pub fn date(ms: i64, time: bool) -> String {
    use chrono::{Local, TimeZone};
    let f = if time { "%Y-%m-%d %H:%M" } else { "%Y-%m-%d" };
    Local.timestamp_millis_opt(ms).single().map_or(String::new(), |d| d.format(f).to_string())
}

/// Thai marks above and below the line; many PDFs lose them and handwriting often blurs them.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{0e31}' | '\u{0e34}'..='\u{0e3a}' | '\u{0e47}'..='\u{0e4e}')
}

/// The words around a match, on one line. Falls back to a match that ignores Thai marks.
pub fn snippet(text: &str, q: &str) -> Option<String> {
    let low = text.to_lowercase();
    let n = match low.find(q) {
        Some(at) => low[..at].chars().count(),
        None => {
            let bare: String = q.chars().filter(|c| !is_mark(*c)).collect();
            if bare.is_empty() || !q.chars().any(|c| ('\u{0e00}'..='\u{0e7f}').contains(&c)) {
                return None;
            }
            let kept: Vec<(usize, char)> = low.chars().enumerate().filter(|c| !is_mark(c.1)).collect();
            let hay: String = kept.iter().map(|c| c.1).collect();
            let at = hay[..hay.find(&bare)?].chars().count();
            kept[at].0
        }
    };
    let from = n.saturating_sub(18);
    let s: String = text.chars().skip(from).take(q.chars().count() + 50).collect();
    Some(s.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn search(root: &Path, q: &str) -> Vec<Hit> {
    let q = q.trim().to_lowercase();
    let mut out = Vec::new();
    for e in store::walk(root) {
        if e.title.to_lowercase().contains(&q) {
            out.push(Hit { entry: e.clone(), page: None, snippet: String::new() });
        }
        if e.folder {
            continue;
        }
        if let Ok(nb) = store::load(&e.path) {
            for (i, p) in nb.pages.iter().enumerate() {
                if let Some(s) = snippet(&p.heading, &q).or_else(|| snippet(&p.index, &q)) {
                    out.push(Hit { entry: e.clone(), page: Some(i), snippet: s });
                }
            }
        }
        if out.len() > 300 {
            break;
        }
    }
    out
}

impl Library {
    pub fn new(cfg: &Config) -> Self {
        let mut l = Self {
            root: cfg.library.clone(),
            dir: cfg.library.clone(),
            section: Section::Docs,
            entries: vec![],
            search: String::new(),
            focus_search: false,
            searched: String::new(),
            typed: Instant::now(),
            hits: vec![],
            hits_rx: None,
            thumbs: HashMap::new(),
            rename: None,
            new_folder: None,
            moving: None,
            purge: None,
        };
        l.refresh();
        l
    }

    pub fn refresh(&mut self) {
        while !self.dir.is_dir() && self.dir != self.root {
            if !self.dir.pop() {
                self.dir = self.root.clone();
            }
        }
        self.entries = match self.section {
            Section::Docs => store::list(&self.dir),
            Section::Favorites => store::walk(&self.root).into_iter().filter(|e| e.favorite).collect(),
            Section::Trash => store::list_trash(&self.root),
            Section::Recent => store::walk(&self.root).into_iter().filter(|e| !e.folder).collect(),
        };
    }

    pub fn go(&mut self, s: Section, dir: Option<PathBuf>) {
        self.section = s;
        if let Some(d) = dir {
            self.dir = d;
        }
        self.search.clear();
        self.refresh();
    }

    pub fn forget_thumb(&mut self, p: &Path) {
        self.thumbs.remove(p);
    }

    fn sort(&mut self, by: u8) {
        let recent = self.section == Section::Recent;
        self.entries.sort_by(|a, b| {
            let name = || a.title.to_lowercase().cmp(&b.title.to_lowercase());
            b.folder.cmp(&a.folder).then_with(|| if by == 1 && !recent { name() } else { b.modified.cmp(&a.modified).then_with(name) })
        });
        if recent {
            self.entries.truncate(24);
        }
    }

    /// At most a few decodes per frame keeps scrolling smooth.
    fn thumb(&mut self, ctx: &Context, p: &Path, budget: &mut u32) -> Option<TextureId> {
        if !self.thumbs.contains_key(p) {
            if *budget == 0 {
                ctx.request_repaint();
                return None;
            }
            *budget -= 1;
            let t = std::fs::read(p.join("thumb.png")).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|i| {
                let i = i.to_rgba8();
                let c = ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i);
                ctx.load_texture("cover", c, TextureOptions::LINEAR)
            });
            self.thumbs.insert(p.into(), t);
        }
        self.thumbs.get(p)?.as_ref().map(|t| t.id())
    }
}

enum Do {
    Open(PathBuf, Option<usize>),
    Enter(PathBuf),
    Rename(PathBuf),
    Duplicate(PathBuf),
    Favorite(PathBuf),
    Cover(PathBuf, u8),
    Trash(PathBuf),
    Restore(PathBuf),
    Purge(PathBuf),
    Move(PathBuf, PathBuf),
    AskMove(PathBuf),
}

impl App {
    pub fn library(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        self.lib.sort(self.s.cfg.sort);
        let mut act: Vec<Do> = vec![];

        egui::Panel::left("lib-nav").exact_size(212.0).resizable(false).frame(Frame::new().fill(t.bar).inner_margin(Margin::symmetric(12, 14))).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let items = [
                (Section::Docs, ic::FOLDER, self.s.t("เอกสาร", "Documents")),
                (Section::Recent, ic::CLOCK, self.s.t("ล่าสุด", "Recent")),
                (Section::Favorites, ic::STAR, self.s.t("รายการโปรด", "Favourites")),
                (Section::Trash, ic::TRASH, self.s.t("ถังขยะ", "Trash")),
            ];
            for (s, g, label) in items {
                let on = self.lib.section == s && self.lib.search.is_empty();
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
                resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, label));
                if on || resp.hovered() || resp.has_focus() {
                    ui.painter().rect_filled(r, 9.0, if on { t.soft } else { t.accent.gamma_multiply(0.08) });
                }
                let fam = FontFamily::Name(if on { "fill" } else { "line" }.into());
                let c = if on { t.accent } else { t.ink };
                ui.painter().text(r.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, g, FontId::new(19.0, fam), c);
                ui.painter().text(r.left_center() + vec2(42.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(14.5), t.ink);
                if resp.clicked() {
                    let root = self.lib.root.clone();
                    self.lib.go(s, (s == Section::Docs).then_some(root));
                }
            }
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                let (backend, dev) = self.hub.with(|s| (s.backend, s.devices.first().cloned()));
                let (txt, c) = match dev {
                    Some(d) => (d, t.accent),
                    None => (self.s.t("ยังไม่พบเมาส์ปากกา", "No pen tablet found").to_string(), t.dim),
                };
                ui.label(RichText::new(format!("{}  {txt}", ic::DEVICE_TABLET)).small().color(c)).on_hover_text(backend);
            });
        });

        CentralPanel::default().frame(Frame::new().fill(t.desk).inner_margin(Margin { left: 28, right: 20, top: 18, bottom: 0 })).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_height(36.0);
                self.breadcrumbs(ui, &mut act);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let b = look::primary(ui, format!("{}  {}", ic::PLUS, self.s.t("สร้าง", "New")));
                    Popup::menu(&b).show(|ui| {
                        if look::entry(ui, ic::NOTEBOOK, self.s.t("สมุดโน้ต…", "Notebook…")) {
                            self.new_dlg = Some(NewDlg::default());
                        }
                        if look::entry(ui, ic::NOTE_PENCIL, self.s.t("โน้ตด่วน", "Quick note")) {
                            self.quick_note();
                        }
                        if look::entry(ui, ic::FOLDER_PLUS, self.s.t("โฟลเดอร์…", "Folder…")) {
                            self.lib.new_folder = Some(String::new());
                        }
                        if look::entry(ui, ic::DOWNLOAD_SIMPLE, self.s.t("นำเข้า PDF / รูป…", "Import PDF / image…")) {
                            self.pick_import(&ctx, Dest::Folder(self.lib.dir.clone()));
                        }
                    });
                    let grid = self.s.cfg.grid_view;
                    if look::tool(ui, if grid { ic::LIST_BULLETS } else { ic::SQUARES_FOUR }, false, self.s.t("สลับมุมมอง", "Switch view")).clicked() {
                        self.s.cfg.grid_view = !grid;
                        self.s.cfg_dirty = true;
                    }
                    let s = look::tool(ui, ic::SORT_ASCENDING, false, self.s.t("เรียงลำดับ", "Sort"));
                    Popup::menu(&s).show(|ui| {
                        for (n, l) in [(0, self.s.t("แก้ไขล่าสุด", "Last modified")), (1, self.s.t("ชื่อ", "Name"))] {
                            if look::checkmark(ui, self.s.cfg.sort == n, l) {
                                self.s.cfg.sort = n;
                                self.s.cfg_dirty = true;
                            }
                        }
                    });
                    let hint = self.s.t("ค้นหาชื่อ ข้อความ PDF และลายมือ", "Search titles, text, PDFs and handwriting");
                    let r = ui.add(TextEdit::singleline(&mut self.lib.search).hint_text(format!("{}  {hint}", ic::MAGNIFYING_GLASS)).desired_width(270.0).margin(Margin::symmetric(10, 7)));
                    if std::mem::take(&mut self.lib.focus_search) {
                        r.request_focus();
                    }
                    if r.changed() {
                        self.lib.typed = Instant::now();
                    }
                });
            });
            ui.add_space(14.0);
            if self.lib.search.trim().is_empty() {
                self.lib.searched.clear();
                self.entries(ui, &mut act);
            } else {
                self.results(ui, &mut act);
            }
        });
        for a in act {
            self.library_do(a);
        }
    }

    fn breadcrumbs(&mut self, ui: &mut Ui, act: &mut Vec<Do>) {
        let title = match self.lib.section {
            _ if !self.lib.search.trim().is_empty() => self.s.t("ผลการค้นหา", "Search results"),
            Section::Docs => {
                let root = self.lib.root.clone();
                let rel: Vec<String> = self.lib.dir.strip_prefix(&root).map(|p| p.iter().map(|c| c.to_string_lossy().into_owned()).collect()).unwrap_or_default();
                let mut at = root;
                let n = rel.len();
                for (i, part) in std::iter::once(self.s.t("เอกสาร", "Documents").to_string()).chain(rel).enumerate() {
                    if i > 0 {
                        at.push(&part);
                        ui.label(look::icon(ic::CARET_RIGHT, 13.0).weak());
                    }
                    if i == n {
                        ui.add(Label::new(look::bold(part).size(21.0)).truncate());
                    } else {
                        let r = ui.add(Button::new(RichText::new(part).size(16.0)).frame_when_inactive(false));
                        if let Some(p) = r.dnd_release_payload::<PathBuf>() {
                            act.push(Do::Move((*p).clone(), at.clone()));
                        }
                        if r.clicked() {
                            act.push(Do::Enter(at.clone()));
                        }
                    }
                }
                return;
            }
            Section::Favorites => self.s.t("รายการโปรด", "Favourites"),
            Section::Recent => self.s.t("ล่าสุด", "Recent"),
            Section::Trash => self.s.t("ถังขยะ", "Trash"),
        };
        ui.label(look::bold(title).size(21.0));
    }

    fn entries(&mut self, ui: &mut Ui, act: &mut Vec<Do>) {
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        let entries = self.lib.entries.clone();
        if entries.is_empty() {
            let s = &self.s;
            return match self.lib.section {
                Section::Docs => {
                    look::empty(ui, ic::NOTEBOOK, s.t("เริ่มสมุดเล่มแรก", "Start your first notebook"), s.t("กด สร้าง หรือลากไฟล์ PDF มาวางที่นี่", "Press New, or drop a PDF here"));
                    ui.vertical_centered(|ui| {
                        ui.add_space(8.0);
                        if look::primary(ui, self.s.t("สมุดใหม่", "New notebook")).clicked() {
                            self.new_dlg = Some(NewDlg::default());
                        }
                    });
                }
                Section::Favorites => look::empty(ui, ic::STAR, s.t("ยังไม่มีรายการโปรด", "No favourites yet"), s.t("คลิกขวาที่สมุดแล้วเลือก เพิ่มในรายการโปรด", "Right-click a notebook to add it")),
                Section::Recent => look::empty(ui, ic::CLOCK, s.t("ยังไม่มีสมุด", "No notebooks yet"), ""),
                Section::Trash => look::empty(ui, ic::TRASH, s.t("ถังขยะว่าง", "Trash is empty"), ""),
            };
        }
        let mut budget = 3;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if self.s.cfg.grid_view {
                let (w, h, gap) = (134.0, 218.0, 22.0);
                let cols = (((ui.available_width() + gap) / (w + gap)) as usize).max(1);
                for row in entries.chunks(cols) {
                    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
                    if !ui.is_rect_visible(line) {
                        continue;
                    }
                    for (i, e) in row.iter().enumerate() {
                        let r = Rect::from_min_size(line.min + vec2(i as f32 * (w + gap), 0.0), vec2(w, h - 12.0));
                        let resp = ui.interact(r, ui.scope_id().with(&e.path), Sense::click_and_drag());
                        let art = Rect::from_min_size(r.min + vec2(4.0, 4.0), vec2(w - 8.0, 156.0));
                        let p = ui.painter().clone();
                        if resp.hovered() || resp.has_focus() {
                            p.rect_filled(r.expand(4.0), 12.0, t.accent.gamma_multiply(0.09));
                        }
                        if e.folder {
                            let f = Rect::from_center_size(art.center() + vec2(0.0, 16.0), vec2(w - 14.0, 92.0));
                            look::folder(&p, f, &t);
                        } else {
                            let tex = self.lib.thumb(&ctx, &e.path, &mut budget);
                            look::cover(&p, art, e.cover, tex);
                        }
                        if e.favorite {
                            p.text(art.right_top() + vec2(-6.0, 6.0), Align2::RIGHT_TOP, ic::STAR, FontId::new(17.0, FontFamily::Name("fill".into())), t.warm);
                        }
                        let g = {
                            let mut job = text::LayoutJob::simple(e.title.clone(), FontId::proportional(14.0), t.ink, w - 4.0);
                            job.wrap.max_rows = 1;
                            job.wrap.break_anywhere = true;
                            job.halign = Align::Center;
                            p.layout_job(job)
                        };
                        p.galley(pos2(r.center().x, art.bottom() + 9.0), g, t.ink);
                        p.text(pos2(r.center().x, art.bottom() + 32.0), Align2::CENTER_TOP, self.detail(e), FontId::proportional(12.0), t.dim);
                        self.entry_actions(&resp, e, act);
                    }
                }
            } else {
                for e in &entries {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, 46.0), Sense::click_and_drag());
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let p = ui.painter().clone();
                    p.rect_filled(r, 9.0, if resp.hovered() || resp.has_focus() { t.soft } else { t.card });
                    let c = look::COVERS[e.cover as usize % look::COVERS.len()];
                    let c = if e.folder { t.accent } else { Color32::from_rgb(c[0], c[1], c[2]) };
                    p.text(r.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, if e.folder { ic::FOLDER } else { ic::NOTEBOOK }, FontId::new(21.0, FontFamily::Name("fill".into())), c);
                    p.with_clip_rect(r.with_max_x(r.right() - 230.0)).text(r.left_center() + vec2(48.0, 0.0), Align2::LEFT_CENTER, &e.title, FontId::proportional(14.5), t.ink);
                    if e.favorite {
                        p.text(r.right_center() - vec2(200.0, 0.0), Align2::CENTER_CENTER, ic::STAR, FontId::new(15.0, FontFamily::Name("fill".into())), t.warm);
                    }
                    p.text(r.right_center() - vec2(14.0, 0.0), Align2::RIGHT_CENTER, self.detail(e), FontId::proportional(12.5), t.dim);
                    self.entry_actions(&resp, e, act);
                }
            }
            ui.add_space(24.0);
        });
    }

    fn detail(&self, e: &Entry) -> String {
        if e.folder {
            format!("{} {}", e.children, self.s.t("รายการ", if e.children == 1 { "item" } else { "items" }))
        } else {
            format!("{} · {} {}", date(e.modified, false), e.pages, self.s.t("หน้า", "p."))
        }
    }

    fn entry_actions(&mut self, resp: &Response, e: &Entry, act: &mut Vec<Do>) {
        let s = &self.s;
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &e.title));
        if self.lib.section == Section::Trash {
            resp.context_menu(|ui| {
                if look::entry(ui, ic::ARROW_U_UP_LEFT, s.t("กู้คืน", "Restore")) {
                    act.push(Do::Restore(e.path.clone()));
                }
                if look::entry(ui, ic::TRASH, s.t("ลบถาวร…", "Delete forever…")) {
                    act.push(Do::Purge(e.path.clone()));
                }
            });
            return;
        }
        if resp.clicked() {
            act.push(if e.folder { Do::Enter(e.path.clone()) } else { Do::Open(e.path.clone(), None) });
        }
        resp.dnd_set_drag_payload(e.path.clone());
        if e.folder
            && let Some(p) = resp.dnd_release_payload::<PathBuf>()
            && *p != e.path
        {
            act.push(Do::Move((*p).clone(), e.path.clone()));
        }
        resp.context_menu(|ui| {
            if look::entry(ui, ic::PENCIL_SIMPLE, s.t("เปลี่ยนชื่อ…", "Rename…")) {
                act.push(Do::Rename(e.path.clone()));
            }
            if look::entry(ui, ic::FOLDER_OPEN, s.t("ย้ายไปที่…", "Move to…")) {
                act.push(Do::AskMove(e.path.clone()));
            }
            if look::entry(ui, ic::COPY, s.t("ทำสำเนา", "Duplicate")) {
                act.push(Do::Duplicate(e.path.clone()));
            }
            if !e.folder {
                let l = if e.favorite { s.t("เอาออกจากรายการโปรด", "Remove from favourites") } else { s.t("เพิ่มในรายการโปรด", "Add to favourites") };
                if look::entry(ui, ic::STAR, l) {
                    act.push(Do::Favorite(e.path.clone()));
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (i, c) in look::COVERS.iter().enumerate() {
                        if look::swatch(ui, [c[0], c[1], c[2], 255], e.cover as usize == i).clicked() {
                            act.push(Do::Cover(e.path.clone(), i as u8));
                            ui.close();
                        }
                    }
                });
            }
            if look::entry(ui, ic::TRASH, s.t("ย้ายไปถังขยะ", "Move to trash")) {
                act.push(Do::Trash(e.path.clone()));
            }
        });
    }

    fn results(&mut self, ui: &mut Ui, act: &mut Vec<Do>) {
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        let l = &mut self.lib;
        if l.searched != l.search && l.typed.elapsed() > Duration::from_millis(220) {
            l.searched = l.search.clone();
            let (root, q, c) = (l.root.clone(), l.search.clone(), ctx.clone());
            l.hits_rx = Some(self.s.pool.ask(move || c.request_repaint(), move || search(&root, &q)));
        } else if l.searched != l.search {
            ctx.request_repaint_after(Duration::from_millis(230));
        }
        if let Some(h) = l.hits_rx.as_ref().and_then(|r| r.try_recv().ok()) {
            l.hits = h;
            l.hits_rx = None;
        }
        if l.hits.is_empty() {
            if l.hits_rx.is_none() && l.searched == l.search {
                look::empty(ui, ic::MAGNIFYING_GLASS, self.s.t("ไม่พบ", "Nothing found"), self.s.t("ลองคำที่สั้นลง", "Try a shorter word"));
            }
            return;
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for h in &self.lib.hits {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, 54.0), Sense::click());
                if !ui.is_rect_visible(r) {
                    continue;
                }
                let p = ui.painter().with_clip_rect(r);
                p.rect_filled(r, 9.0, if resp.hovered() { t.soft } else { t.card });
                p.text(r.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, if h.entry.folder { ic::FOLDER } else { ic::NOTEBOOK }, FontId::proportional(21.0), t.accent);
                let y = if h.page.is_some() { -10.0 } else { 0.0 };
                p.text(r.left_center() + vec2(48.0, y), Align2::LEFT_CENTER, &h.entry.title, FontId::proportional(14.5), t.ink);
                if let Some(pg) = h.page {
                    p.text(r.left_center() + vec2(48.0, 12.0), Align2::LEFT_CENTER, format!("{} {} · {}", self.s.t("หน้า", "Page"), pg + 1, h.snippet), FontId::proportional(12.5), t.dim);
                }
                if resp.clicked() {
                    act.push(if h.entry.folder { Do::Enter(h.entry.path.clone()) } else { Do::Open(h.entry.path.clone(), h.page) });
                }
            }
        });
    }

    fn library_do(&mut self, a: Do) {
        let root = self.lib.root.clone();
        // Set when a folder or notebook changed place: old and new path.
        let mut moved = None;
        let r = match a {
            Do::Open(p, page) => {
                self.open_path(&p);
                if let (Some(pg), Some(t)) = (page, self.open.and_then(|i| self.tabs.get_mut(i))) {
                    t.goto = Some(pg);
                }
                return;
            }
            Do::Enter(p) => return self.lib.go(Section::Docs, Some(p)),
            Do::Rename(p) => {
                self.lib.rename = Some((p.clone(), store::title_of(&p)));
                return;
            }
            Do::AskMove(p) => {
                self.lib.moving = Some(p);
                return;
            }
            Do::Purge(p) => {
                self.lib.purge = Some(p);
                return;
            }
            Do::Duplicate(p) => {
                self.save_all();
                self.sync();
                let ext = (p.extension().is_some_and(|e| e == store::EXT)).then_some(store::EXT);
                let to = store::free_path(p.parent().unwrap_or(&root), &store::title_of(&p), ext);
                store::copy_dir(&p, &to)
            }
            Do::Favorite(p) => self.edit_head(&p, |n| n.favorite = !n.favorite),
            Do::Cover(p, c) => self.edit_head(&p, |n| n.cover = c),
            Do::Trash(p) => {
                self.release(&p);
                store::trash(&root, &p)
            }
            Do::Restore(p) => store::restore(&root, &p),
            Do::Move(from, to) => {
                if to.starts_with(&from) || from.parent() == Some(&to) {
                    return;
                }
                let open = self.release(&from);
                let ext = (from.extension().is_some_and(|e| e == store::EXT)).then_some(store::EXT);
                let dest = store::free_path(&to, &store::title_of(&from), ext);
                let r = std::fs::rename(&from, &dest);
                moved = r.is_ok().then_some((from, dest, open));
                r
            }
        };
        if let Err(e) = r {
            self.s.fail(e.to_string());
        }
        if let Some((from, to, open)) = moved {
            self.reopen(&from, &to, open);
        }
        self.lib.refresh();
    }

    /// Open moved notebooks again without leaving the library.
    fn reopen(&mut self, from: &Path, to: &Path, open: Vec<PathBuf>) {
        for p in open {
            let p = p.strip_prefix(from).map(|r| if r.as_os_str().is_empty() { to.to_path_buf() } else { to.join(r) }).unwrap_or(p);
            self.open_path(&p);
        }
        self.switch(None);
    }

    /// Change a notebook's details, whether it is open or not.
    fn edit_head(&mut self, p: &Path, f: impl FnOnce(&mut crate::model::Notebook)) -> std::io::Result<()> {
        if let Some(i) = self.tabs.iter().position(|t| t.path == p) {
            f(&mut self.tabs[i].nb);
            self.tabs[i].touch();
            self.save(i);
            self.sync();
            return Ok(());
        }
        self.sync();
        let mut nb = store::load(p)?;
        f(&mut nb);
        store::save(p, &mut nb)
    }

    pub fn library_dialogs(&mut self, ctx: &Context) {
        let th = look::theme(ctx);
        if let Some((p, mut name)) = self.lib.rename.take() {
            match name_dialog(ctx, self.s.t("เปลี่ยนชื่อ", "Rename"), self.s.t("ตกลง", "Rename"), self.s.t("ยกเลิก", "Cancel"), &mut name) {
                None => self.lib.rename = Some((p, name)),
                Some(false) => {}
                Some(true) if name.trim() == store::title_of(&p) => {}
                Some(true) => {
                    let ext = (p.extension().is_some_and(|e| e == store::EXT)).then_some(store::EXT);
                    let to = store::free_path(p.parent().unwrap_or(&self.lib.root), &name, ext);
                    let was = self.open;
                    let open = self.release(&p);
                    match std::fs::rename(&p, &to) {
                        Ok(()) => {
                            self.reopen(&p, &to, open);
                            if was.is_some() {
                                self.open_path(&to);
                            }
                        }
                        Err(e) => self.s.fail(e.to_string()),
                    }
                    self.lib.refresh();
                }
            }
        }
        if let Some(mut name) = self.lib.new_folder.take() {
            match name_dialog(ctx, self.s.t("โฟลเดอร์ใหม่", "New folder"), self.s.t("สร้าง", "Create"), self.s.t("ยกเลิก", "Cancel"), &mut name) {
                None => self.lib.new_folder = Some(name),
                Some(false) => {}
                Some(true) => {
                    let n = if name.trim().is_empty() { self.s.t("โฟลเดอร์", "Folder").to_string() } else { name };
                    if let Err(e) = std::fs::create_dir_all(store::free_path(&self.lib.dir, &n, None)) {
                        self.s.fail(e.to_string());
                    }
                    if self.lib.section != Section::Docs {
                        self.lib.section = Section::Docs;
                    }
                    self.lib.refresh();
                }
            }
        }
        if let Some(p) = self.lib.moving.clone() {
            let (mut open, mut to) = (true, None);
            let root = self.lib.root.clone();
            Window::new(self.s.t("ย้ายไปที่", "Move to")).open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.set_width(340.0);
                ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    if look::entry(ui, ic::HOUSE, self.s.t("เอกสาร", "Documents")) {
                        to = Some(root.clone());
                    }
                    for e in store::walk(&root).into_iter().filter(|e| e.folder && !e.path.starts_with(&p)) {
                        let deep = e.path.strip_prefix(&root).map_or(0, |r| r.components().count());
                        ui.horizontal(|ui| {
                            ui.add_space(deep as f32 * 16.0);
                            if look::entry(ui, ic::FOLDER, &e.title) {
                                to = Some(e.path.clone());
                            }
                        });
                    }
                });
            });
            if !open {
                self.lib.moving = None;
            }
            if let Some(to) = to {
                self.lib.moving = None;
                self.library_do(Do::Move(p, to));
            }
        }
        if let Some(p) = self.lib.purge.clone() {
            let mut close = false;
            look::modal(ctx, "purge").show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(look::bold(self.s.t("ลบถาวร?", "Delete forever?")).size(18.0));
                ui.label(format!("“{}” {}", store::title_of(&p), self.s.t("จะกู้คืนไม่ได้อีก", "can't be recovered.")));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.add(Button::new(RichText::new(self.s.t("ลบถาวร", "Delete forever")).color(Color32::WHITE)).fill(th.danger)).clicked() {
                        if let Err(e) = store::purge(&self.lib.root, &p) {
                            self.s.fail(e.to_string());
                        }
                        self.lib.refresh();
                        close = true;
                    }
                    close |= ui.button(self.s.t("ยกเลิก", "Cancel")).clicked();
                });
            });
            if close {
                self.lib.purge = None;
            }
        }
        if self.new_dlg.is_some() {
            self.new_dialog(ctx);
        }
        let _ = Cmd::NewNote;
    }
}

/// `Some(true)` when confirmed, `Some(false)` when dismissed.
pub fn name_dialog(ctx: &Context, title: &str, ok: &str, cancel: &str, name: &mut String) -> Option<bool> {
    let mut out = None;
    let m = look::modal(ctx, title).show(ctx, |ui| {
        ui.set_width(340.0);
        ui.label(look::bold(title).size(18.0));
        ui.add_space(6.0);
        let r = ui.add(TextEdit::singleline(name).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8)));
        if ctx.memory(|m| m.focused().is_none()) && !r.lost_focus() {
            r.request_focus();
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            out = Some(true);
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if look::primary(ui, ok).clicked() {
                out = Some(true);
            }
            if ui.button(cancel).clicked() {
                out = Some(false);
            }
        });
    });
    if m.should_close() { Some(false) } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets() {
        assert_eq!(snippet("บรรทัดแรก\nสมการกำลังสอง x", "กำลังสอง").unwrap(), "บรรทัดแรก สมการกำลังสอง x");
        assert!(snippet("abc", "z").is_none());
        assert_eq!(snippet("บทท 2 เซลลและ", "บทที่").unwrap(), "บทท 2 เซลลและ");
        assert!(snippet("กขค", "ั").is_none());
    }

    #[test]
    fn finds_page_text() {
        use crate::model::*;
        let d = std::env::temp_dir().join(format!("lekha-find-{:x}", new_id()));
        let mut nb = Notebook::new(A4, Background::Paper { kind: Paper::Blank, color: [255; 4] }, 0);
        nb.pages[0].index = "ชีววิทยา บทที่ 3 Mitochondria".into();
        store::save(&d.join("วิทย์").join("ชีวะ.lekha"), &mut nb).unwrap();
        let h = search(&d, "mitochon");
        assert_eq!((h.len(), h[0].page, h[0].entry.title.as_str()), (1, Some(0), "ชีวะ"));
        assert_eq!(search(&d, "ชีวะ").len(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
