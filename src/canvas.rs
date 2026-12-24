//! The writing surface: camera, tiles, tools and selection of one open notebook.

use crate::{
    app::{Shared, Tool},
    hwr::What,
    icons as ic,
    ink::{self, Smoother},
    model::{self, A4, Background, Brush, History, Id, Item, Items, Kind, Notebook, Pt, Rgba, Stroke, Tape, Text, now_ms},
    pen::PenEvent,
    render::{Assets, Scene, lock},
    text, ui as look,
};
use eframe::egui::{self, Rect, *};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

const TILE: i32 = 512;
const GAP: f32 = 18.0;
type P = (f32, f32);

/// One input report in screen coordinates, whatever device it came from.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub pos: Pos2,
    pub p: f32,
    pub down: bool,
    /// The nib or button went down with this very report.
    pub pressed: bool,
    pub eraser: bool,
    pub buttons: u8,
    pub t: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct TKey {
    page: Id,
    scale: u32,
    x: i32,
    y: i32,
}

struct Tile {
    tex: TextureHandle,
    stamp: (u64, u64),
    used: u64,
}

struct Done {
    key: TKey,
    stamp: (u64, u64),
    img: ColorImage,
}

struct Tiles {
    map: HashMap<TKey, Tile>,
    pending: HashMap<TKey, (u64, u64)>,
    wanted: Arc<Mutex<HashSet<TKey>>>,
    tx: mpsc::Sender<Done>,
    rx: mpsc::Receiver<Done>,
    level: f32,
    prev: f32,
    zoomed: Instant,
    frame: u64,
}

impl Default for Tiles {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { map: HashMap::new(), pending: HashMap::new(), wanted: Arc::default(), tx, rx, level: 0.0, prev: 0.0, zoomed: Instant::now(), frame: 0 }
    }
}

pub struct Selection {
    pub page: usize,
    pub ids: HashSet<Id>,
    /// Bounds in page points, before the running transform.
    pub rect: model::Rect,
    tex: Option<TextureHandle>,
    drag: Drag,
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    No,
    Move { from: P, d: P },
    Scale { k: f32 },
    Turn { a: f32 },
}

pub struct Editing {
    pub page: usize,
    pub id: Option<Id>,
    pub text: Text,
    focus: bool,
}

enum Act {
    None,
    Pan(Pos2),
    Draw { page: usize, stroke: Stroke, smooth: Smoother, begun: Instant, still: (P, Instant), snapped: bool },
    Erase { page: usize, last: P, before: Items, hit: bool },
    Lasso { page: usize, pts: Vec<P> },
    Tape { page: usize, a: P, b: P },
    Select,
    Laser,
}

pub enum Ask {
    Convert(What),
    SaveElement(Vec<Arc<Item>>),
    ExportSelection(Vec<Arc<Item>>),
}

pub struct Tab {
    pub path: PathBuf,
    pub nb: Notebook,
    pub hist: History,
    pub assets: Arc<Assets>,
    pub cam: Vec2,
    pub zoom: f32,
    pub fit: bool,
    pub cur: usize,
    pub goto: Option<usize>,
    pub thumbs: HashMap<Id, (u64, TextureHandle)>,
    pub thumb_rx: HashMap<Id, mpsc::Receiver<(u64, ColorImage)>>,
    /// Set when there is something to save.
    pub changed: Option<Instant>,
    pub to_index: HashSet<Id>,
    pub sel: Option<Selection>,
    pub edit: Option<Editing>,
    pub hover: Option<(usize, P)>,
    pub replay_hide: Arc<HashSet<Id>>,
    hide: Arc<HashSet<Id>>,
    hide_rev: u64,
    tiles: Tiles,
    /// Finished strokes drawn directly until their tiles catch up.
    fresh: Vec<(Id, u64, Arc<Item>)>,
    act: Act,
    laser: Vec<Vec<(Pos2, Instant)>>,
    view: Rect,
}

pub fn color_image(pm: &vello_cpu::Pixmap) -> ColorImage {
    ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data_as_u8_slice())
}

fn c32(c: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

impl Tab {
    pub fn new(path: PathBuf, nb: Notebook) -> Self {
        let assets = Assets::new(path.clone());
        let cur = nb.last_page.min(nb.pages.len().saturating_sub(1));
        Self {
            path,
            nb,
            hist: History::default(),
            assets,
            cam: Vec2::ZERO,
            zoom: 1.0,
            fit: true,
            cur,
            goto: Some(cur),
            thumbs: HashMap::new(),
            thumb_rx: HashMap::new(),
            changed: None,
            to_index: HashSet::new(),
            sel: None,
            edit: None,
            hover: None,
            replay_hide: Arc::default(),
            hide: Arc::default(),
            hide_rev: 0,
            tiles: Tiles::default(),
            fresh: vec![],
            act: Act::None,
            laser: vec![],
            view: Rect::NOTHING,
        }
    }

    pub fn title(&self) -> String {
        crate::store::title_of(&self.path)
    }

    pub fn touch(&mut self) {
        self.changed = Some(Instant::now());
        self.nb.modified = now_ms();
    }

    pub fn busy(&self) -> bool {
        !matches!(self.act, Act::None) || self.edit.is_some()
    }

    /// Release GPU memory of a tab that is not visible.
    pub fn sleep(&mut self) {
        self.tiles = Tiles::default();
        self.fresh.clear();
        self.finish_edit();
    }

    pub fn load(&mut self, i: usize) {
        if let Some(p) = self.nb.pages.get_mut(i)
            && p.items.is_none()
            && let Err(e) = crate::store::load_page(&self.path, p)
        {
            // Do not mark it loaded: an empty page here could overwrite the real one.
            log::warn!("page {i}: {e}");
        }
    }

    // ------------------------------------------------------------ geometry

    /// Top left corner of every page in document space.
    fn layout(&self, horizontal: bool) -> Vec<Pos2> {
        let mut at = 0.0;
        self.nb
            .pages
            .iter()
            .map(|p| {
                let [w, h] = p.size;
                let o = if horizontal { pos2(at, -h / 2.0) } else { pos2(-w / 2.0, at) };
                at += GAP + if horizontal { w } else { h };
                o
            })
            .collect()
    }

    fn to_screen(&self, d: Pos2) -> Pos2 {
        self.view.center() + (d - self.cam.to_pos2()) * self.zoom
    }
    fn to_doc(&self, s: Pos2) -> Pos2 {
        self.cam.to_pos2() + (s - self.view.center()) / self.zoom
    }

    /// Page origin on screen, on a whole physical pixel so tiles stay sharp.
    fn origin(&self, o: Pos2, ppp: f32) -> Pos2 {
        let s = self.to_screen(o);
        pos2((s.x * ppp).round() / ppp, (s.y * ppp).round() / ppp)
    }

    fn page_at(&self, lay: &[Pos2], s: Pos2) -> Option<(usize, P)> {
        let d = self.to_doc(s);
        lay.iter().zip(&self.nb.pages).position(|(o, p)| Rect::from_min_size(*o, p.size.into()).contains(d)).map(|i| (i, (d.x - lay[i].x, d.y - lay[i].y)))
    }

    /// Position on a given page, even when the pen has slipped off it.
    fn on_page(&self, lay: &[Pos2], i: usize, s: Pos2) -> P {
        let d = self.to_doc(s) - lay[i];
        (d.x, d.y)
    }

    pub fn zoom_by(&mut self, k: f32, about: Pos2) {
        let d = self.to_doc(about);
        self.zoom = (self.zoom * k).clamp(0.15, 12.0);
        self.cam = d.to_vec2() - (about - self.view.center()) / self.zoom;
        self.fit = false;
        self.tiles.zoomed = Instant::now();
    }
    pub fn zoom_center(&mut self, k: f32) {
        self.zoom_by(k, self.view.center());
    }

    fn fit_zoom(&self, horizontal: bool) -> f32 {
        let [w, h] = self.nb.pages.get(self.cur).map_or(A4, |p| p.size);
        let across = (self.view.width() - 48.0) / w;
        let z = if horizontal { across.min((self.view.height() - 32.0) / h) } else { across.min(1.7) };
        z.clamp(0.15, 12.0)
    }

    // ------------------------------------------------------------ edits

    pub fn put(&mut self, page: usize, items: Vec<Arc<Item>>) {
        let Some(p) = self.nb.pages.get(page) else { return };
        let (rev, before) = (p.rev, p.items.clone().unwrap_or_default());
        self.hist.set_items(&mut self.nb, page, items);
        self.carry_items(page, rev, &before);
        if let Some(p) = self.nb.pages.get(page) {
            self.to_index.insert(p.id);
        }
        self.touch();
    }

    pub fn add(&mut self, page: usize, new: Vec<Arc<Item>>) {
        self.load(page);
        let Some(p) = self.nb.pages.get(page) else { return };
        if p.items.is_none() {
            return;
        }
        let mut v = p.items().to_vec();
        v.extend(new.iter().cloned());
        self.put(page, v);
        let p = &self.nb.pages[page];
        let (id, rev) = (p.id, p.rev);
        self.fresh.extend(new.into_iter().filter(|i| matches!(i.kind, Kind::Stroke(_))).map(|i| (id, rev, i)));
    }

    pub fn select(&mut self, page: usize, ids: HashSet<Id>) {
        self.drop_selection();
        let v = self.pick(page, &ids);
        if !v.is_empty() {
            self.sel = Some(Selection { page, ids, rect: ink::bounds(&v), tex: None, drag: Drag::No });
        }
    }

    fn pick(&self, page: usize, ids: &HashSet<Id>) -> Vec<Arc<Item>> {
        self.nb.pages.get(page).map_or(vec![], |p| p.items().iter().filter(|i| ids.contains(&i.id)).cloned().collect())
    }

    pub fn selected(&self) -> Vec<Arc<Item>> {
        self.sel.as_ref().map_or(vec![], |s| self.pick(s.page, &s.ids))
    }

    pub fn drop_selection(&mut self) {
        self.sel = None;
        self.unhide();
    }

    fn unhide(&mut self) {
        if !self.hide.is_empty() {
            let page = self.nb.pages.iter().position(|p| p.items().iter().any(|i| self.hide.contains(&i.id))).unwrap_or(0);
            self.set_hide(HashSet::new(), page);
        }
    }

    pub fn delete_selection(&mut self) {
        if let Some(s) = self.sel.take() {
            let v = self.nb.pages[s.page].items().iter().filter(|i| !s.ids.contains(&i.id)).cloned().collect();
            self.unhide();
            self.put(s.page, v);
        }
    }

    /// Replace selected items through `f`, keeping their place in the stack.
    pub fn map_selection(&mut self, f: impl Fn(&mut Item)) {
        let Some(s) = &self.sel else { return };
        let (page, ids) = (s.page, s.ids.clone());
        let v = self.nb.pages[page]
            .items()
            .iter()
            .map(|i| {
                if ids.contains(&i.id) {
                    let mut c = (**i).clone();
                    f(&mut c);
                    Arc::new(c)
                } else {
                    i.clone()
                }
            })
            .collect();
        self.put(page, v);
        let (id, rev) = (self.nb.pages[page].id, self.nb.pages[page].rev);
        let v = self.pick(page, &ids);
        self.fresh.extend(v.into_iter().filter(|i| matches!(i.kind, Kind::Stroke(_))).take(400).map(|i| (id, rev, i)));
        self.select(page, ids);
    }

    fn restack(&mut self, front: bool) {
        let Some(s) = &self.sel else { return };
        let (page, ids) = (s.page, s.ids.clone());
        let (mut a, mut b): (Vec<_>, Vec<_>) = self.nb.pages[page].items().iter().cloned().partition(|i| ids.contains(&i.id) != front);
        a.append(&mut b);
        self.put(page, a);
        self.select(page, ids);
    }

    /// Insert copies at `at` (page coordinates) or slightly offset, and select them.
    pub fn paste(&mut self, items: &[Arc<Item>], at: Option<(usize, P)>) {
        if items.is_empty() {
            return;
        }
        let b = ink::bounds(items);
        let (page, dx, dy) = match at {
            Some((pg, (x, y))) => (pg, x - (b.x0 + b.x1) / 2.0, y - (b.y0 + b.y1) / 2.0),
            None => (self.cur, 14.0, 14.0),
        };
        let new: Vec<_> = items.iter().map(|i| i.shifted(dx, dy)).collect();
        let ids = new.iter().map(|i| i.id).collect();
        self.add(page, new);
        self.select(page, ids);
    }

    pub fn copy(&self, s: &mut Shared) {
        s.clip = self.selected();
        s.clip_dir = self.path.clone();
        // The system clipboard gets the text, or a label, so that whatever was copied last is what gets pasted.
        let words: Vec<&str> = s.clip.iter().filter_map(|i| match &i.kind {
            Kind::Text(t) => Some(t.text.as_str()),
            Kind::Math(m) => Some(m.latex.as_str()),
            _ => None,
        }).collect();
        s.clip_mark = if words.is_empty() { format!("Lekha {:x}", model::new_id()) } else { words.join("\n") };
        s.copy_out = Some(s.clip_mark.clone());
    }

    /// Pictures live inside their notebook, so bring the files along.
    pub fn paste_from(&mut self, items: &[Arc<Item>], dir: &std::path::Path, at: Option<(usize, P)>) {
        if dir != self.path {
            for i in items {
                if let Kind::Picture(p) = &i.kind {
                    let to = self.assets.path(&p.asset);
                    if !to.exists() {
                        let _ = std::fs::create_dir_all(self.path.join("assets"));
                        if let Err(e) = std::fs::copy(dir.join("assets").join(&p.asset), &to) {
                            log::warn!("{}: {e}", p.asset);
                        }
                    }
                }
            }
        }
        self.paste(items, at);
    }

    pub fn paste_clip(&mut self, s: &Shared, at: Option<(usize, P)>) {
        self.paste_from(&s.clip, &s.clip_dir, at);
    }

    /// Tiles the change does not touch stay valid; everything else is redrawn.
    fn carry(&mut self, page: Id, old: (u64, u64), new: (u64, u64), changed: &[model::Rect]) {
        for (k, t) in self.tiles.map.iter_mut().filter(|(k, t)| k.page == page && t.stamp == old) {
            let step = TILE as f32 / f32::from_bits(k.scale);
            let (x, y) = (k.x as f32 * step, k.y as f32 * step);
            if !changed.iter().any(|r| r.x0 - 4.0 < x + step && r.x1 + 4.0 > x && r.y0 - 4.0 < y + step && r.y1 + 4.0 > y) {
                t.stamp = new;
            }
        }
    }

    fn carry_items(&mut self, page: usize, rev: u64, before: &Items) {
        let after = self.nb.pages[page].items.clone().unwrap_or_default();
        let a: HashSet<_> = before.iter().map(Arc::as_ptr).collect();
        let b: HashSet<_> = after.iter().map(Arc::as_ptr).collect();
        let r: Vec<_> = before.iter().filter(|i| !b.contains(&Arc::as_ptr(i))).chain(after.iter().filter(|i| !a.contains(&Arc::as_ptr(i)))).map(|i| i.bbox()).collect();
        let p = &self.nb.pages[page];
        // Restacking changes no item, only the order.
        if !r.is_empty() {
            self.carry(p.id, (rev, self.hide_rev), (p.rev, self.hide_rev), &r);
        }
    }

    fn set_hide(&mut self, ids: HashSet<Id>, page: usize) {
        let old = self.hide_rev;
        self.hide_rev += 1;
        let both: HashSet<Id> = ids.union(&self.hide).copied().collect();
        let r: Vec<_> = self.pick(page, &both).iter().map(|i| i.bbox()).collect();
        self.hide = Arc::new(ids);
        for i in 0..self.nb.pages.len() {
            let p = &self.nb.pages[i];
            let v = if i == page { &r[..] } else { &[] };
            self.carry(p.id, (p.rev, old), (p.rev, old + 1), v);
        }
    }

    pub fn undo(&mut self, redo: bool) {
        self.finish_edit();
        self.drop_selection();
        let r = if redo { self.hist.redo(&mut self.nb) } else { self.hist.undo(&mut self.nb) };
        if let Some(i) = r {
            if i != self.cur {
                self.goto = Some(i);
            }
            self.to_index.insert(self.nb.pages[i].id);
        }
        self.cur = self.cur.min(self.nb.pages.len().saturating_sub(1));
        self.touch();
    }

    pub fn pages_changed(&mut self) {
        self.drop_selection();
        self.cur = self.cur.min(self.nb.pages.len().saturating_sub(1));
        self.touch();
    }

    pub fn start_text(&mut self, page: usize, at: P, s: &Shared) {
        let hit = self.nb.pages[page].items().iter().rev().find(|i| matches!(i.kind, Kind::Text(_)) && i.bbox().grow(4.0).contains(at.0, at.1)).cloned();
        self.drop_selection();
        if let Some(i) = hit
            && let Kind::Text(t) = &i.kind
        {
            self.edit = Some(Editing { page, id: Some(i.id), text: t.clone(), focus: true });
            self.set_hide([i.id].into(), page);
            return;
        }
        let w = self.nb.pages[page].size[0];
        self.edit = Some(Editing {
            page,
            id: None,
            focus: true,
            text: Text {
                pos: [at.0, at.1 - s.cfg.text_size * 0.7],
                width: (w - at.0 - 24.0).clamp(90.0, 420.0),
                text: String::new(),
                font: s.cfg.text_font.clone(),
                size: s.cfg.text_size,
                color: s.preset(Tool::Text).color,
                bold: false,
                underline: false,
                align: 0,
                fill: None,
            },
        });
    }

    pub fn finish_edit(&mut self) {
        let Some(e) = self.edit.take() else { return };
        self.unhide();
        let Some(p) = self.nb.pages.get(e.page) else { return };
        let mut v = p.items().to_vec();
        let empty = e.text.text.trim().is_empty();
        match e.id.and_then(|id| v.iter().position(|i| i.id == id)) {
            Some(k) if empty => drop(v.remove(k)),
            Some(k) => {
                if v[k].kind == Kind::Text(e.text.clone()) {
                    return;
                }
                v[k] = Arc::new(Item { id: v[k].id, kind: Kind::Text(e.text) });
            }
            None if empty => return,
            None => v.push(Item::new(Kind::Text(e.text))),
        }
        self.put(e.page, v);
    }

    // ------------------------------------------------------------ frame

    pub fn show(&mut self, ui: &mut Ui, s: &mut Shared) {
        let ctx = ui.ctx().clone();
        let t = look::theme(&ctx);
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.view = rect;
        let ppp = ctx.pixels_per_point();
        let horizontal = s.cfg.horizontal;
        if self.fit {
            self.zoom = self.fit_zoom(horizontal);
        }
        let lay = self.layout(horizontal);
        if let Some(i) = self.goto.take()
            && let Some(p) = self.nb.pages.get(i)
        {
            self.cur = i;
            let half = rect.size() / self.zoom / 2.0;
            self.cam = if horizontal {
                vec2(lay[i].x + p.size[0] / 2.0, 0.0)
            } else {
                vec2(0.0, lay[i].y + half.y - 12.0 / self.zoom)
            };
        }
        self.navigate(&ctx, &resp, s);
        self.clamp(&lay, horizontal);

        // Whatever is nearest the centre is the current page.
        let mid = self.cam.to_pos2();
        if let Some(i) = (0..lay.len()).min_by(|a, b| {
            let d = |i: usize| Rect::from_min_size(lay[i], self.nb.pages[i].size.into()).distance_sq_to_pos(mid);
            d(*a).total_cmp(&d(*b))
        }) && matches!(self.act, Act::None)
            && self.cur != i
        {
            self.cur = i;
            self.nb.last_page = i;
        }

        let visible: Vec<usize> = (0..lay.len())
            .filter(|i| {
                let o = self.to_screen(lay[*i]);
                Rect::from_min_size(o, Vec2::from(self.nb.pages[*i].size) * self.zoom).expand(40.0).intersects(rect)
            })
            .collect();
        for i in &visible {
            self.load(*i);
        }

        self.hover = resp.hover_pos().and_then(|p| self.page_at(&lay, p));
        self.input(&ctx, &resp, &lay, s);

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, t.desk);
        self.collect(&ctx);
        self.draw_pages(&ctx, &painter, &lay, &visible, s, ppp, &t);
        self.draw_live(&painter, &lay);
        self.selection_ui(ui, &painter, &lay, s, &t);
        self.editor_ui(ui, &lay);
        self.cursor(&ctx, &resp, &painter, s, &t);
        if s.cfg.pen_only && s.debug_pen {
            ctx.request_repaint();
        }
    }

    fn navigate(&mut self, ctx: &Context, resp: &Response, s: &Shared) {
        if resp.contains_pointer() {
            let (scroll, zoom, touch, ptr, shift) = ctx.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.multi_touch(), i.pointer.hover_pos(), i.modifiers.shift));
            if zoom != 1.0
                && let Some(p) = ptr
            {
                self.zoom_by(zoom, p);
            }
            if let Some(m) = touch {
                self.cam -= m.translation_delta / self.zoom;
                self.act = Act::None;
            } else if scroll != Vec2::ZERO && zoom == 1.0 {
                // A plain wheel turns the page strip, whichever way it runs.
                let d = if s.cfg.horizontal && scroll.x == 0.0 && !shift { vec2(scroll.y, 0.0) } else { scroll };
                self.cam -= d / self.zoom;
            }
        }
        let (mid, space, delta) = ctx.input(|i| (i.pointer.middle_down(), i.key_down(Key::Space), i.pointer.delta()));
        if resp.contains_pointer() && self.edit.is_none() && (mid || (space && ctx.input(|i| i.pointer.primary_down()))) {
            self.cam -= delta / self.zoom;
            ctx.set_cursor_icon(CursorIcon::Grabbing);
        }
    }

    fn clamp(&mut self, lay: &[Pos2], horizontal: bool) {
        let mut b = Rect::NOTHING;
        for (o, p) in lay.iter().zip(&self.nb.pages) {
            b = b.union(Rect::from_min_size(*o, p.size.into()));
        }
        if !b.is_finite() {
            return;
        }
        let half = self.view.size() / self.zoom / 2.0;
        let pad = 60.0 / self.zoom;
        let axis = |c: f32, lo: f32, hi: f32, half: f32, centre: bool| {
            if hi - lo + 2.0 * pad <= 2.0 * half {
                if centre { (lo + hi) / 2.0 } else { lo + half - 12.0 / self.zoom }
            } else {
                c.clamp(lo - pad + half, hi + pad - half)
            }
        };
        self.cam = vec2(axis(self.cam.x, b.min.x, b.max.x, half.x, true), axis(self.cam.y, b.min.y, b.max.y, half.y, horizontal));
    }

    // ------------------------------------------------------------ tools

    fn input(&mut self, ctx: &Context, resp: &Response, lay: &[Pos2], s: &mut Shared) {
        let samples = std::mem::take(&mut s.samples);
        let space = self.edit.is_none() && ctx.input(|i| i.key_down(Key::Space));
        if space || ctx.input(|i| i.pointer.middle_down()) {
            return;
        }
        // A fast writer can lift and touch down again, or finish a whole dash, within one frame.
        let whole = resp.contains_pointer() && samples.iter().any(|s| s.pressed) && samples.last().is_some_and(|s| !s.down);
        let ours = resp.is_pointer_button_down_on() || resp.clicked() || resp.drag_stopped() || whole || !matches!(self.act, Act::None);
        for sm in samples {
            if sm.down {
                if matches!(self.act, Act::None) {
                    // Only a press that began on the paper may start something.
                    if !ours || !sm.pressed {
                        continue;
                    }
                    if Popup::is_any_open(ctx) {
                        continue; // this press only closes the menu
                    }
                    self.press(ctx, lay, sm, s);
                } else {
                    self.drag(ctx, lay, sm, s);
                }
            } else {
                self.release(lay, s, sm.pos);
            }
        }
        // Holding still turns a rough line into a clean one.
        if let Act::Draw { stroke, still, begun, snapped, .. } = &mut self.act
            && !*snapped
        {
            let wait = Duration::from_millis(550);
            if s.cfg.hold_to_shape && stroke.brush != Brush::Shape && still.1.elapsed() > wait && begun.elapsed() > Duration::from_millis(650) {
                *snapped = true;
                if let Some(v) = ink::recognize(&stroke.pts) {
                    apply_shape(stroke, &v);
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(60));
            }
        }
        if resp.double_clicked()
            && matches!(s.tool, Tool::Hand | Tool::Lasso)
            && let Some((page, at)) = self.hover
        {
            self.start_text_if_hit(page, at, s);
        }
        resp.context_menu(|ui| self.context_menu(ui, s));
    }

    fn start_text_if_hit(&mut self, page: usize, at: P, s: &Shared) {
        if self.nb.pages[page].items().iter().any(|i| matches!(i.kind, Kind::Text(_)) && i.bbox().contains(at.0, at.1)) {
            self.start_text(page, at, s);
        }
    }

    fn context_menu(&mut self, ui: &mut Ui, s: &mut Shared) {
        let has = self.sel.is_some();
        if has && look::entry(ui, ic::COPY, s.t("คัดลอก", "Copy")) {
            self.copy(s);
        }
        if has && look::entry(ui, ic::SCISSORS, s.t("ตัด", "Cut")) {
            self.copy(s);
            self.delete_selection();
        }
        if !s.clip.is_empty() && look::entry(ui, ic::CLIPBOARD, s.t("วาง", "Paste")) {
            self.paste_clip(s, self.hover);
        }
        if has {
            if look::entry(ui, ic::ARROW_UP, s.t("นำมาไว้หน้าสุด", "Bring to front")) {
                self.restack(true);
            }
            if look::entry(ui, ic::ARROW_DOWN, s.t("ส่งไปหลังสุด", "Send to back")) {
                self.restack(false);
            }
            if look::entry(ui, ic::SCRIBBLE_LOOP, s.t("เกลาเส้นให้เรียบ", "Smooth ink")) {
                self.map_selection(smooth_item);
            }
            if look::entry(ui, ic::STICKER, s.t("เก็บเป็นสติกเกอร์", "Save as element")) {
                s.asks.push(Ask::SaveElement(self.selected()));
            }
            if look::entry(ui, ic::IMAGE, s.t("บันทึกเป็นรูป PNG…", "Save as PNG…")) {
                s.asks.push(Ask::ExportSelection(self.selected()));
            }
        }
        if look::entry(ui, ic::SELECTION_ALL, s.t("เลือกทั้งหน้า", "Select all")) {
            self.select_all();
            s.tool = Tool::Lasso;
        }
    }

    pub fn select_all(&mut self) {
        let ids = self.nb.pages[self.cur].items().iter().map(|i| i.id).collect();
        self.select(self.cur, ids);
    }

    fn press(&mut self, ctx: &Context, lay: &[Pos2], sm: Sample, s: &mut Shared) {
        ctx.memory_mut(|m| if m.focused().is_some() && self.edit.is_none() { m.stop_text_input() });
        if self.sel.as_ref().is_some_and(|x| x.drag != Drag::No) {
            self.act = Act::Select;
            return;
        }
        let mut tool = s.tool;
        if sm.eraser {
            tool = Tool::Eraser;
        }
        for (bit, action) in [(1, s.cfg.barrel[0]), (2, s.cfg.barrel[1])] {
            if sm.buttons & bit != 0 {
                match action {
                    1 => tool = Tool::Eraser,
                    2 => tool = Tool::Lasso,
                    3 => tool = Tool::Hand,
                    _ => {}
                }
            }
        }
        if s.finger || (s.cfg.pen_only && !s.pen_active() && tool.inks()) {
            tool = Tool::Hand;
        }
        let was_editing = self.edit.is_some();
        self.finish_edit();
        if tool == Tool::Laser {
            self.laser.push(vec![(self.to_doc(sm.pos), Instant::now())]);
            self.act = Act::Laser;
            return;
        }
        let Some((page, at)) = self.page_at(lay, sm.pos) else {
            self.drop_selection();
            self.act = Act::Pan(sm.pos);
            return;
        };
        if self.nb.pages[page].items.is_none() {
            return;
        }
        if tool != Tool::Lasso {
            self.drop_selection();
        }
        match tool {
            Tool::Hand => {
                if !self.toggle_tape(page, at) {
                    self.act = Act::Pan(sm.pos);
                }
            }
            Tool::Eraser => {
                let before = self.nb.pages[page].items.clone().unwrap_or_default();
                self.act = Act::Erase { page, last: at, before, hit: false };
                self.erase(page, at, at, s);
            }
            Tool::Lasso => {
                if let Some(x) = &mut self.sel
                    && x.page == page
                    && x.rect.grow(6.0).contains(at.0, at.1)
                {
                    x.drag = Drag::Move { from: at, d: (0.0, 0.0) };
                    self.act = Act::Select;
                } else {
                    self.drop_selection();
                    self.act = Act::Lasso { page, pts: vec![at] };
                }
            }
            Tool::Text => {
                if !was_editing || self.nb.pages[page].items().iter().any(|i| matches!(i.kind, Kind::Text(_)) && i.bbox().contains(at.0, at.1)) {
                    self.start_text(page, at, s);
                }
                self.act = Act::Pan(sm.pos + vec2(f32::NAN, 0.0)); // swallow this press
            }
            Tool::Tape => {
                if self.toggle_tape(page, at) {
                    return;
                }
                self.act = Act::Tape { page, a: at, b: at };
            }
            Tool::Image | Tool::Elements => self.act = Act::Pan(sm.pos),
            Tool::Laser => {}
            Tool::Pen | Tool::Pencil | Tool::Highlighter | Tool::Shape => {
                let pr = s.preset(tool);
                let brush = match tool {
                    Tool::Pencil => Brush::Pencil,
                    Tool::Highlighter => Brush::Highlighter,
                    Tool::Shape => Brush::Ball,
                    _ => s.pen_brush,
                };
                let mut smooth = Smoother::new(s.cfg.stabilize);
                let p = smooth.feed(Pt { x: at.0, y: at.1, p: s.curve(sm.p), t: 0 });
                self.act = Act::Draw {
                    page,
                    stroke: Stroke { brush, color: pr.color, width: pr.width, fill: None, dashed: false, pts: vec![p], at: now_ms() },
                    smooth,
                    begun: Instant::now(),
                    still: (at, Instant::now()),
                    snapped: false,
                };
                s.stroke_t0 = sm.t;
            }
        }
    }

    fn drag(&mut self, ctx: &Context, lay: &[Pos2], sm: Sample, s: &mut Shared) {
        let page = match &self.act {
            Act::Draw { page, .. } | Act::Erase { page, .. } | Act::Lasso { page, .. } | Act::Tape { page, .. } => *page,
            _ => self.sel.as_ref().map_or(0, |x| x.page),
        };
        let at = self.on_page(lay, page, sm.pos);
        let zoom = self.zoom;
        let doc = self.to_doc(sm.pos);
        match &mut self.act {
            Act::None => {}
            Act::Pan(last) => {
                if last.x.is_finite() {
                    let d = sm.pos - *last;
                    *last = sm.pos;
                    self.cam -= d / zoom;
                    ctx.set_cursor_icon(CursorIcon::Grabbing);
                }
            }
            Act::Draw { stroke, smooth, still, snapped, .. } => {
                if *snapped {
                    return;
                }
                let p = smooth.feed(Pt { x: at.0, y: at.1, p: s.curve(sm.p), t: sm.t.wrapping_sub(s.stroke_t0).min(3_600_000) });
                if (at.0 - still.0.0).hypot(at.1 - still.0.1) * zoom > 5.0 {
                    *still = (at, Instant::now());
                }
                if stroke.pts.last().is_none_or(|l| (l.x - p.x).hypot(l.y - p.y) * zoom > 0.6) {
                    stroke.pts.push(p);
                }
            }
            Act::Erase { last, .. } => {
                let from = std::mem::replace(last, at);
                self.erase(page, from, at, s);
            }
            Act::Lasso { pts, .. } => {
                if s.lasso_box {
                    let a = pts[0];
                    *pts = vec![a, (at.0, a.1), at, (a.0, at.1)];
                } else if pts.last().is_none_or(|l| (l.0 - at.0).hypot(l.1 - at.1) * zoom > 2.0) {
                    pts.push(at);
                }
            }
            Act::Tape { b, .. } => *b = at,
            Act::Select => {
                if let Some(x) = &mut self.sel {
                    let c = ((x.rect.x0 + x.rect.x1) / 2.0, (x.rect.y0 + x.rect.y1) / 2.0);
                    match &mut x.drag {
                        Drag::Move { from, d } => *d = (at.0 - from.0, at.1 - from.1),
                        Drag::Scale { k } => {
                            let diag = x.rect.w().hypot(x.rect.h()).max(1.0);
                            *k = ((at.0 - x.rect.x0).hypot(at.1 - x.rect.y0) / diag).clamp(0.05, 20.0);
                        }
                        Drag::Turn { a } => {
                            let r = (at.1 - c.1).atan2(at.0 - c.0) + std::f32::consts::FRAC_PI_2;
                            let step = 15f32.to_radians();
                            let near = (r / step).round() * step;
                            *a = if (r - near).abs() < 0.04 { near } else { r };
                        }
                        Drag::No => {}
                    }
                    if self.hide.is_empty() {
                        let ids = x.ids.clone();
                        self.set_hide(ids, page);
                    }
                }
            }
            Act::Laser => {
                if let Some(l) = self.laser.last_mut() {
                    l.push((doc, Instant::now()));
                }
            }
        }
    }

    fn release(&mut self, lay: &[Pos2], s: &mut Shared, pos: Pos2) {
        match std::mem::replace(&mut self.act, Act::None) {
            Act::Draw { page, mut stroke, snapped, .. } => {
                if s.tool == Tool::Shape && stroke.brush == Brush::Ball && !snapped {
                    if let Some(v) = ink::recognize(&stroke.pts) {
                        apply_shape(&mut stroke, &v);
                    }
                } else if !snapped {
                    stroke.pts = ink::thin(stroke.pts, 0.06);
                }
                if stroke.brush == Brush::Shape {
                    stroke.dashed = s.shape_dashed;
                    if s.shape_fill && ink::closed(&stroke) {
                        let c = stroke.color;
                        stroke.fill = Some([c[0], c[1], c[2], 60]);
                    }
                }
                let it = Item::new(Kind::Stroke(stroke));
                self.add(page, vec![it]);
            }
            Act::Erase { page, before, hit, .. } => {
                if hit {
                    let after = self.nb.pages[page].items().to_vec();
                    self.nb.pages[page].items = Some(before);
                    self.put(page, after);
                    if s.eraser_once {
                        s.tool = s.last_tool;
                    }
                }
            }
            Act::Lasso { page, pts } => {
                let tap = pts.iter().all(|p| (p.0 - pts[0].0).hypot(p.1 - pts[0].1) * self.zoom < 6.0);
                let items = self.nb.pages[page].items();
                let ids: HashSet<Id> = if tap {
                    // A tap picks the topmost thing under the pen.
                    let (x, y) = pts[0];
                    let r = 5.0 / self.zoom;
                    items
                        .iter()
                        .rev()
                        .find(|i| match &i.kind {
                            Kind::Stroke(st) => ink::touches(st, (x, y), (x, y), r),
                            _ => i.bbox().contains(x, y),
                        })
                        .map(|i| i.id)
                        .into_iter()
                        .collect()
                } else {
                    items.iter().filter(|i| ink::in_lasso(i, &pts) && s.lasso_takes(i)).map(|i| i.id).collect()
                };
                if !ids.is_empty() {
                    self.select(page, ids);
                }
            }
            Act::Tape { page, a, b } => {
                let r = model::Rect::new(a.0, a.1, b.0, b.1);
                if r.w() > 6.0 && r.h() > 4.0 {
                    let color = s.preset(Tool::Tape).color;
                    self.add(page, vec![Item::new(Kind::Tape(Tape { rect: [r.x0, r.y0, r.w(), r.h()], color, open: false }))]);
                }
            }
            Act::Select => {
                let Some(x) = &mut self.sel else { return };
                let drag = std::mem::replace(&mut x.drag, Drag::No);
                let (page, r) = (x.page, x.rect);
                let c = [(r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0];
                match drag {
                    Drag::Move { d, .. } if d.0.hypot(d.1) * self.zoom > 2.0 => self.drop_selected_at(lay, page, pos, d),
                    Drag::Scale { k } => self.map_selection(|i| i.transform([r.x0, r.y0], k, k, 0.0, [0.0; 2])),
                    Drag::Turn { a } => self.map_selection(|i| i.transform(c, 1.0, 1.0, a, [0.0; 2])),
                    _ => {}
                }
                self.unhide();
            }
            _ => {}
        }
    }

    /// Finish a move, possibly onto another page.
    fn drop_selected_at(&mut self, lay: &[Pos2], page: usize, pos: Pos2, d: P) {
        let target = self.page_at(lay, pos).map_or(page, |x| x.0);
        if target == page || self.nb.pages[target].items.is_none() {
            return self.map_selection(|i| i.transform([0.0; 2], 1.0, 1.0, 0.0, [d.0, d.1]));
        }
        let off = lay[page] - lay[target];
        let moved: Vec<_> = self.selected().iter().map(|i| i.shifted(d.0 + off.x, d.1 + off.y)).collect();
        let ids: HashSet<Id> = moved.iter().map(|i| i.id).collect();
        self.delete_selection();
        self.add(target, moved);
        self.select(target, ids);
    }

    fn toggle_tape(&mut self, page: usize, at: P) -> bool {
        let mut v = self.nb.pages[page].items().to_vec();
        let Some(k) = v.iter().rposition(|i| matches!(i.kind, Kind::Tape(_)) && i.bbox().contains(at.0, at.1)) else { return false };
        let mut c = (*v[k]).clone();
        if let Kind::Tape(t) = &mut c.kind {
            t.open = !t.open;
        }
        v[k] = Arc::new(c);
        self.nb.pages[page].set_items(Arc::new(v)); // peeking is not worth an undo step
        self.touch();
        true
    }

    fn erase(&mut self, page: usize, a: P, b: P, s: &Shared) {
        let r = s.eraser_size / self.zoom.max(0.4) / 2.0;
        let sweep = model::Rect::new(a.0, a.1, b.0, b.1).grow(r + 30.0);
        let items = self.nb.pages[page].items();
        let mut out: Vec<Arc<Item>> = Vec::with_capacity(items.len());
        let mut hit = false;
        for i in items {
            let Kind::Stroke(st) = &i.kind else {
                out.push(i.clone());
                continue;
            };
            let near = st.pts.iter().any(|p| sweep.contains(p.x, p.y)) || st.brush == Brush::Shape || st.pts.len() < 12;
            if !near || (s.erase_hl_only && st.brush != Brush::Highlighter) {
                out.push(i.clone());
            } else if s.erase_whole {
                if ink::touches(st, a, b, r) { hit = true } else { out.push(i.clone()) }
            } else if let Some(parts) = ink::cut(st, a, b, r) {
                hit = true;
                out.extend(parts.into_iter().map(|p| Item::new(Kind::Stroke(p))));
            } else {
                out.push(i.clone());
            }
        }
        if hit {
            let (rev, before) = (self.nb.pages[page].rev, self.nb.pages[page].items.clone().unwrap_or_default());
            self.nb.pages[page].set_items(Arc::new(out));
            self.carry_items(page, rev, &before);
            self.fresh.clear();
            if let Act::Erase { hit, .. } = &mut self.act {
                *hit = true;
            }
        }
    }

    // ------------------------------------------------------------ drawing

    fn stamp(&self, i: usize) -> (u64, u64) {
        (self.nb.pages[i].rev, self.hide_rev)
    }

    pub fn set_replay(&mut self, h: HashSet<Id>) {
        if *self.replay_hide != h {
            self.replay_hide = Arc::new(h);
            self.hide_rev += 1;
        }
    }

    fn collect(&mut self, ctx: &Context) {
        // Upload a few per frame, so a burst of finished tiles never causes a hitch.
        for _ in 0..8 {
            let Ok(d) = self.tiles.rx.try_recv() else { break };
            let current = self.tiles.pending.get(&d.key) == Some(&d.stamp);
            if current {
                self.tiles.pending.remove(&d.key);
            }
            let used = self.tiles.frame;
            match self.tiles.map.get_mut(&d.key) {
                Some(t) if current || t.stamp <= d.stamp => {
                    t.tex.set(d.img, TextureOptions::LINEAR);
                    t.stamp = d.stamp;
                }
                Some(_) => {}
                None => {
                    let tex = ctx.load_texture("tile", d.img, TextureOptions::LINEAR);
                    self.tiles.map.insert(d.key, Tile { tex, stamp: d.stamp, used });
                }
            }
            ctx.request_repaint();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_pages(&mut self, ctx: &Context, painter: &Painter, lay: &[Pos2], visible: &[usize], s: &Shared, ppp: f32, t: &look::Theme) {
        self.tiles.frame += 1;
        let frame = self.tiles.frame;
        let want = self.zoom * ppp;
        let settle = Duration::from_millis(110);
        if self.tiles.level == 0.0 {
            self.tiles.level = want;
        } else if (self.tiles.level - want).abs() > 1e-4 {
            if self.tiles.zoomed.elapsed() >= settle || self.fit {
                self.tiles.prev = self.tiles.level;
                self.tiles.level = want;
            } else {
                ctx.request_repaint_after(settle);
            }
        }
        let level = self.tiles.level;
        let mut wanted = HashSet::new();
        let mut todo = Vec::new();
        let mut all_ready = true;
        for &i in visible {
            let p = &self.nb.pages[i];
            let o = self.origin(lay[i], ppp);
            let r = Rect::from_min_size(o, Vec2::from(p.size) * self.zoom);
            let sh = Shadow { offset: [0, 2], blur: 12, spread: 0, color: Color32::from_black_alpha(if t.dark { 90 } else { 38 }) };
            painter.add(sh.as_shape(r, 2.0));
            painter.rect_filled(r, 0.0, match &p.bg {
                Background::Paper { color, .. } => c32(*color),
                _ => Color32::WHITE,
            });
            if p.items.is_none() {
                painter.text(r.center(), Align2::CENTER_CENTER, s.t("เปิดหน้านี้ไม่ได้ — ไฟล์บนดิสก์ยังอยู่ครบ", "This page can't be read — its file was left untouched"), FontId::proportional(15.0), t.danger);
                continue;
            }
            let clip = painter.with_clip_rect(painter.clip_rect().intersect(r));
            let stamp = self.stamp(i);
            for (scale, current) in [(self.tiles.prev, false), (level, true)] {
                if scale == 0.0 || (!current && scale == level) {
                    continue;
                }
                let k = self.zoom / scale; // tile pixel to screen point
                let step = TILE as f32 * k;
                let vis = r.intersect(self.view.expand(if current { 64.0 } else { 0.0 }));
                if !vis.is_positive() {
                    continue;
                }
                let (pw, ph) = ((p.size[0] * scale).ceil() as i32, (p.size[1] * scale).ceil() as i32);
                let cell = |v: f32, n: i32| ((v / step).floor() as i32).clamp(0, (n - 1) / TILE);
                for y in cell(vis.top() - o.y, ph)..=cell(vis.bottom() - o.y, ph) {
                    for x in cell(vis.left() - o.x, pw)..=cell(vis.right() - o.x, pw) {
                        let key = TKey { page: p.id, scale: scale.to_bits(), x, y };
                        let (w, h) = ((pw - x * TILE).min(TILE), (ph - y * TILE).min(TILE));
                        let have = self.tiles.map.get_mut(&key);
                        let fresh = have.as_ref().is_some_and(|t| t.stamp == stamp);
                        if let Some(tile) = have {
                            tile.used = frame;
                            let at = o + vec2(x as f32, y as f32) * step;
                            clip.image(tile.tex.id(), Rect::from_min_size(at, vec2(w as f32, h as f32) * k), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        }
                        if current && !fresh {
                            all_ready = false;
                            wanted.insert(key);
                            if self.tiles.pending.get(&key) != Some(&stamp) {
                                todo.push((i, key, stamp, w, h));
                            }
                        }
                    }
                }
            }
        }
        *lock(&self.tiles.wanted) = wanted;
        // The pool runs the newest first, so queue the centre of the view last.
        let c = self.view.center();
        todo.sort_by(|a, b| {
            let d = |x: &(usize, TKey, (u64, u64), i32, i32)| (self.to_screen(lay[x.0]) + vec2(x.1.x as f32 + 0.5, x.1.y as f32 + 0.5) * TILE as f32 / ppp).distance_sq(c);
            d(b).total_cmp(&d(a))
        });
        for (i, key, stamp, w, h) in todo {
            self.tiles.pending.insert(key, stamp);
            let mut sc = Scene::of(&self.nb.pages[i], &self.assets);
            sc.hide = if self.replay_hide.is_empty() { self.hide.clone() } else { self.replay_hide.clone() };
            let (tx, wanted, ctx) = (self.tiles.tx.clone(), self.tiles.wanted.clone(), ctx.clone());
            s.pool.run(move || {
                if !lock(&wanted).contains(&key) {
                    // Scrolled away meanwhile; send nothing, a later request will redo it.
                    return;
                }
                let sc_px = f32::from_bits(key.scale);
                let pm = sc.raster(sc_px, [(key.x * TILE) as f32, (key.y * TILE) as f32], w as u16, h as u16);
                let _ = tx.send(Done { key, stamp, img: color_image(&pm) });
                ctx.request_repaint();
            });
        }
        {
            let w = lock(&self.tiles.wanted);
            self.tiles.pending.retain(|k, _| w.contains(k));
        }
        if all_ready {
            self.tiles.prev = 0.0;
        }
        // Strokes whose tiles are not ready yet.
        let mut fresh = std::mem::take(&mut self.fresh);
        fresh.retain(|(id, rev, it)| {
            let Some(i) = self.nb.pages.iter().position(|p| p.id == *id) else { return false };
            if !self.nb.pages[i].items().iter().rev().take(64).any(|x| x.id == it.id) || !visible.contains(&i) {
                return false;
            }
            let b = it.bbox();
            let step = TILE as f32 / level;
            let stale = (((b.y0 / step).floor() as i32).max(0)..=(b.y1 / step).floor() as i32).any(|y| {
                (((b.x0 / step).floor() as i32).max(0)..=(b.x1 / step).floor() as i32).any(|x| {
                    let key = TKey { page: *id, scale: level.to_bits(), x, y };
                    self.tiles.wanted_has(&key) && self.tiles.map.get(&key).is_none_or(|t| t.stamp.0 < *rev)
                })
            });
            if stale && let Kind::Stroke(st) = &it.kind {
                let o = self.origin(lay[i], ppp);
                mesh(painter, st, o, self.zoom);
            }
            stale
        });
        self.fresh = fresh;
        let old = frame.saturating_sub(90);
        if self.tiles.map.len() > 48 {
            self.tiles.map.retain(|_, t| t.used >= old);
        }
    }

    fn draw_live(&mut self, painter: &Painter, lay: &[Pos2]) {
        let ppp = painter.ctx().pixels_per_point();
        let t = look::theme(painter.ctx());
        match &self.act {
            Act::Draw { page, stroke, .. } => mesh(painter, stroke, self.origin(lay[*page], ppp), self.zoom),
            Act::Lasso { page, pts } => {
                let o = self.to_screen(lay[*page]);
                let mut v: Vec<Pos2> = pts.iter().map(|p| o + vec2(p.0, p.1) * self.zoom).collect();
                v.extend(v.first().copied());
                painter.extend(Shape::dashed_line(&v, Stroke2::new(1.6, t.accent), 6.0, 4.0));
            }
            Act::Tape { page, a, b } => {
                let o = self.to_screen(lay[*page]);
                let r = Rect::from_two_pos(o + vec2(a.0, a.1) * self.zoom, o + vec2(b.0, b.1) * self.zoom);
                painter.rect_filled(r, 2.0, t.warm.gamma_multiply(0.6));
            }
            _ => {}
        }
        // Laser trails fade out on their own.
        let life = 1.1;
        self.laser.iter_mut().for_each(|l| l.retain(|p| p.1.elapsed().as_secs_f32() < life));
        self.laser.retain(|l| !l.is_empty());
        for l in &self.laser {
            for w in l.windows(2) {
                let a = 1.0 - w[1].1.elapsed().as_secs_f32() / life;
                let seg = [self.to_screen(w[0].0), self.to_screen(w[1].0)];
                painter.line_segment(seg, Stroke2::new(9.0 * a, Color32::from_rgba_unmultiplied(255, 40, 40, (70.0 * a) as u8)));
                painter.line_segment(seg, Stroke2::new(3.5 * a, Color32::from_rgba_unmultiplied(255, 60, 50, (255.0 * a) as u8)));
            }
        }
        if !self.laser.is_empty() {
            painter.ctx().request_repaint();
        }
    }

    fn cursor(&self, ctx: &Context, resp: &Response, painter: &Painter, s: &Shared, t: &look::Theme) {
        let Some(p) = resp.hover_pos() else { return };
        if ctx.egui_is_using_pointer() && matches!(self.act, Act::None) {
            return;
        }
        let erasing = matches!(self.act, Act::Erase { .. }) || s.tool == Tool::Eraser || s.pen_eraser;
        if erasing {
            ctx.set_cursor_icon(CursorIcon::None);
            let r = s.eraser_size / 2.0 * (self.zoom / self.zoom.max(0.4));
            painter.circle(p, r.max(3.0), Color32::from_white_alpha(90), Stroke2::new(1.2, t.dim));
        } else {
            match s.tool {
                Tool::Laser => {
                    ctx.set_cursor_icon(CursorIcon::None);
                    painter.circle_filled(p, 9.0, Color32::from_rgba_unmultiplied(255, 50, 45, 70));
                    painter.circle_filled(p, 4.0, Color32::from_rgb(255, 60, 50));
                }
                Tool::Text => ctx.set_cursor_icon(CursorIcon::Text),
                Tool::Hand => {
                    if !matches!(self.act, Act::Pan(_)) {
                        ctx.set_cursor_icon(CursorIcon::Grab);
                    }
                }
                Tool::Pen | Tool::Pencil | Tool::Highlighter | Tool::Shape => {
                    if s.pen_active() {
                        return; // the compositor already shows a crosshair at the nib
                    }
                    ctx.set_cursor_icon(CursorIcon::None);
                    let pr = s.preset(s.tool);
                    let r = (pr.width * self.zoom / 2.0).clamp(1.6, 40.0);
                    let c = Color32::from_rgb(pr.color[0], pr.color[1], pr.color[2]);
                    let halo = if crate::render::is_dark(pr.color) { Color32::from_white_alpha(150) } else { Color32::from_black_alpha(70) };
                    painter.circle(p, r, if s.tool == Tool::Highlighter { c.gamma_multiply(0.4) } else { c }, Stroke2::new(1.0, halo));
                }
                _ => ctx.set_cursor_icon(CursorIcon::Crosshair),
            }
        }
    }

    // ------------------------------------------------------------ selection box

    fn selection_ui(&mut self, ui: &mut Ui, painter: &Painter, lay: &[Pos2], s: &mut Shared, t: &look::Theme) {
        let Some(x) = &self.sel else { return };
        let (page, r, drag) = (x.page, x.rect, x.drag);
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let o = self.origin(lay[page], ppp);
        let at = |x: f32, y: f32| o + vec2(x, y) * self.zoom;
        if drag != Drag::No {
            // Drag a picture of the selection instead of re-rendering it.
            if x.tex.is_none() {
                let k = (self.zoom * ppp).min(2048.0 / r.w().max(r.h()).max(1.0));
                let mut sc = Scene::of(&self.nb.pages[page], &self.assets);
                sc.dark = matches!(sc.bg, Some(Background::Paper { color, .. }) if crate::render::is_dark(color));
                sc.bg = None;
                sc.items = Arc::new(self.selected());
                let g = r.grow(4.0);
                let pm = sc.raster(k, [g.x0 * k, g.y0 * k], (g.w() * k).ceil() as u16, (g.h() * k).ceil() as u16);
                let tex = ctx.load_texture("sel", color_image(&pm), TextureOptions::LINEAR);
                if let Some(x) = &mut self.sel {
                    x.tex = Some(tex);
                }
            }
            let g = r.grow(4.0);
            let c = ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0);
            let f = |x: f32, y: f32| match drag {
                Drag::Move { d, .. } => at(x + d.0, y + d.1),
                Drag::Scale { k } => at(r.x0 + (x - r.x0) * k, r.y0 + (y - r.y0) * k),
                Drag::Turn { a } => {
                    let (sn, cs) = a.sin_cos();
                    let (dx, dy) = (x - c.0, y - c.1);
                    at(c.0 + dx * cs - dy * sn, c.1 + dx * sn + dy * cs)
                }
                Drag::No => at(x, y),
            };
            let quad = [f(g.x0, g.y0), f(g.x1, g.y0), f(g.x1, g.y1), f(g.x0, g.y1)];
            if !self.hide.is_empty()
                && let Some(tex) = self.sel.as_ref().and_then(|x| x.tex.as_ref())
            {
                let mut m = Mesh::with_texture(tex.id());
                for (p, uv) in quad.iter().zip([(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]) {
                    m.vertices.push(epaint::Vertex { pos: *p, uv: pos2(uv.0, uv.1), color: Color32::WHITE });
                }
                m.indices = vec![0, 1, 2, 0, 2, 3];
                painter.add(m);
            }
            let mut v = quad.to_vec();
            v.push(quad[0]);
            painter.extend(Shape::dashed_line(&v, Stroke2::new(1.4, t.accent), 6.0, 4.0));
            return;
        }
        let b = Rect::from_min_max(at(r.x0, r.y0), at(r.x1, r.y1)).expand(5.0);
        painter.extend(Shape::dashed_line(&[b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom(), b.left_top()], Stroke2::new(1.4, t.accent), 6.0, 4.0));
        let turn = b.center_top() - vec2(0.0, 22.0);
        painter.line_segment([b.center_top(), turn], Stroke2::new(1.2, t.accent));
        for (id, p, cur) in [("scale", b.right_bottom(), CursorIcon::ResizeNwSe), ("turn", turn, CursorIcon::Grab)] {
            let h = ui.interact(Rect::from_center_size(p, vec2(24.0, 24.0)), ui.scope_id().with(id), Sense::drag()).on_hover_cursor(cur);
            painter.circle(p, if h.hovered() { 7.0 } else { 5.5 }, t.card, Stroke2::new(2.0, t.accent));
            if h.is_pointer_button_down_on()
                && let Some(x) = &mut self.sel
            {
                x.drag = if id == "scale" { Drag::Scale { k: 1.0 } } else { Drag::Turn { a: 0.0 } };
                self.act = Act::Select;
            }
        }
        if !matches!(self.act, Act::None) {
            return;
        }
        // Floating actions, kept inside the view.
        let inks = self.selected().iter().any(|i| matches!(i.kind, Kind::Stroke(_)));
        let mut y = b.top() - 74.0;
        if y < self.view.top() + 6.0 {
            y = (b.bottom() + 14.0).min(self.view.bottom() - 52.0);
        }
        let x0 = (b.center().x - 210.0).clamp(self.view.left() + 6.0, (self.view.right() - 430.0).max(self.view.left() + 6.0));
        Area::new(ui.scope_id().with("selbar")).order(Order::Middle).fixed_pos(pos2(x0, y)).show(&ctx, |ui| {
            Frame::popup(ui.style()).inner_margin(4).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if inks {
                        if ui.add(Button::new(format!("{} {}", ic::MAGIC_WAND, s.t("เป็นข้อความ", "To text"))).fill(t.soft)).clicked() {
                            s.asks.push(Ask::Convert(What::Text));
                        }
                        if ui.add(Button::new(format!("{} {}", ic::FUNCTION, s.t("เป็นสมการ", "To math"))).fill(t.soft)).clicked() {
                            s.asks.push(Ask::Convert(What::Math));
                        }
                        look::sep(ui);
                    }
                    if look::tool(ui, ic::COPY, false, s.t("คัดลอก", "Copy")).clicked() {
                        self.copy(s);
                    }
                    if look::tool(ui, ic::FILE_PLUS, false, s.t("ทำซ้ำ", "Duplicate")).clicked() {
                        let v = self.selected();
                        self.paste(&v, None);
                    }
                    let c = look::tool(ui, ic::PALETTE, false, s.t("เปลี่ยนสี", "Colour"));
                    Popup::menu(&c).show(|ui| {
                        ui.horizontal(|ui| {
                            for c in s.cfg.colors.clone() {
                                if look::swatch(ui, c, false).clicked() {
                                    self.map_selection(|i| i.set_color(c));
                                }
                            }
                        });
                    });
                    if look::tool(ui, ic::TRASH, false, s.t("ลบ", "Delete")).clicked() {
                        self.delete_selection();
                    }
                });
            });
        });
    }

    fn editor_ui(&mut self, ui: &mut Ui, lay: &[Pos2]) {
        let zoom = self.zoom;
        let Some(e) = &self.edit else { return };
        let o = self.to_screen(lay[e.page]);
        let t = look::theme(ui.ctx());
        let Some(e) = &mut self.edit else { return };
        let at = o + vec2(e.text.pos[0], e.text.pos[1]) * zoom;
        let h = text::layout(&e.text).height.max(e.text.size * 1.5);
        let r = Rect::from_min_size(at, vec2(e.text.width, h) * zoom);
        let p = ui.painter().clone();
        if let Some(f) = e.text.fill {
            p.rect_filled(r.expand2(vec2(6.0, 4.0) * zoom), 0.0, c32(f));
        }
        p.rect_stroke(r.expand(5.0), 4.0, Stroke2::new(1.3, t.accent), StrokeKind::Outside);
        let font = FontId::new(e.text.size * zoom, FontFamily::Name(e.text.font.as_str().into()));
        let col = c32(e.text.color);
        let id = ui.scope_id().with("text-editor");
        let mut child = ui.new_child(UiBuilder::new().max_rect(r));
        child.set_clip_rect(self.view);
        child.visuals_mut().override_text_color = None;
        let te = TextEdit::multiline(&mut e.text.text)
            .id(id)
            .font(font)
            .text_color(col)
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .desired_width(r.width())
            .desired_rows(1)
            .align([Align2::LEFT_TOP, Align2::CENTER_TOP, Align2::RIGHT_TOP][e.text.align.min(2) as usize])
            .show(&mut child);
        // Tool buttons take the focus when clicked; typing should simply go on afterwards.
        let idle = ui.ctx().memory(|m| m.focused().is_none()) && !Popup::is_any_open(ui.ctx());
        if std::mem::take(&mut e.focus) || idle {
            te.response.request_focus();
        }
        // Drag the right edge to change the width.
        let grip = Rect::from_center_size(pos2(r.right() + 5.0, r.center().y), vec2(12.0, 26.0));
        let g = ui.interact(grip, id.with("grip"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
        p.rect_filled(grip.shrink2(vec2(3.0, 2.0)), 3.0, t.accent);
        if g.dragged() {
            e.text.width = (e.text.width + g.drag_delta().x / zoom).max(40.0);
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.finish_edit();
        }
    }
}

impl Tiles {
    fn wanted_has(&self, k: &TKey) -> bool {
        lock(&self.wanted).contains(k)
    }
}

type Stroke2 = egui::Stroke;

fn apply_shape(s: &mut Stroke, v: &[P]) {
    s.pts = v.iter().map(|p| Pt { x: p.0, y: p.1, p: 0.5, t: 0 }).collect();
    if s.brush != Brush::Highlighter {
        s.brush = Brush::Shape;
    }
}

fn smooth_item(i: &mut Item) {
    if let Kind::Stroke(s) = &mut i.kind
        && s.brush != Brush::Shape
        && s.pts.len() > 4
    {
        for _ in 0..3 {
            let o = s.pts.clone();
            for k in 1..o.len() - 1 {
                s.pts[k].x = (o[k - 1].x + 2.0 * o[k].x + o[k + 1].x) / 4.0;
                s.pts[k].y = (o[k - 1].y + 2.0 * o[k].y + o[k + 1].y) / 4.0;
                s.pts[k].p = (o[k - 1].p + 2.0 * o[k].p + o[k + 1].p) / 4.0;
            }
        }
    }
}

/// Triangles for a stroke that has no tile yet. Vertices are shared along the line, so
/// see-through highlighter does not show seams.
fn mesh(painter: &Painter, s: &Stroke, o: Pos2, zoom: f32) {
    let pts = ink::flatten(s, 3.0 / zoom);
    let hl = s.brush == Brush::Highlighter;
    let mut c = s.color;
    match s.brush {
        Brush::Highlighter => c[3] = c[3] / 2,
        Brush::Pencil => c[3] = (c[3] as f32 * 0.8) as u8,
        _ => {}
    }
    let c = c32(c);
    let mut p: Vec<(Pos2, f32)> = Vec::with_capacity(pts.len());
    for q in &pts {
        let a = o + vec2(q[0], q[1]) * zoom;
        if p.last().is_none_or(|l| l.0.distance_sq(a) > 0.09) {
            p.push((a, (q[2] * zoom).max(0.35)));
        }
    }
    let Some(first) = p.first().copied() else { return };
    if p.len() == 1 {
        painter.circle_filled(first.0, first.1, c);
        return;
    }
    let mut m = Mesh::default();
    let dirs: Vec<Vec2> = p.windows(2).map(|w| (w[1].0 - w[0].0).normalized()).collect();
    for i in 0..p.len() {
        let a = dirs[i.saturating_sub(1).min(dirs.len() - 1)];
        let b = dirs[i.min(dirs.len() - 1)];
        let sharp = a.dot(b) < 0.6;
        // Around a sharp corner, end one ribbon and start another.
        for (n, d) in if sharp { vec![(0, a), (1, b)] } else { vec![(0, (a + b).normalized())] } {
            let nrm = d.rot90() * p[i].1;
            let k = m.vertices.len() as u32;
            m.colored_vertex(p[i].0 + nrm, c);
            m.colored_vertex(p[i].0 - nrm, c);
            if i > 0 && n == 0 {
                m.add_triangle(k - 2, k - 1, k);
                m.add_triangle(k - 1, k, k + 1);
            }
        }
        if sharp && !hl {
            painter.circle_filled(p[i].0, p[i].1, c);
        }
    }
    painter.add(m);
    if !hl {
        painter.circle_filled(first.0, first.1, c);
        if let Some(l) = p.last() {
            painter.circle_filled(l.0, l.1, c);
        }
    }
}

/// Pen events become normal pointer events too, so every button works with the pen.
pub fn feed_pen(raw: &mut RawInput, events: &[PenEvent], zoom: f32, was_down: &mut bool) -> Vec<Sample> {
    let mut out = Vec::new();
    for e in events {
        match e {
            PenEvent::Sample(p) => {
                let pos = pos2(p.pos[0], p.pos[1]) / zoom;
                let pos = pos2(pos.x, pos.y);
                raw.events.push(Event::PointerMoved(pos));
                let pressed = p.down && !*was_down;
                if p.down != *was_down {
                    *was_down = p.down;
                    raw.events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: p.down, modifiers: Modifiers::default() });
                }
                out.push(Sample { pos, p: p.pressure, down: p.down, pressed, eraser: p.eraser, buttons: p.buttons, t: p.time_ms });
            }
            PenEvent::Leave => {
                if std::mem::take(was_down)
                    && let Some(l) = out.last()
                {
                    raw.events.push(Event::PointerButton { pos: l.pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::default() });
                }
                raw.events.push(Event::PointerGone);
            }
        }
    }
    out
}
