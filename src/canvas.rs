//! The writing surface: camera, tiles, tools and selection of one open notebook.

use crate::{
    assist,
    app::{Shared, Tool},
    geometry,
    hwr::{Want, What},
    icons as ic,
    ink::{self, Smoother},
    model::{self, A4, Background, Brush, History, Id, Item, Items, Kind, Notebook, Pt, Rgba, Stroke, Tape, Text, now_ms},
    pen::PenEvent,
    render::{Assets, Scene, lock},
    ruler::{Hit, Ruler},
    sys::Help,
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
/// How far to scroll past the end before a page is added, in screen points.
const OVER: f32 = 190.0;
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
    /// A corner of the one figure that is selected.
    Knob { k: usize, to: P },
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
    Draw { page: usize, stroke: Stroke, smooth: Smoother, begun: Instant, still: (P, Instant), snapped: Option<(Vec<P>, P)> },
    Erase { page: usize, last: P, before: Items, hit: bool, path: Vec<P> },
    Lasso { page: usize, pts: Vec<P> },
    Tape { page: usize, a: P, b: P },
    Select,
    Laser,
    /// Moving the ruler, or turning it by the angle it was grabbed at.
    Ruler { grab: Vec2, turn: Option<f32> },
    /// A line along an edge of the ruler.
    Edge { page: usize, side: f32, stroke: Stroke },
}

pub enum Ask {
    Convert(What),
    /// Plot, or change, what is selected.
    Plot,
    /// Learn from this ink, which should read so.
    Teach(Vec<Arc<Item>>, String),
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
    /// Everything drawn with the laser since it last went away, and when the pen was lifted.
    laser: Vec<Vec<Pos2>>,
    laser_up: Instant,
    pub ruler: Option<Ruler>,
    /// Corners of the pages when they were drawn last.
    shown: Vec<Pos2>,
    /// Room the floating tools take: left, top, right, bottom.
    pub inset: [f32; 4],
    view: Rect,
    /// Strokes written since the last tidy-up, with their page.
    pending: Vec<(Id, Id)>,
    pen_up: Instant,
    /// Writing that made no sense yet; more may be added to it.
    left: Vec<(Id, Vec<Arc<Item>>)>,
    /// The line being written on.
    guide: Option<Guide>,
    /// Latest plain strokes, for spotting repeated strikes.
    quick: Vec<(Id, Arc<Item>, Instant)>,
    /// How far someone has scrolled on past the last page, in screen points.
    over: f32,
    over_at: Instant,
    over_done: bool,
    /// Size of the neat text placed last on this page.
    last_size: Option<(Id, f32)>,
    night: bool,
    /// The page others see, and the current page when it was chosen.
    shared: (usize, usize),
}

/// Level of the line of writing in progress.
#[derive(Clone, Copy)]
struct Guide {
    page: Id,
    x0: f32,
    y: f32,
    letter: f32,
}

/// One line of ink to be read, and what it will replace.
pub struct Row {
    /// The very items on the page; the result only counts while they are there unchanged.
    src: Vec<Arc<Item>>,
    ink: Vec<Arc<Item>>,
    base: f32,
    letter: f32,
    stacked: bool,
    /// Where the result starts, when it continues an earlier one.
    at: Option<P>,
    before: Option<Kind>,
    /// The latest strokes by themselves, in case they make no sense with what stands beside them.
    alone: Option<Box<Row>>,
}
pub struct NeatJob {
    pub page: Id,
    pub rows: Vec<Row>,
    pub size: Option<f32>,
    pub want: Want,
}
/// What became of a line: its neat form, or the ink that could not be read.
pub type Outcome = Result<NeatLine, Vec<Arc<Item>>>;
pub struct NeatLine {
    src: Vec<Arc<Item>>,
    area: model::Rect,
    new: Arc<Item>,
}

impl Row {
    pub fn read(&self, rec: &crate::hwr::Recognizer, have: [bool; 2], want: &Want, font: &str, size: Option<f32>) -> Outcome {
        self.reading(rec, have, want, font, size).or_else(|| self.alone.as_ref()?.reading(rec, have, want, font, size)).ok_or_else(|| self.src.clone())
    }

    fn reading(&self, rec: &crate::hwr::Recognizer, have: [bool; 2], want: &Want, font: &str, size: Option<f32>) -> Option<NeatLine> {
        use crate::hwr::Seen;
        let seen = rec.guess(&self.ink, self.stacked, self.letter, self.base, have, want).unwrap_or_else(|e| {
            log::warn!("reading: {e}");
            Seen::Unsure
        });
        let color = self.ink.iter().find_map(|i| if let Kind::Stroke(s) = &i.kind { Some(s.color) } else { None })?;
        let like = match &self.before {
            Some(Kind::Text(t)) => Some(t.size),
            _ => size,
        };
        let mut new = match seen {
            Seen::Unsure => return None,
            Seen::Text(s) => crate::hwr::neat(&s, &self.ink, self.letter, self.base, like, font, color),
            Seen::Math(s) => crate::hwr::place(What::Math, &s, &self.ink, font, color).pop()?,
        };
        let i = Arc::make_mut(&mut new);
        if let Some((x, _)) = self.at {
            let d = x - i.bbox().x0;
            i.transform([0.0; 2], 1.0, 1.0, 0.0, [d, 0.0]);
        }
        i.ink = self.ink.iter().filter_map(|i| if let Kind::Stroke(s) = &i.kind { Some(s.clone()) } else { None }).collect();
        Some(NeatLine { src: self.src.clone(), area: assist::path_bounds(&self.ink), new })
    }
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
            laser_up: Instant::now(),
            shared: (usize::MAX, 0),
            ruler: None,
            shown: vec![],
            inset: [0.0; 4],
            view: Rect::NOTHING,
            pending: vec![],
            pen_up: Instant::now(),
            left: vec![],
            guide: None,
            quick: vec![],
            over: 0.0,
            over_at: Instant::now(),
            over_done: false,
            last_size: None,
            night: false,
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
                // An endless page grows to the right and down; its corner must stay put.
                let (cw, ch) = if p.endless { (A4[0], A4[1]) } else { (w, h) };
                let o = if horizontal { pos2(at, -ch / 2.0) } else { pos2(-cw / 2.0, at) };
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

    /// The part of the view no tools cover.
    fn free(&self) -> Rect {
        let [l, t, r, b] = self.inset;
        Rect::from_min_max(self.view.min + vec2(l, t), self.view.max - vec2(r, b))
    }

    /// Lay the ruler down in the middle of the view, or put it away.
    pub fn toggle_ruler(&mut self) {
        self.ruler = match self.ruler {
            Some(_) => None,
            None => Some(Ruler { at: self.to_doc(self.free().center()), angle: 0.0 }),
        };
    }

    /// Page and place in the middle of what is seen.
    pub fn middle(&self) -> (usize, P) {
        let d = self.to_doc(self.free().center());
        let o = self.shown.get(self.cur).copied().unwrap_or_default();
        (self.cur, (d.x - o.x, d.y - o.y))
    }

    fn fit_zoom(&self, horizontal: bool) -> f32 {
        let [w, h] = self.nb.pages.get(self.cur).map_or(A4, |p| if p.endless { A4 } else { p.size });
        let free = self.free();
        let across = (free.width() - 48.0) / w;
        let z = if horizontal { across.min((free.height() - 32.0) / h) } else { across.min(1.7) };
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

    /// Bring back the handwriting that a neat text or formula was made from.
    pub fn unneat(&mut self) {
        let Some(s) = &self.sel else { return };
        let (page, ids) = (s.page, s.ids.clone());
        let mut back = HashSet::new();
        let v = self.nb.pages[page]
            .items()
            .iter()
            .flat_map(|i| {
                if !ids.contains(&i.id) || i.ink.is_empty() {
                    return vec![i.clone()];
                }
                let v: Vec<_> = i.ink.iter().map(|s| Item::new(Kind::Stroke(s.clone()))).collect();
                back.extend(v.iter().map(|i| i.id));
                v
            })
            .collect();
        self.drop_selection();
        self.put(page, v);
        self.select(page, back);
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

    fn map_shapes(&mut self, f: impl Fn(&mut Stroke)) {
        self.map_selection(|i| {
            if let Kind::Stroke(s) = &mut i.kind
                && s.brush == Brush::Shape
            {
                f(s);
            }
        });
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
                v[k] = Arc::new(Item { id: v[k].id, ink: vec![], kind: Kind::Text(e.text) });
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
        self.shown.clone_from(&lay);
        if let Some(i) = self.goto.take()
            && let Some(p) = self.nb.pages.get(i)
        {
            self.cur = i;
            let half = rect.size() / self.zoom / 2.0;
            self.cam = if horizontal {
                vec2(lay[i].x + p.size[0] / 2.0, 0.0)
            } else {
                vec2(0.0, lay[i].y + half.y - (12.0 + self.inset[1]) / self.zoom)
            };
        }
        if self.night != s.night {
            self.night = s.night;
            self.tiles = Tiles::default();
        }
        let (cam, zoom) = (self.cam, self.zoom);
        self.navigate(&ctx, &resp, s);
        let panned = self.cam - cam;
        self.stretch(&lay);
        let want = self.cam;
        self.clamp(&lay, horizontal);
        if zoom == self.zoom {
            self.overscroll(&ctx, want - self.cam, panned, s);
        }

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
        self.draw_guide(&painter, &lay, s, &t);
        self.draw_live(&painter, &lay, s);
        if crate::share::on() && crate::share::viewers() > 0 {
            self.share(&lay, s);
        }
        self.draw_overscroll(&painter, s, &t);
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
        let i = self.inset.map(|v| v / self.zoom);
        let axis = |c: f32, lo: f32, hi: f32, half: f32, centre: bool, before: f32, after: f32| {
            let pad = 60.0 / self.zoom;
            if hi - lo + 2.0 * pad.min(if centre { 20.0 / self.zoom } else { pad }) + before + after <= 2.0 * half {
                if centre { (lo + hi + after - before) / 2.0 } else { lo + half - 12.0 / self.zoom - before }
            } else {
                c.clamp(lo - pad - before + half, hi + pad + after - half)
            }
        };
        self.cam = vec2(axis(self.cam.x, b.min.x, b.max.x, half.x, true, i[0], i[2]), axis(self.cam.y, b.min.y, b.max.y, half.y, horizontal, i[1], i[3]));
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
            && snapped.is_none()
        {
            let wait = Duration::from_millis(550);
            if s.cfg.hold_to_shape && stroke.brush != Brush::Shape && still.1.elapsed() > wait && begun.elapsed() > Duration::from_millis(650) {
                *snapped = Some((vec![], still.0));
                if let Some(v) = exact(&stroke.pts) {
                    apply_shape(stroke, &v);
                    *snapped = Some((v, still.0));
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(60));
            }
        }
        if resp.double_clicked()
            && matches!(s.tool, Tool::Hand | Tool::Lasso)
            && let Some((page, at)) = self.hover
        {
            if let Some(id) = self.nb.pages[page].items().iter().rev().find(|i| matches!(i.kind, Kind::Graph(_)) && i.bbox().contains(at.0, at.1)).map(|i| i.id) {
                self.select(page, [id].into());
                s.asks.push(Ask::Plot);
            } else {
                self.start_text_if_hit(page, at, s);
            }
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
            if self.selected().iter().any(|i| !i.ink.is_empty()) && look::entry(ui, ic::ARROW_COUNTER_CLOCKWISE, s.t("กลับเป็นลายมือเดิม", "Back to my handwriting")) {
                self.unneat();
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
        let doc = self.to_doc(sm.pos);
        if let Some(r) = self.ruler
            && tool != Tool::Laser
            && let Some(hit) = r.hit(doc, self.zoom)
        {
            match hit {
                Hit::Close => {
                    self.ruler = None;
                    self.act = Act::Pan(sm.pos + vec2(f32::NAN, 0.0));
                    return;
                }
                Hit::Turn => {
                    self.act = Act::Ruler { grab: Vec2::ZERO, turn: Some((doc - r.at).angle() - r.angle) };
                    return;
                }
                Hit::Body => {
                    self.act = Act::Ruler { grab: r.at - doc, turn: None };
                    return;
                }
                Hit::Edge(side) => {
                    if tool.sized()
                        && let Some((page, _)) = self.page_at(lay, sm.pos)
                        && self.nb.pages[page].items.is_some()
                    {
                        self.drop_selection();
                        let pr = s.preset(tool);
                        let o = lay[page];
                        let e = r.on_edge(doc, side, pr.width, self.zoom) - o;
                        let p = Pt { x: e.x, y: e.y, p: 0.5, t: 0 };
                        let brush = if tool == Tool::Highlighter { Brush::Highlighter } else { Brush::Shape };
                        let stroke = Stroke { brush, color: pr.color, width: pr.width, fill: None, dashed: tool == Tool::Shape && s.shape_dashed, pts: vec![p, p], at: now_ms() };
                        self.act = Act::Edge { page, side, stroke };
                        return;
                    }
                }
            }
        }
        if tool == Tool::Laser {
            self.laser.push(vec![doc]);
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
                self.act = Act::Erase { page, last: at, before, hit: false, path: vec![at, at] };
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
                    snapped: None,
                };
                s.stroke_t0 = sm.t;
            }
        }
    }

    fn drag(&mut self, ctx: &Context, lay: &[Pos2], sm: Sample, s: &mut Shared) {
        let page = match &self.act {
            Act::Draw { page, .. } | Act::Erase { page, .. } | Act::Lasso { page, .. } | Act::Tape { page, .. } | Act::Edge { page, .. } => *page,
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
                if let Some((v, from)) = snapped {
                    // Still holding: pull the figure to size, or a line to its end.
                    if !v.is_empty() && geometry::dist(*from, at) * zoom > 6.0 {
                        apply_shape(stroke, &geometry::stretch(v, *from, at));
                    }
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
            Act::Erase { last, path, .. } => {
                let from = std::mem::replace(last, at);
                path.push(at);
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
                        Drag::Knob { to, .. } => *to = at,
                        Drag::No => {}
                    }
                    if self.hide.is_empty() {
                        let ids = x.ids.clone();
                        self.set_hide(ids, page);
                    }
                }
            }
            Act::Laser => {
                if let Some(l) = self.laser.last_mut()
                    && l.last().is_none_or(|p| p.distance(doc) * zoom > 1.0)
                {
                    l.push(doc);
                }
            }
            Act::Ruler { grab, turn } => {
                if let Some(r) = &mut self.ruler {
                    match turn {
                        Some(g) => r.turn_to(doc, *g),
                        None => r.at = doc + *grab,
                    }
                }
                ctx.set_cursor_icon(CursorIcon::Grabbing);
            }
            Act::Edge { side, stroke, .. } => {
                if let Some(r) = &self.ruler {
                    let e = r.on_edge(doc, *side, stroke.width, zoom) - lay[page];
                    stroke.pts[1] = Pt { x: e.x, y: e.y, p: 0.5, t: 0 };
                }
            }
        }
    }

    fn release(&mut self, lay: &[Pos2], s: &mut Shared, pos: Pos2) {
        match std::mem::replace(&mut self.act, Act::None) {
            Act::Draw { page, mut stroke, snapped, .. } => {
                if s.tool == Tool::Shape && stroke.brush == Brush::Ball && snapped.is_none() {
                    // A tap picks up a figure to change it.
                    let b = ink::path_rect(&stroke.pts);
                    if b.w().max(b.h()) * self.zoom < 5.0 {
                        let p = (stroke.pts[0].x, stroke.pts[0].y);
                        let r = 8.0 / self.zoom;
                        if let Some(i) = self.nb.pages[page].items().iter().rev().find(|i| matches!(&i.kind, Kind::Stroke(s) if s.brush == Brush::Shape && ink::touches(s, p, p, r))).map(|i| i.id) {
                            self.select(page, [i].into());
                            return;
                        }
                    }
                    if let Some(mut v) = exact(&stroke.pts) {
                        self.attract(page, &mut v, 14.0 / self.zoom.max(0.5));
                        apply_shape(&mut stroke, &v);
                    }
                } else if snapped.is_none() {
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
                self.written(page, it, s);
            }
            Act::Edge { page, stroke, .. } => {
                let (a, b) = (stroke.pts[0], stroke.pts[1]);
                // A ruled line is already as neat as it gets, and three in a row are not a crossing-out.
                if (a.x - b.x).hypot(a.y - b.y) * self.zoom > 3.0 {
                    self.add(page, vec![Item::new(Kind::Stroke(stroke))]);
                }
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
                    Drag::Knob { k, to } => {
                        if let Some(v) = self.reshaped(k, to) {
                            self.map_selection(|i| if let Kind::Stroke(s) = &mut i.kind { apply_shape(s, &v) });
                        }
                    }
                    _ => {}
                }
                self.unhide();
            }
            Act::Laser => self.laser_up = Instant::now(),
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
                // Typeset writing can be rubbed out too: a formula at once, text letter by letter.
                let over = |x: f32, y: f32, d: f32| ink::seg_dist2((x, y), a, b) <= (r + d).powi(2);
                match &i.kind {
                    Kind::Math(m) if !s.erase_hl_only => {
                        let q = i.bbox();
                        let c = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                        if q.contains(c.0, c.1) || over((q.x0 + q.x1) / 2.0, (q.y0 + q.y1) / 2.0, m.size * 0.2) { hit = true } else { out.push(i.clone()) }
                    }
                    Kind::Text(_) if !s.erase_hl_only && i.bbox().grow(r).hits(&model::Rect::new(a.0, a.1, b.0, b.1)) => {
                        // Always judged against the text as it was when the pen came down,
                        // so letters sliding together do not run into the eraser.
                        let Act::Erase { before, path, .. } = &self.act else { out.push(i.clone()); continue };
                        let Some(old) = before.iter().find(|x| x.id == i.id) else { out.push(i.clone()); continue };
                        let Kind::Text(t) = &old.kind else { continue };
                        let near = |x: f32, y: f32| {
                            let d = (r + t.size * 0.12).powi(2);
                            path.windows(2).any(|w| ink::seg_dist2((x, y), w[0], w[1]) <= d) || over(x, y, t.size * 0.12)
                        };
                        match assist::strike_letters(t, near) {
                            None => out.push(i.clone()),
                            Some(n) if n.trim().is_empty() => hit = true,
                            Some(n) => {
                                hit = true;
                                out.push(Arc::new(Item { id: i.id, ink: vec![], kind: Kind::Text(Text { text: n, ..t.clone() }) }));
                            }
                        }
                    }
                    _ => out.push(i.clone()),
                }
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

    // ------------------------------------------------------------ help while writing

    fn dark(&self, page: usize) -> bool {
        self.nb.pages.get(page).is_some_and(|p| crate::render::page_dark(&p.bg, self.night))
    }

    /// For scripted checks: a stroke that did not come through the tablet.
    pub fn write_as_pen(&mut self, it: Arc<Item>, s: &Shared) {
        self.written(self.cur, it, s);
    }

    pub fn drawing(&self) -> bool {
        matches!(self.act, Act::Draw { .. })
    }

    /// Something was written and has not been tidied yet.
    pub fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    /// A finished stroke: ink, or a scratch that takes ink away.
    fn written(&mut self, page: usize, it: Arc<Item>, s: &Shared) {
        self.pen_up = Instant::now();
        let id = self.nb.pages[page].id;
        let Kind::Stroke(st) = &it.kind else { return };
        let inks = matches!(st.brush, Brush::Fountain | Brush::Ball | Brush::Brush | Brush::Pencil);
        if inks && s.cfg.scratch {
            if let Some(x) = assist::scratch(&st.pts, self.nb.pages[page].items()) {
                self.strike(page, x);
                return;
            }
            // Only strokes made in quick succession count as repeated strikes.
            self.quick.retain(|q| q.0 == id && q.2.elapsed() < Duration::from_millis(2600));
            self.quick.push((id, it.clone(), Instant::now()));
            let v: Vec<_> = self.quick.iter().map(|q| q.1.clone()).collect();
            if let Some(x) = assist::strikes(&v, self.nb.pages[page].items()) {
                self.quick.clear();
                self.strike(page, x);
                return;
            }
        }
        let iid = it.id;
        let (figure, read) = if inks { self.at_once(page, st, s) } else { None }.map_or((None, false), |f| (Some(f.0), f.1));
        // The bar of a root sign whose tick was drawn just before.
        let hook = figure.as_ref().filter(|v| v.len() == 2).and_then(|_| self.ticked(page, st));
        let (figure, hook) = match hook {
            Some((i, v)) => (Some(v), Some(i)),
            None => (figure, None),
        };
        self.add(page, vec![it.clone()]);
        if let Some(v) = figure {
            // Two steps, so that undoing brings back the ink as it was drawn.
            let mut c = (*it).clone();
            if let Kind::Stroke(st) = &mut c.kind {
                if read {
                    // Only straightened: it is part of a formula that is yet to be read.
                    st.pts = geometry::inked(&v).into_iter().map(|p| Pt { x: p.0, y: p.1, p: 0.5, t: 0 }).collect();
                } else {
                    c.ink = hook.iter().filter_map(|h| if let Kind::Stroke(s) = &h.kind { Some(s.clone()) } else { None }).chain([st.clone()]).collect();
                    apply_shape(st, &v);
                }
            }
            let c = Arc::new(c);
            let gone = hook.map(|h| h.id);
            let all = self.nb.pages[page].items().iter().filter(|i| Some(i.id) != gone).map(|i| if i.id == iid { c.clone() } else { i.clone() }).collect();
            self.put(page, all);
            self.pending.retain(|p| Some(p.1) != gone);
            self.fresh.retain(|f| Some(f.2.id) != gone);
            let rev = self.nb.pages[page].rev;
            self.fresh.retain(|f| f.2.id != iid);
            self.fresh.push((id, rev, c));
            if !read {
                return;
            }
        }
        if inks {
            self.pending.push((id, iid));
            if s.cfg.level {
                self.watch_line(page);
            }
        }
    }

    /// The tick this bar completes to a root sign, and the whole sign.
    fn ticked(&self, page: usize, st: &Stroke) -> Option<(Arc<Item>, Vec<P>)> {
        let bar = geometry::spaced(&st.pts);
        self.nb.pages[page].items().iter().rev().take(3).find_map(|i| {
            let Kind::Stroke(o) = &i.kind else { return None };
            if matches!(o.brush, Brush::Shape | Brush::Highlighter) || o.pts.len() < 4 {
                return None;
            }
            let t = geometry::tick(&geometry::spaced(&o.pts))?;
            let up = t[1].1 - t[2].1;
            (geometry::dist(t[2], bar[0]) < 0.4 * up).then(|| geometry::root(t, &bar))?.map(|v| (i.clone(), v))
        })
    }

    /// The figure this stroke becomes the moment the pen is lifted, if it is clearly one, and
    /// whether it has to stay ink because it belongs to a formula.
    fn at_once(&self, page: usize, st: &Stroke, s: &Shared) -> Option<(Vec<P>, bool)> {
        let c = &s.cfg;
        let tidy = c.help() == Help::Everything && c.conv_figures;
        if !c.geometry && !tidy {
            return None;
        }
        // Writing close by tells how large letters are; without any, the ruling does.
        let b = ink::path_rect(&st.pts);
        let around = b.grow(110.0);
        let near: Vec<_> = self.nb.pages[page].items().iter().filter(|i| {
            let r = assist::path_box(i);
            matches!(&i.kind, Kind::Stroke(s) if !matches!(s.brush, Brush::Shape | Brush::Highlighter)) && r.hits(&around) && r.w().max(r.h()) < 44.0
        }).cloned().collect();
        let h = if near.len() > 1 { assist::letter(&near).clamp(8.0, 28.0) } else { self.rule(page, b.y1).map_or(15.0, |r| 0.6 * r.1) };
        let mut v = geometry::clean(&st.pts, h)?;
        if !c.geometry {
            // Fraction bars and root signs are straightened, but must wait until the formula is read.
            let ring = v.len() > 3 && geometry::dist(v[0], v[v.len() - 1]) < 0.05;
            if c.conv_math && !ring {
                return (v.len() < 9).then_some((v, true));
            }
            // Round letters may be large.
            if b.w().hypot(b.h()) < (2.6 * h).max(48.0) {
                return None;
            }
        }
        self.attract(page, &mut v, (0.9 * h).max(11.0 / self.zoom.max(0.5)));
        Some((v, false))
    }

    /// Let the ends of a line find the figures already there.
    fn attract(&self, page: usize, v: &mut [P], reach: f32) {
        if let [a, b] = v {
            let r = model::Rect::new(a.0, a.1, b.0, b.1).grow(reach + 2.0);
            [*a, *b] = geometry::Magnets::of(self.nb.pages[page].items().iter(), &r).line([*a, *b], reach);
        }
    }

    /// The one figure that is selected.
    fn figure(&self) -> Option<Stroke> {
        let v = self.sel.as_ref().filter(|x| x.ids.len() == 1).map(|_| self.selected())?;
        match &v.first()?.kind {
            Kind::Stroke(s) if s.brush == Brush::Shape => Some(s.clone()),
            _ => None,
        }
    }

    /// The selected figure with corner `k` pulled to `to`, or to what is close to it.
    fn reshaped(&self, k: usize, to: P) -> Option<Vec<P>> {
        let x = self.sel.as_ref()?;
        let v = geometry::path(&self.figure()?);
        let reach = 9.0 / self.zoom;
        let mut to = to;
        let n = geometry::knobs(&v);
        if v.len() < 15 {
            let near = model::Rect::new(to.0, to.1, to.0, to.1).grow(reach + 2.0);
            let others = self.nb.pages[x.page].items().iter().filter(|i| !x.ids.contains(&i.id));
            if let Some(p) = geometry::Magnets::of(others, &near).pull(to, reach) {
                to = p;
            } else {
                // The sides on both sides of this corner like to run at round angles.
                let ring = n.len() < v.len();
                let next = if k + 1 < n.len() { Some(k + 1) } else { ring.then_some(0) };
                let last = if k > 0 { Some(k - 1) } else { ring.then(|| n.len() - 1) };
                if let Some(p) = [next, last].into_iter().flatten().find_map(|j| geometry::level_from(n[j], to)) {
                    to = p;
                }
            }
        }
        Some(geometry::reshape(&v, k, to))
    }

    fn strike(&mut self, page: usize, x: assist::Scratch) {
        let v = self.nb.pages[page]
            .items()
            .iter()
            .filter(|i| !x.gone.contains(&i.id))
            .map(|i| match (x.letters.iter().find(|l| l.0 == i.id), &i.kind) {
                (Some(l), Kind::Text(t)) => Arc::new(Item { id: i.id, ink: vec![], kind: Kind::Text(Text { text: l.1.clone(), ..t.clone() }) }),
                _ => i.clone(),
            })
            .collect();
        self.pending.retain(|p| !x.gone.contains(&p.1));
        self.fresh.retain(|f| !x.gone.contains(&f.0));
        self.put(page, v);
    }

    /// The nearest printed line, and the space between lines.
    fn rule(&self, page: usize, y: f32) -> Option<(f32, f32)> {
        let Background::Paper { kind, .. } = &self.nb.pages[page].bg else { return None };
        let (top, gap) = assist::printed(*kind)?;
        Some((top + ((y - top) / gap).round().max(0.0) * gap, gap))
    }

    /// Show the level of the line as soon as its first letters are there.
    fn watch_line(&mut self, page: usize) {
        let id = self.nb.pages[page].id;
        let ids: HashSet<Id> = self.pending.iter().filter(|p| p.0 == id).map(|p| p.1).collect();
        // Drawings do not stand on a line.
        let v: Vec<_> = self.pick(page, &ids).into_iter().filter(|i| { let b = assist::path_box(i); b.w().max(b.h()) < 90.0 }).collect();
        let Some(last) = v.last() else { return };
        let h = assist::letter(&v);
        let b = assist::path_box(last);
        if let Some(g) = self.guide
            && g.page == id
            && (b.y1 - g.y).abs() < 1.5 * g.letter
            && b.x0 > g.x0 - 3.0 * g.letter
        {
            return;
        }
        // A new line: judge it from the strokes near the latest one.
        let near: Vec<_> = v.iter().filter(|i| (assist::path_box(i).y1 - b.y1).abs() < 1.2 * h).cloned().collect();
        if near.len() < 2 {
            self.guide = None;
            return;
        }
        if let Some(l) = assist::baseline(&near, h) {
            let y = self.target(page, &l, h);
            self.guide = Some(Guide { page: id, x0: l.x0, y, letter: h });
        }
    }

    /// The level a new line should have: the printed one if there is one, else where it began.
    fn target(&self, page: usize, l: &assist::Base, letter: f32) -> f32 {
        let y = l.y(l.x0);
        match self.rule(page, y) {
            // Writing much smaller than the ruling is left where it is.
            Some((r, gap)) if (r - y).abs() <= 0.51 * gap && letter > 0.25 * gap => r,
            _ => y,
        }
    }

    /// Called every frame. After a pause, level and clean what was written and say what to read.
    pub fn rest(&mut self, ctx: &Context, s: &Shared) -> Option<NeatJob> {
        if self.pending.is_empty() {
            return None;
        }
        if !s.cfg.level && !s.cfg.neat {
            self.pending.clear();
            return None;
        }
        let wait = Duration::from_secs_f32(s.cfg.neat_after.clamp(0.4, 5.0));
        let calm = matches!(self.act, Act::None) && self.edit.is_none() && self.sel.is_none();
        if !calm || self.pen_up.elapsed() < wait {
            ctx.request_repaint_after(wait.saturating_sub(self.pen_up.elapsed()).max(Duration::from_millis(40)));
            return None;
        }
        let id = self.pending[0].0;
        let ids: HashSet<Id> = self.pending.iter().filter(|p| p.0 == id).map(|p| p.1).collect();
        self.pending.retain(|p| p.0 != id);
        let page = self.nb.pages.iter().position(|p| p.id == id && p.items.is_some())?;
        let ink = self.pick(page, &ids);
        if ink.is_empty() {
            return None;
        }
        let mut swap: HashMap<Id, Arc<Item>> = HashMap::new();
        // Writing close by tells how large letters are here.
        let around = assist::path_bounds(&ink).grow(120.0);
        let near: Vec<_> = self.nb.pages[page].items().iter().filter(|i| i.bbox().hits(&around)).flat_map(|i| {
            if i.ink.is_empty() { vec![i.clone()] } else { i.ink.iter().map(|s| Item::new(Kind::Stroke(s.clone()))).collect() }
        }).filter(|i| matches!(&i.kind, Kind::Stroke(s) if !matches!(s.brush, Brush::Shape | Brush::Highlighter))).collect();
        let small: Vec<_> = near.iter().filter(|i| { let b = assist::path_box(i); b.w().max(b.h()) < 60.0 }).cloned().collect();
        let h = if small.is_empty() { assist::large_letters(&ink).unwrap_or(18.0) } else { assist::letter(&small) };

        // Drawings first.
        let mut rest = vec![];
        if s.cfg.help() == Help::Everything && s.cfg.conv_figures {
            let mut lines: Vec<(Id, [P; 2])> = vec![];
            for i in &ink {
                let Kind::Stroke(st) = &i.kind else { continue };
                let b = assist::path_box(i);
                // The bar of a fraction or a root belongs to its formula.
                let bar = b.h() < 0.2 * b.w() && small.iter().filter(|o| o.id != i.id).any(|o| {
                    let r = assist::path_box(o);
                    r.x1 > b.x0 && r.x0 < b.x1 && r.y0 > b.y0 - h * 0.3 && r.y0 < b.y1 + 1.3 * h
                });
                match assist::figure(st, h).filter(|_| !bar) {
                    Some(v) if v.len() == 2 => lines.push((i.id, [v[0], v[1]])),
                    Some(v) => {
                        let mut c = (**i).clone();
                        if let Kind::Stroke(st) = &mut c.kind {
                            c.ink = vec![st.clone()];
                            apply_shape(st, &v);
                        }
                        swap.insert(i.id, Arc::new(c));
                    }
                    None => rest.push(i.clone()),
                }
            }
            let fixed: Vec<[P; 2]> = self.nb.pages[page].items().iter().filter_map(|i| match &i.kind {
                Kind::Stroke(s) if s.brush == Brush::Shape && s.pts.len() == 2 && !ids.contains(&i.id) => Some([(s.pts[0].x, s.pts[0].y), (s.pts[1].x, s.pts[1].y)]),
                _ => None,
            }).collect();
            let mut ends: Vec<[P; 2]> = lines.iter().map(|l| l.1).collect();
            assist::join_ends(&mut ends, &fixed, (0.9 * h).max(12.0));
            for ((id, _), e) in lines.iter().zip(&ends) {
                if let Some(i) = ink.iter().find(|i| i.id == *id) {
                    let mut c = (**i).clone();
                    if let Kind::Stroke(st) = &mut c.kind {
                        c.ink = vec![st.clone()];
                        apply_shape(st, e);
                    }
                    swap.insert(*id, Arc::new(c));
                }
            }
        } else {
            rest = ink.clone();
        }
        // Curves and sketches are neither levelled nor read.
        rest.retain(|i| !assist::drawn(i, h));

        // What is written at a figure or above a drawn fraction bar has its place already.
        let sides: Vec<model::Rect> = self.nb.pages[page].items().iter().filter_map(|i| match &i.kind {
            Kind::Stroke(s) if s.brush == Brush::Shape && !ids.contains(&i.id) => Some(s.pts.windows(2).map(|w| model::Rect::new(w[0].x, w[0].y, w[1].x, w[1].y)).collect::<Vec<_>>()),
            _ => None,
        }).flatten().collect();
        let beside = |r: &[Arc<Item>]| {
            let b = assist::path_bounds(r).grow(1.5 * h);
            sides.iter().any(|s| s.hits(&b))
        };
        let mut rows = vec![];
        for r in assist::rows(&rest) {
            let lh = if r.len() > 2 { assist::letter(&r) } else { h };
            let flat = assist::stacked(&r, lh);
            let mut r = r;
            let mut base = assist::path_bounds(&r).y1;
            if !flat && let Some(b) = assist::baseline(&r, lh) {
                let g = self.guide.filter(|g| g.page == id && (b.y((b.x0 + b.x1) / 2.0) - g.y).abs() < (1.0 + 0.1 * (b.x1 - b.x0) / lh).min(2.2) * lh);
                base = b.y(b.x0);
                if s.cfg.level && !beside(&r) {
                    base = g.map_or_else(|| self.target(page, &b, lh), |g| g.y);
                    r = assist::level(&r, &b, lh, base);
                    self.guide = Some(Guide { page: id, x0: g.map_or(b.x0, |g| g.x0.min(b.x0)), y: base, letter: lh });
                }
            }
            let r: Vec<_> = r.iter().map(|i| {
                let Kind::Stroke(st) = &i.kind else { return i.clone() };
                Arc::new(Item { id: i.id, ink: vec![], kind: Kind::Stroke(assist::soften(st)) })
            }).collect();
            swap.extend(r.iter().map(|i| (i.id, i.clone())));
            rows.push((r, base, lh, flat));
        }
        if swap.is_empty() {
            return None;
        }
        let v: Vec<_> = self.nb.pages[page].items().iter().map(|i| swap.get(&i.id).unwrap_or(i).clone()).collect();
        self.put(page, v);
        // Keep the ink on screen while its tiles are drawn anew.
        let rev = self.nb.pages[page].rev;
        self.fresh.extend(swap.into_values().map(|i| (id, rev, i)));

        let size = self.last_size.filter(|l| l.0 == id).map(|l| l.1);
        let rows = rows.into_iter().map(|(r, base, lh, flat)| self.join_row(page, r, base, lh, flat)).collect();
        let c = &s.cfg;
        let want = Want { thai: c.conv_thai, latin: c.conv_latin, digits: c.conv_digits, math: c.conv_math, strict: c.strict };
        Some(NeatJob { page: id, rows, size, want })
    }

    /// If this ink continues a word or formula that was already made neat, read both together.
    fn join_row(&self, page: usize, mut ink: Vec<Arc<Item>>, base: f32, mut letter: f32, mut stacked: bool) -> Row {
        let mut b = assist::path_bounds(&ink);
        let mut alone = None;
        // Half a word that made no sense may be complete now.
        for (_, l) in self.left.iter().filter(|l| l.0 == self.nb.pages[page].id) {
            let items = self.nb.pages[page].items();
            let there: Vec<_> = l.iter().filter(|o| items.iter().any(|i| Arc::ptr_eq(i, o)) && !ink.iter().any(|i| i.id == o.id)).cloned().collect();
            if there.is_empty() || there.len() + ink.len() > 120 {
                continue;
            }
            let o = assist::path_bounds(&there);
            let gap = (b.x0 - o.x1).max(o.x0 - b.x1);
            if gap < 2.5 * letter && b.y0 < o.y1 && b.y1 > o.y0 && (o.y1 - b.y1).abs() < 1.5 * letter {
                if gap > 0.8 * letter {
                    alone = Some(Box::new(Row { src: ink.clone(), ink: ink.clone(), base, letter, stacked, at: None, before: None, alone: None }));
                }
                ink.extend(there);
                b = assist::path_bounds(&ink);
                letter = assist::letter(&ink);
                stacked = assist::stacked(&ink, letter);
            }
        }
        let mut row = Row { src: ink.clone(), ink, base, letter, stacked, at: None, before: None, alone };
        let hit = self.nb.pages[page].items().iter().filter(|i| !i.ink.is_empty()).find_map(|i| {
            let (r, line, reach) = match &i.kind {
                Kind::Text(t) => {
                    let l = text::layout(t);
                    let [x0, x1, y] = *l.lines.first()?;
                    let y = t.pos[1] + y;
                    (model::Rect::new(t.pos[0] + x0, y - 0.9 * t.size, t.pos[0] + x1, y + 0.3 * t.size), Some(y), 1.1)
                }
                Kind::Math(_) => (i.bbox(), None, 2.2),
                _ => return None,
            };
            let level = b.y0 < r.y1 && b.y1 > r.y0 && line.is_none_or(|y| (y - base).abs() < 0.8 * letter || b.h() < 0.7 * letter);
            (level && b.x0 > r.x0 - 0.5 * letter && b.x0 < r.x1 + reach * letter).then_some((i, r, line))
        });
        let Some((i, r, line)) = hit else { return row };
        let old: Vec<_> = i.ink.iter().map(|s| Item::new(Kind::Stroke(s.clone()))).collect();
        let o = assist::path_bounds(&old);
        // The old ink and its neat form differ a little in width: carry the new strokes over accordingly.
        let dx = |x: f32| if x > r.x1 { o.x1 - r.x1 } else { o.x0 + (x - r.x0) / r.w().max(1.0) * o.w() - x };
        let whole = dx((b.x0 + b.x1) / 2.0);
        let dy = if line.is_some() { 0.0 } else { (o.y0 + o.y1 - r.y0 - r.y1) / 2.0 };
        let mut all = old;
        all.extend(row.ink.iter().map(|i| {
            let mut c = (**i).clone();
            c.transform([0.0; 2], 1.0, 1.0, 0.0, [whole, dy]);
            Arc::new(c)
        }));
        row.src.push(i.clone());
        row.letter = assist::letter(&all);
        row.stacked = assist::stacked(&all, row.letter);
        row.base = line.unwrap_or(base);
        row.at = Some((r.x0, r.y0));
        row.before = Some(i.kind.clone());
        row.ink = all;
        row
    }

    /// Put finished readings on the page, unless the writer has moved on in the same place.
    pub fn neat_done(&mut self, page: Id, lines: Vec<Outcome>) {
        let Some(k) = self.nb.pages.iter().position(|p| p.id == page && p.items.is_some()) else { return };
        for l in lines {
            let l = match l {
                Ok(l) => l,
                Err(mut ink) => {
                    ink.retain(|i| matches!(i.kind, Kind::Stroke(_)));
                    self.left.retain(|o| o.0 != page || !o.1.iter().any(|a| ink.iter().any(|b| a.id == b.id)));
                    self.left.push((page, ink));
                    let n = self.left.len().saturating_sub(12);
                    self.left.drain(..n);
                    continue;
                }
            };
            if !l.src.iter().all(|o| self.nb.pages[k].items().iter().any(|i| Arc::ptr_eq(i, o))) {
                continue; // undone, erased or changed meanwhile
            }
            let near = l.area.grow(l.area.h().min(40.0) * 0.5);
            let more = self.pending.iter().any(|p| p.0 == page && self.nb.pages[k].items().iter().any(|i| i.id == p.1 && assist::path_box(i).hits(&near)));
            let live = match &self.act {
                Act::Draw { page, stroke, .. } => *page == k && stroke.pts.iter().any(|p| near.contains(p.x, p.y)),
                Act::None => false,
                _ => true,
            };
            if more || live || self.sel.is_some() {
                // Read it again together with what is being added.
                self.pending.extend(l.src.iter().filter(|i| matches!(i.kind, Kind::Stroke(_))).map(|i| (page, i.id)));
                continue;
            }
            if let Kind::Text(t) = &l.new.kind {
                self.last_size = Some((page, t.size));
            }
            let (rev, before) = (self.nb.pages[k].rev, self.nb.pages[k].items.clone().unwrap_or_default());
            self.hist.replace(&mut self.nb, page, &l.src, &l.new);
            self.carry_items(k, rev, &before);
            self.to_index.insert(page);
            self.touch();
        }
    }

    fn draw_guide(&self, painter: &Painter, lay: &[Pos2], s: &Shared, t: &look::Theme) {
        let Some(g) = self.guide.filter(|_| s.cfg.level && matches!(s.tool, Tool::Pen | Tool::Pencil)) else { return };
        let since = self.pen_up.elapsed().as_secs_f32();
        if since > 8.0 && !self.drawing() {
            return;
        }
        let Some(i) = self.nb.pages.iter().position(|p| p.id == g.page) else { return };
        let o = self.to_screen(lay[i]);
        let right = (self.nb.pages[i].size[0] - 12.0).min(g.x0 + 2000.0);
        let y = o.y + (g.y + 0.06 * g.letter) * self.zoom;
        let line = [pos2(o.x + (g.x0 - 0.8 * g.letter).max(4.0) * self.zoom, y), pos2(o.x + right * self.zoom, y)];
        painter.with_clip_rect(self.view).extend(Shape::dashed_line(&line, Stroke2::new(1.2, t.accent.gamma_multiply(0.5)), 5.0, 6.0));
        painter.ctx().request_repaint_after(Duration::from_secs_f32((8.1 - since).max(0.1)));
    }

    // ------------------------------------------------------------ endless and extra pages

    /// Let an endless page reach past what is written and what is on screen.
    fn stretch(&mut self, lay: &[Pos2]) {
        let i = self.cur;
        let end = self.to_doc(self.view.right_bottom()) - lay.get(i).copied().unwrap_or_default();
        let Some(p) = self.nb.pages.get_mut(i).filter(|p| p.endless) else { return };
        let [cx, cy] = if p.items.is_some() { p.content_end() } else { [0.0; 2] };
        for (k, need) in [(0, end.x.max(cx)), (1, end.y.max(cy))] {
            // Grow in steps, so the layout does not change with every scroll event.
            if need + 300.0 > p.size[k] {
                p.size[k] = (((need + 300.0) / 800.0).ceil() * 800.0).clamp(800.0, 60_000.0);
            }
        }
    }

    fn overscroll(&mut self, ctx: &Context, past: Vec2, moved: Vec2, s: &Shared) {
        let h = s.cfg.horizontal;
        let (past, moved) = if h { (past.x, moved.x) } else { (past.y, moved.y) };
        let last = self.nb.pages.last().is_some_and(|p| !p.endless) && s.cfg.scroll_adds;
        if past > 0.0 && moved > 0.0 && last {
            self.over_at = Instant::now();
            if !self.over_done {
                self.over += past * self.zoom;
            }
        } else if moved < 0.0 {
            self.over = 0.0;
        }
        let idle = self.over_at.elapsed();
        if self.over_done {
            // One page for one push: wheel and touchpad have to come to rest in between.
            if idle > Duration::from_millis(350) {
                self.over_done = false;
            }
            return;
        }
        if self.over <= 0.0 {
            return;
        }
        if idle > Duration::from_millis(900) {
            self.over = 0.0;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        if self.over >= OVER {
            self.over = 0.0;
            self.over_done = true;
            self.hist.edit_pages(&mut self.nb, |n| n.pages.push(n.blank()));
            self.pages_changed();
            let n = self.nb.pages.len() - 1;
            self.goto = Some(n);
        }
    }

    fn draw_overscroll(&self, painter: &Painter, s: &Shared, t: &look::Theme) {
        if self.over < 12.0 {
            return;
        }
        let k = (self.over / OVER).min(1.0);
        let c = if s.cfg.horizontal { self.view.right_center() - vec2(150.0, 0.0) } else { self.view.center_bottom() - vec2(0.0, 58.0) };
        let r = Rect::from_center_size(c, vec2(270.0, 56.0));
        painter.rect(r, 28.0, t.card, Stroke2::new(1.0, t.line), StrokeKind::Outside);
        let at = r.left_center() + vec2(30.0, 0.0);
        painter.circle_stroke(at, 16.0, Stroke2::new(3.0, t.line));
        let arc: Vec<Pos2> = (0..=40).map(|i| i as f32 / 40.0 * k * std::f32::consts::TAU).map(|a| at + vec2(a.sin(), -a.cos()) * 16.0).collect();
        painter.line(arc, Stroke2::new(3.5, t.accent));
        painter.text(at, Align2::CENTER_CENTER, ic::PLUS, FontId::proportional(16.0), t.accent);
        painter.text(r.left_center() + vec2(58.0, 0.0), Align2::LEFT_CENTER, s.t("เลื่อนต่อเพื่อเพิ่มหน้าใหม่", "Keep scrolling to add a page"), FontId::proportional(15.0), t.ink);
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
                Background::Paper { color, .. } => c32(if s.night { crate::render::night_paper(*color) } else { *color }),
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
                let (mut pw, mut ph) = ((p.size[0] * scale).ceil() as i32, (p.size[1] * scale).ceil() as i32);
                if p.endless {
                    // Whole tiles, so they stay valid when the page grows.
                    (pw, ph) = ((pw + TILE - 1) / TILE * TILE, (ph + TILE - 1) / TILE * TILE);
                }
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
            let p = &self.nb.pages[i];
            let mut sc = Scene::of(p, &self.assets);
            sc.night = s.night;
            if p.endless {
                sc.size = [1e6, 1e6];
                if let Some(Background::Paper { kind, .. }) = &mut sc.bg
                    && !kind.endless()
                {
                    *kind = model::Paper::Ruled;
                }
            }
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
                mesh(painter, st, o, self.zoom, self.dark(i));
            }
            stale
        });
        self.fresh = fresh;
        let old = frame.saturating_sub(90);
        if self.tiles.map.len() > 48 {
            self.tiles.map.retain(|_, t| t.used >= old);
        }
    }

    /// Hand the page being worked on to whoever shows it.
    fn share(&mut self, lay: &[Pos2], s: &Shared) {
        let busy = match &self.act {
            Act::Draw { page, .. } | Act::Edge { page, .. } | Act::Erase { page, .. } => Some(*page),
            _ => None,
        };
        if let Some(p) = busy {
            self.shared = (self.cur, p);
        } else if self.shared.0 != self.cur || self.shared.1 >= self.nb.pages.len() {
            self.shared = (self.cur, self.cur);
        }
        let i = self.shared.1;
        let (Some(p), Some(o)) = (self.nb.pages.get(i), lay.get(i)) else { return };
        if p.items.is_none() {
            return;
        }
        let mut scene = Scene::of(p, &self.assets);
        scene.night = s.night;
        scene.hide = self.replay_hide.clone();
        if p.endless {
            scene.size = [1e6, 1e6];
            if let Some(Background::Paper { kind, .. }) = &mut scene.bg
                && !kind.endless()
            {
                *kind = model::Paper::Ruled;
            }
        }
        let free = self.free();
        let c = self.to_doc(free.center()) - o.to_vec2();
        let size = [(free.width() / self.zoom).min(scene.size[0]), (free.height() / self.zoom).min(scene.size[1])];
        let at = |v: f32, k: usize| (v - size[k] / 2.0).clamp(0.0, scene.size[k] - size[k]);
        let paper = match &p.bg {
            Background::Paper { color, .. } if s.night => crate::render::night_paper(*color),
            Background::Paper { color, .. } => *color,
            _ => [255; 4],
        };
        let live = match &self.act {
            Act::Draw { page, stroke, .. } | Act::Edge { page, stroke, .. } if *page == i => Some(Item::new(Kind::Stroke(stroke.clone()))),
            _ => None,
        };
        let over = if matches!(self.act, Act::Laser) { 0.0 } else { self.laser_up.elapsed().as_secs_f32() - s.cfg.laser_hold.clamp(0.3, 20.0) };
        crate::share::publish(crate::share::Snap {
            page: p.id,
            number: i + 1,
            live,
            paper,
            view: [at(c.x, 0), at(c.y, 1), size[0], size[1]],
            laser: self.laser.iter().map(|l| l.iter().map(|q| [q.x - o.x, q.y - o.y]).collect()).collect(),
            fade: 1.0 - (over / 0.6).clamp(0.0, 1.0),
            scene,
        });
    }

    fn draw_live(&mut self, painter: &Painter, lay: &[Pos2], s: &Shared) {
        let ppp = painter.ctx().pixels_per_point();
        let t = look::theme(painter.ctx());
        match &self.act {
            Act::Draw { page, stroke, .. } => mesh(painter, stroke, self.origin(lay[*page], ppp), self.zoom, self.dark(*page)),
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
        if let Some(r) = &self.ruler {
            r.draw(painter, |p| self.to_screen(p), self.zoom, &t);
        }
        if let Act::Edge { page, stroke, .. } = &self.act {
            mesh(painter, stroke, self.origin(lay[*page], ppp), self.zoom, self.dark(*page));
            let (a, b) = (stroke.pts[0], stroke.pts[1]);
            let cm = (a.x - b.x).hypot(a.y - b.y) / crate::ruler::CM;
            let at = self.to_screen(lay[*page] + vec2(b.x, b.y)) + vec2(16.0, -26.0);
            let g = painter.layout_no_wrap(format!("{cm:.1} cm"), FontId::proportional(14.0), t.ink);
            painter.rect_filled(Rect::from_min_size(at, g.size()).expand2(vec2(7.0, 3.0)), 7.0, t.card);
            painter.galley(at, g, t.ink);
        }
        // All of it stays while the pen is down or comes back in time, and then goes together.
        let over = if matches!(self.act, Act::Laser) { 0.0 } else { self.laser_up.elapsed().as_secs_f32() - s.cfg.laser_hold.clamp(0.3, 20.0) };
        const FADE: f32 = 0.6;
        if over > FADE {
            self.laser.clear();
        }
        let a = 1.0 - (over / FADE).clamp(0.0, 1.0);
        if !self.laser.is_empty() {
            painter.ctx().request_repaint_after(Duration::from_secs_f32((-over).max(0.0)));
        }
        for l in &self.laser {
            let v: Vec<Pos2> = l.iter().map(|p| self.to_screen(*p)).collect();
            painter.line(v.clone(), Stroke2::new(10.0, Color32::from_rgba_unmultiplied(255, 40, 40, (70.0 * a) as u8)));
            painter.line(v, Stroke2::new(3.5, Color32::from_rgba_unmultiplied(255, 60, 50, (255.0 * a) as u8)));
        }
    }

    fn cursor(&self, ctx: &Context, resp: &Response, painter: &Painter, s: &Shared, t: &look::Theme) {
        let Some(p) = resp.hover_pos() else { return };
        if ctx.egui_is_using_pointer() && matches!(self.act, Act::None) {
            return;
        }
        if let Some(r) = &self.ruler
            && s.tool != Tool::Laser
            && !matches!(self.act, Act::Draw { .. } | Act::Erase { .. })
            && matches!(r.hit(self.to_doc(p), self.zoom), Some(Hit::Body | Hit::Turn | Hit::Close))
        {
            ctx.set_cursor_icon(if matches!(self.act, Act::Ruler { .. }) { CursorIcon::Grabbing } else { CursorIcon::Grab });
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
                    let mut pr = s.preset(s.tool);
                    if s.tool != Tool::Highlighter {
                        pr.color = crate::render::ink_on(pr.color, self.dark(self.hover.map_or(self.cur, |h| h.0)));
                    }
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
        let fig = self.figure();
        if let (Drag::Knob { k, to }, Some(st)) = (drag, &fig) {
            if let Some(v) = self.reshaped(k, to) {
                let mut st = st.clone();
                apply_shape(&mut st, &v);
                mesh(painter, &st, o, self.zoom, self.dark(page));
                measures(painter, &v, at, t);
                for p in geometry::knobs(&v) {
                    painter.circle(at(p.0, p.1), 5.0, t.card, Stroke2::new(2.0, t.accent));
                }
            }
            return;
        }
        if drag != Drag::No {
            // Drag a picture of the selection instead of re-rendering it.
            if x.tex.is_none() {
                let k = (self.zoom * ppp).min(2048.0 / r.w().max(r.h()).max(1.0));
                let mut sc = Scene::of(&self.nb.pages[page], &self.assets);
                sc.dark = self.dark(page);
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
                Drag::No | Drag::Knob { .. } => at(x, y),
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
        let b = Rect::from_min_max(at(r.x0, r.y0), at(r.x1, r.y1)).expand(if fig.is_some() { 20.0 } else { 5.0 });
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
        if let Some(st) = &fig {
            let v = geometry::path(st);
            measures(painter, &v, at, t);
            for (k, q) in geometry::knobs(&v).into_iter().enumerate() {
                let p = at(q.0, q.1);
                let h = ui.interact(Rect::from_center_size(p, vec2(26.0, 26.0)), ui.scope_id().with(("knob", k)), Sense::drag()).on_hover_cursor(CursorIcon::Move);
                painter.circle(p, if h.hovered() { 7.5 } else { 5.5 }, t.card, Stroke2::new(2.0, t.accent));
                if h.is_pointer_button_down_on()
                    && let Some(x) = &mut self.sel
                {
                    x.drag = Drag::Knob { k, to: q };
                    self.act = Act::Select;
                }
            }
        }
        if !matches!(self.act, Act::None) {
            return;
        }
        // Floating actions, kept inside the view.
        let inks = self.selected().iter().any(|i| matches!(&i.kind, Kind::Stroke(s) if s.brush != Brush::Shape));
        let mut y = b.top() - 82.0;
        let free = self.free();
        if y < free.top() + 6.0 {
            y = (b.bottom() + 14.0).min(free.bottom() - 52.0);
        }
        let x0 = (b.center().x - 250.0).clamp(free.left() + 6.0, (free.right() - 540.0).max(free.left() + 6.0));
        Area::new(ui.scope_id().with("selbar")).order(Order::Middle).fixed_pos(pos2(x0, y)).show(&ctx, |ui| {
            Frame::popup(ui.style()).inner_margin(4).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if inks {
                        if look::tool(ui, ic::TEXT_T, false, s.t("แปลงเป็นข้อความ", "Convert to text")).clicked() {
                            s.asks.push(Ask::Convert(What::Text));
                        }
                        if look::tool(ui, ic::FUNCTION, false, s.t("แปลงเป็นสมการ", "Convert to a formula")).clicked() {
                            s.asks.push(Ask::Convert(What::Math));
                        }
                        look::sep(ui);
                    }
                    let sel = self.selected();
                    let graph = sel.iter().any(|i| matches!(i.kind, Kind::Graph(_)));
                    let plots = sel.iter().any(|i| match &i.kind {
                        Kind::Math(m) => crate::graph::parse(&m.latex).is_ok(),
                        Kind::Text(t) => t.text.len() > 2 && crate::graph::parse(&t.text).is_ok(),
                        _ => false,
                    });
                    if (graph || plots) && look::tool(ui, ic::GRAPH, false, if graph { s.t("แก้กราฟนี้", "Change this graph") } else { s.t("วาดกราฟของสมการนี้", "Plot this equation") }).clicked() {
                        s.asks.push(Ask::Plot);
                    }
                    if let Some((ink, text)) = teachable(&sel)
                        && look::tool(ui, ic::SIGNATURE, false, s.t("สอนว่าลายมือนี้คือคำว่าอะไร", "Teach what this handwriting says")).clicked()
                    {
                        s.asks.push(Ask::Teach(ink, text));
                    }
                    if self.selected().iter().any(|i| !i.ink.is_empty()) && look::tool(ui, ic::ARROW_COUNTER_CLOCKWISE, false, s.t("กลับเป็นลายมือเดิม", "Back to my handwriting")).clicked() {
                        self.unneat();
                    }
                    let shape = sel.iter().find_map(|i| if let Kind::Stroke(s) = &i.kind { (s.brush == Brush::Shape).then(|| s.clone()) } else { None });
                    if let Some(st) = shape {
                        for (g, k, tip) in [(ic::MINUS, 1.0 / 1.25, s.t("เส้นบางลง", "Thinner")), (ic::PLUS, 1.25, s.t("เส้นหนาขึ้น", "Thicker"))] {
                            if look::tool(ui, g, false, tip).clicked() {
                                self.map_shapes(|s| s.width = (s.width * k).clamp(0.3, 60.0));
                            }
                        }
                        if look::tool(ui, ic::DASHED, st.dashed, s.t("เส้นประ", "Dashed line")).clicked() {
                            self.map_shapes(|s| s.dashed = !st.dashed);
                        }
                        if ink::closed(&st) && look::tool(ui, ic::FILL, st.fill.is_some(), s.t("ระบายพื้น", "Fill")).clicked() {
                            let on = st.fill.is_none();
                            self.map_shapes(|s| s.fill = (on && ink::closed(s)).then_some([s.color[0], s.color[1], s.color[2], 60]));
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
        let dark = self.dark(e.page);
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
        let col = c32(if e.text.fill.is_none() { crate::render::ink_on(e.text.color, dark) } else { e.text.color });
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

/// One line of handwriting, bare or already made neat, that could serve as a lesson.
fn teachable(sel: &[Arc<Item>]) -> Option<(Vec<Arc<Item>>, String)> {
    let bare = |s: &Stroke| !matches!(s.brush, Brush::Shape | Brush::Highlighter);
    let (mut ink, mut text) = (vec![], vec![]);
    for i in sel {
        match &i.kind {
            Kind::Stroke(s) if bare(s) => ink.push(i.clone()),
            Kind::Text(t) if !i.ink.is_empty() => {
                ink.extend(i.ink.iter().map(|s| Item::new(Kind::Stroke(s.clone()))));
                text.push(t.text.clone());
            }
            _ => return None,
        }
    }
    (!ink.is_empty() && ink.len() < 150 && assist::rows(&ink).len() == 1).then(|| (ink, text.join(" ")))
}

/// A figure from the shape tool or a held pen, however small and rough.
fn exact(pts: &[Pt]) -> Option<Vec<P>> {
    geometry::clean(pts, 4.0).or_else(|| ink::recognize(pts))
}

/// Lengths of the sides and sizes of the angles, beside a figure in hand.
fn measures(painter: &Painter, v: &[P], at: impl Fn(f32, f32) -> Pos2, t: &look::Theme) {
    let label = |p: Pos2, s: String, c: Color32| {
        let g = painter.layout_no_wrap(s, FontId::proportional(12.5), c);
        let r = Align2::CENTER_CENTER.anchor_size(p, g.size());
        painter.rect_filled(r.expand2(vec2(5.0, 2.0)), 6.0, t.card.gamma_multiply(0.92));
        painter.galley(r.min, g, c);
    };
    let cm = |d: f32| format!("{:.1} cm", d / crate::ruler::CM);
    match geometry::form(v) {
        geometry::Form::Round { c, u, v } => {
            let (a, b) = (u.0.hypot(u.1), v.0.hypot(v.1));
            let s = if (a - b).abs() < 0.05 { format!("r {}", cm(a)) } else { format!("{} × {}", cm(2.0 * a), cm(2.0 * b)) };
            label(at(c.0, c.1), s, t.ink);
        }
        geometry::Form::Corners { ring } if v.len() < 9 => {
            let m = v.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0 / v.len() as f32, s.1 + p.1 / v.len() as f32));
            for w in v.windows(2) {
                let (p, q) = (at(w[0].0, w[0].1), at(w[1].0, w[1].1));
                if p.distance(q) < 46.0 {
                    continue;
                }
                let n = (q - p).normalized().rot90();
                let c = p.lerp(q, 0.5);
                let out = if ring && n.dot(at(m.0, m.1) - c) > 0.0 { -n } else { n };
                // Clear of the line, whichever way it runs.
                label(c + out * (12.0 + 26.0 * out.x.abs() + 9.0 * out.y.abs()), cm(geometry::dist(w[0], w[1])), t.ink);
            }
            for (q, into, d) in geometry::angles(v) {
                let far = (20.0 / (d / 2.0).to_radians().sin().max(0.1)).clamp(26.0, 64.0);
                label(at(q.0, q.1) + vec2(into.0, into.1) * far, format!("{d:.0}°"), t.accent);
            }
        }
        _ => {}
    }
}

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
fn mesh(painter: &Painter, s: &Stroke, o: Pos2, zoom: f32, dark: bool) {
    let pts = ink::flatten(s, 3.0 / zoom);
    let hl = s.brush == Brush::Highlighter;
    let mut c = s.color;
    match s.brush {
        Brush::Highlighter => c[3] = c[3] / 2,
        Brush::Pencil => c[3] = (c[3] as f32 * 0.8) as u8,
        _ => {}
    }
    if !hl {
        c = crate::render::ink_on(c, dark);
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
