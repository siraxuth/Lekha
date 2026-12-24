//! The document: notebooks, pages and the things you can put on a page.
//! All coordinates are PDF points (1/72 inch), y pointing down.

use serde::{Deserialize, Serialize};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

pub type Id = u64;
pub type Rgba = [u8; 4];

/// Unique across machines for practical purposes: time in the high bits, a counter in the low.
pub fn new_id() -> Id {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed) & 0xfff;
    ((now_ms() as u64) << 12) | n
}

/// Unique across all pages, loads and undo steps, so a cached picture is never mistaken for a newer one.
pub fn next_rev() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub const EMPTY: Rect = Rect { x0: f32::MAX, y0: f32::MAX, x1: f32::MIN, y1: f32::MIN };
    pub fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self { x0: x0.min(x1), y0: y0.min(y1), x1: x0.max(x1), y1: y0.max(y1) }
    }
    pub fn xywh(r: [f32; 4]) -> Self {
        Self::new(r[0], r[1], r[0] + r[2], r[1] + r[3])
    }
    pub fn add(&mut self, x: f32, y: f32) {
        self.x0 = self.x0.min(x);
        self.y0 = self.y0.min(y);
        self.x1 = self.x1.max(x);
        self.y1 = self.y1.max(y);
    }
    pub fn union(&self, o: &Rect) -> Rect {
        Rect { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }
    pub fn grow(&self, d: f32) -> Rect {
        Rect { x0: self.x0 - d, y0: self.y0 - d, x1: self.x1 + d, y1: self.y1 + d }
    }
    pub fn hits(&self, o: &Rect) -> bool {
        self.x0 <= o.x1 && o.x0 <= self.x1 && self.y0 <= o.y1 && o.y0 <= self.y1
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }
    pub fn w(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn h(&self) -> f32 {
        self.y1 - self.y0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
    /// Pressure, 0..=1.
    pub p: f32,
    /// Milliseconds since the stroke began.
    pub t: u32,
}

/// Points are stored as delta-encoded integers (1/100 pt): small once gzipped, and still JSON.
mod pts_codec {
    use super::Pt;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(v: &[Pt], s: S) -> Result<S::Ok, S::Error> {
        let mut out = Vec::with_capacity(v.len() * 4);
        let mut last = [0i64; 4];
        for p in v {
            let cur = [
                (p.x * 100.0).round() as i64,
                (p.y * 100.0).round() as i64,
                (p.p * 1000.0).round() as i64,
                p.t as i64,
            ];
            for i in 0..4 {
                out.push(cur[i] - last[i]);
            }
            last = cur;
        }
        out.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Pt>, D::Error> {
        let raw = Vec::<i64>::deserialize(d)?;
        let mut last = [0i64; 4];
        Ok(raw
            .chunks_exact(4)
            .map(|c| {
                for i in 0..4 {
                    last[i] = last[i].saturating_add(c[i]);
                }
                Pt {
                    x: last[0] as f32 / 100.0,
                    y: last[1] as f32 / 100.0,
                    p: (last[2] as f32 / 1000.0).clamp(0.0, 1.0),
                    t: last[3].clamp(0, u32::MAX as i64) as u32,
                }
            })
            .collect())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Brush {
    Fountain,
    Ball,
    Brush,
    Pencil,
    Highlighter,
    /// Straight-edged geometry from the shape tool: never smoothed, constant width.
    Shape,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub brush: Brush,
    pub color: Rgba,
    pub width: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Rgba>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dashed: bool,
    #[serde(with = "pts_codec")]
    pub pts: Vec<Pt>,
    /// Wall-clock start; lets audio playback follow the ink.
    #[serde(default)]
    pub at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Text {
    pub pos: [f32; 2],
    pub width: f32,
    pub text: String,
    pub font: String,
    pub size: f32,
    pub color: Rgba,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub underline: bool,
    /// 0 left, 1 centre, 2 right.
    #[serde(default)]
    pub align: u8,
    #[serde(default)]
    pub fill: Option<Rgba>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Math {
    pub pos: [f32; 2],
    pub size: f32,
    pub color: Rgba,
    pub latex: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    /// x, y, width, height before rotation about the centre.
    pub rect: [f32; 4],
    pub asset: String,
    #[serde(default)]
    pub rot: f32,
}

/// Study tape: hides what is underneath until tapped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tape {
    pub rect: [f32; 4],
    pub color: Rgba,
    #[serde(default)]
    pub open: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Stroke(Stroke),
    Text(Text),
    Math(Math),
    Picture(Picture),
    Tape(Tape),
    Graph(crate::graph::Graph),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: Id,
    /// The handwriting this was made from, so it can always be brought back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ink: Vec<Stroke>,
    #[serde(flatten)]
    pub kind: Kind,
}

impl Item {
    pub fn new(kind: Kind) -> Arc<Item> {
        Arc::new(Item { id: new_id(), ink: vec![], kind })
    }

    pub fn bbox(&self) -> Rect {
        match &self.kind {
            Kind::Stroke(s) => {
                let mut r = Rect::EMPTY;
                for p in &s.pts {
                    r.add(p.x, p.y);
                }
                // The brush pen swells to twice its nominal width.
                r.grow(s.width * 1.1 + 0.5)
            }
            Kind::Text(t) => {
                let h = crate::text::layout(t).height;
                Rect::xywh([t.pos[0], t.pos[1], t.width, h.max(t.size)])
            }
            Kind::Math(m) => {
                let (w, h) = crate::text::math_size(m);
                Rect::xywh([m.pos[0], m.pos[1], w, h])
            }
            Kind::Picture(p) => {
                let [x, y, w, h] = p.rect;
                let (cx, cy) = (x + w / 2.0, y + h / 2.0);
                let (s, c) = p.rot.sin_cos();
                let mut r = Rect::EMPTY;
                for (dx, dy) in [(-w, -h), (w, -h), (w, h), (-w, h)] {
                    let (dx, dy) = (dx / 2.0, dy / 2.0);
                    r.add(cx + dx * c - dy * s, cy + dx * s + dy * c);
                }
                r
            }
            Kind::Tape(t) => Rect::xywh(t.rect),
            // The names of the axes stand a little outside.
            Kind::Graph(g) => Rect::xywh([g.pos[0], g.pos[1], g.size[0], g.size[1]]).grow(22.0 * (g.size[0].min(g.size[1]) / 300.0).clamp(0.35, 3.0)),
        }
    }

    /// Scale by (`sx`, `sy`) about `o`, then rotate by `rot` about `o`, then move by `d`.
    pub fn transform(&mut self, o: [f32; 2], sx: f32, sy: f32, rot: f32, d: [f32; 2]) {
        let (sn, cs) = rot.sin_cos();
        let f = |x: f32, y: f32| {
            let (x, y) = ((x - o[0]) * sx, (y - o[1]) * sy);
            (x * cs - y * sn + o[0] + d[0], x * sn + y * cs + o[1] + d[1])
        };
        let avg = (sx.abs() * sy.abs()).sqrt();
        for s in &mut self.ink {
            for p in &mut s.pts {
                (p.x, p.y) = f(p.x, p.y);
            }
            s.width *= avg;
        }
        match &mut self.kind {
            Kind::Stroke(s) => {
                for p in &mut s.pts {
                    (p.x, p.y) = f(p.x, p.y);
                }
                s.width *= avg;
            }
            Kind::Text(t) => {
                (t.pos[0], t.pos[1]) = f(t.pos[0], t.pos[1]);
                t.width = (t.width * sx.abs()).max(12.0);
                t.size = (t.size * avg).clamp(2.0, 400.0);
            }
            Kind::Math(m) => {
                (m.pos[0], m.pos[1]) = f(m.pos[0], m.pos[1]);
                m.size = (m.size * avg).clamp(2.0, 400.0);
            }
            Kind::Picture(p) => {
                let [x, y, w, h] = p.rect;
                let (cx, cy) = f(x + w / 2.0, y + h / 2.0);
                let (w, h) = (w * sx.abs(), h * sy.abs());
                p.rect = [cx - w / 2.0, cy - h / 2.0, w, h];
                p.rot += rot;
            }
            Kind::Tape(t) => {
                let (x, y) = f(t.rect[0], t.rect[1]);
                t.rect = [x, y, t.rect[2] * sx.abs(), t.rect[3] * sy.abs()];
            }
            // Axes stay level; only the middle goes round.
            Kind::Graph(g) => {
                let [w, h] = g.size;
                let (cx, cy) = f(g.pos[0] + w / 2.0, g.pos[1] + h / 2.0);
                g.size = [(w * sx.abs()).max(40.0), (h * sy.abs()).max(40.0)];
                g.pos = [cx - g.size[0] / 2.0, cy - g.size[1] / 2.0];
            }
        }
    }

    pub fn shifted(&self, dx: f32, dy: f32) -> Arc<Item> {
        let mut c = self.clone();
        c.id = new_id();
        c.transform([0.0; 2], 1.0, 1.0, 0.0, [dx, dy]);
        Arc::new(c)
    }

    pub fn set_color(&mut self, col: Rgba) {
        let rgb = |c: &mut Rgba| c[..3].copy_from_slice(&col[..3]);
        self.ink.iter_mut().for_each(|s| rgb(&mut s.color));
        match &mut self.kind {
            Kind::Stroke(s) => rgb(&mut s.color),
            Kind::Text(t) => rgb(&mut t.color),
            Kind::Math(m) => rgb(&mut m.color),
            Kind::Tape(t) => rgb(&mut t.color),
            Kind::Graph(g) => match &mut g.curves[..] {
                [one] => rgb(&mut one.color),
                _ => rgb(&mut g.color),
            },
            Kind::Picture(_) => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Paper {
    Blank,
    Ruled,
    RuledNarrow,
    Dotted,
    Grid,
    Graph,
    Isometric,
    Cornell,
    Legal,
    Music,
    Todo,
    Weekly,
}

impl Paper {
    /// Patterns that make sense without an edge.
    pub fn endless(self) -> bool {
        matches!(self, Paper::Blank | Paper::Ruled | Paper::RuledNarrow | Paper::Dotted | Paper::Grid | Paper::Graph)
    }
    pub const ALL: [Paper; 12] = [
        Paper::Blank, Paper::Ruled, Paper::RuledNarrow, Paper::Dotted, Paper::Grid, Paper::Graph,
        Paper::Isometric, Paper::Cornell, Paper::Legal, Paper::Music, Paper::Todo, Paper::Weekly,
    ];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Background {
    Paper { kind: Paper, color: Rgba },
    Pdf { asset: String, page: usize },
    Image { asset: String },
}

pub type Items = Arc<Vec<Arc<Item>>>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Page {
    pub id: Id,
    pub size: [f32; 2],
    pub bg: Background,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bookmarked: bool,
    /// Has no right or bottom edge: `size` grows with what is written.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub endless: bool,
    /// Outline entry shown in the sidebar.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub heading: String,
    /// Searchable text: typed text, PDF text and recognised handwriting.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub index: String,
    /// `None` until the page is first needed.
    #[serde(skip)]
    pub items: Option<Items>,
    #[serde(skip)]
    pub dirty: bool,
    /// Bumped on every visible change; the renderer compares it.
    #[serde(skip)]
    pub rev: u64,
}

impl Page {
    pub fn new(size: [f32; 2], bg: Background) -> Self {
        Self {
            id: new_id(),
            size,
            bg,
            bookmarked: false,
            endless: false,
            heading: String::new(),
            index: String::new(),
            items: Some(Arc::default()),
            dirty: true,
            rev: 1,
        }
    }
    /// Bottom right corner of what is on the page.
    pub fn content_end(&self) -> [f32; 2] {
        let b = self.items().iter().fold(Rect::EMPTY, |r, i| r.union(&i.bbox()));
        [b.x1.max(0.0), b.y1.max(0.0)]
    }
    /// Size to print or export: an endless page ends a little after its content.
    pub fn extent(&self) -> [f32; 2] {
        if !self.endless {
            return self.size;
        }
        let [x, y] = self.content_end();
        [(x + 40.0).clamp(A4[0], 14_000.0), (y + 40.0).clamp(A4[1], 14_000.0)]
    }
    pub fn items(&self) -> &[Arc<Item>] {
        self.items.as_ref().map_or(&[], |v| v)
    }
    pub fn set_items(&mut self, items: Items) {
        self.items = Some(items);
        self.dirty = true;
        self.rev = next_rev();
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recording {
    pub asset: String,
    pub started: i64,
    pub ms: u64,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Notebook {
    /// Format version, so future releases can migrate instead of guessing.
    pub format: u32,
    pub id: Id,
    pub created: i64,
    pub modified: i64,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub cover: u8,
    #[serde(default)]
    pub last_page: usize,
    pub template: Background,
    pub page_size: [f32; 2],
    /// New pages have no end.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub endless: bool,
    #[serde(default)]
    pub recordings: Vec<Recording>,
    pub pages: Vec<Page>,
}

pub const FORMAT: u32 = 1;
pub const A4: [f32; 2] = [595.0, 842.0];

impl Notebook {
    pub fn new(size: [f32; 2], template: Background, cover: u8) -> Self {
        let now = now_ms();
        Self {
            format: FORMAT,
            id: new_id(),
            created: now,
            modified: now,
            favorite: false,
            cover,
            last_page: 0,
            page_size: size,
            endless: false,
            recordings: vec![],
            pages: vec![Page::new(size, template.clone())],
            template,
        }
    }
    /// An empty page like the others in this notebook.
    pub fn blank(&self) -> Page {
        let mut p = Page::new(self.page_size, self.template.clone());
        p.endless = self.endless;
        p
    }
}

enum Edit {
    Items { page: Id, before: Items, after: Items },
    Pages { before: Vec<Page>, after: Vec<Page> },
}

/// Undo keeps whole snapshots. Items are shared `Arc`s, so a snapshot only costs pointers.
#[derive(Default)]
pub struct History {
    undo: Vec<Edit>,
    redo: Vec<Edit>,
}

impl History {
    const LIMIT: usize = 300;

    fn push(&mut self, e: Edit) {
        self.redo.clear();
        self.undo.push(e);
        if self.undo.len() > Self::LIMIT {
            self.undo.remove(0);
        }
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Replace a page's items, remembering the old ones.
    pub fn set_items(&mut self, nb: &mut Notebook, page: usize, items: Vec<Arc<Item>>) {
        let Some(p) = nb.pages.get_mut(page) else { return };
        let before = p.items.clone().unwrap_or_default();
        let after = Arc::new(items);
        p.set_items(after.clone());
        self.push(Edit::Items { page: p.id, before, after });
    }

    /// Put `new` in place of `old`, now and in every remembered state that holds exactly these
    /// items, as if they had been that way from the start. Does nothing when the page has moved
    /// on: the items were undone, erased or changed.
    pub fn replace(&mut self, nb: &mut Notebook, page: Id, old: &[Arc<Item>], new: &Arc<Item>) -> bool {
        type List = Arc<Vec<Arc<Item>>>;
        let is_old = |i: &Arc<Item>| old.iter().any(|o| Arc::ptr_eq(i, o));
        // Snapshots share lists; keep it so. The old list is held to keep its address taken.
        let mut done: Vec<(List, List)> = vec![];
        let mut swap = |v: &mut List| {
            if let Some((_, n)) = done.iter().find(|d| Arc::ptr_eq(&d.0, v)) {
                *v = n.clone();
            } else if v.iter().filter(|i| is_old(i)).count() == old.len() {
                let n = Arc::new(v.iter().filter(|i| !is_old(i)).chain([new]).cloned().collect::<Vec<_>>());
                done.push((std::mem::replace(v, n.clone()), n));
            } else {
                return false;
            }
            true
        };
        let Some(p) = nb.pages.iter_mut().find(|p| p.id == page) else { return false };
        let Some(mut now) = p.items.clone() else { return false };
        if old.is_empty() || !swap(&mut now) {
            return false;
        }
        p.set_items(now);
        for e in self.undo.iter_mut().chain(&mut self.redo) {
            match e {
                Edit::Items { page: id, before, after } if *id == page => {
                    swap(before);
                    swap(after);
                }
                Edit::Items { .. } => {}
                Edit::Pages { before, after } => {
                    for v in before.iter_mut().chain(after).filter(|p| p.id == page).filter_map(|p| p.items.as_mut()) {
                        swap(v);
                    }
                }
            }
        }
        true
    }

    /// Record a change made by `f` to the page list (add, delete, move, template...).
    pub fn edit_pages(&mut self, nb: &mut Notebook, f: impl FnOnce(&mut Notebook)) {
        let before = nb.pages.clone();
        f(nb);
        self.push(Edit::Pages { before, after: nb.pages.clone() });
    }

    fn apply(nb: &mut Notebook, e: &Edit, forward: bool) -> Option<usize> {
        match e {
            Edit::Items { page, before, after } => {
                let i = nb.pages.iter().position(|p| p.id == *page)?;
                nb.pages[i].set_items(if forward { after } else { before }.clone());
                Some(i)
            }
            Edit::Pages { before, after } => {
                let mut to = if forward { after } else { before }.clone();
                for p in &mut to {
                    if let Some(cur) = nb.pages.iter().find(|c| c.id == p.id) {
                        // The snapshot may predate lazy loading of this page.
                        if p.items.is_none() {
                            p.items = cur.items.clone();
                        }
                    }
                    p.rev = next_rev();
                    p.dirty = p.items.is_some();
                }
                nb.pages = to;
                None
            }
        }
    }
    /// Returns the page that changed, if one did.
    pub fn undo(&mut self, nb: &mut Notebook) -> Option<usize> {
        let e = self.undo.pop()?;
        let r = Self::apply(nb, &e, false);
        self.redo.push(e);
        r
    }
    pub fn redo(&mut self, nb: &mut Notebook) -> Option<usize> {
        let e = self.redo.pop()?;
        let r = Self::apply(nb, &e, true);
        self.undo.push(e);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn stroke(pts: &[(f32, f32)]) -> Arc<Item> {
        Item::new(Kind::Stroke(Stroke {
            brush: Brush::Ball,
            color: [0, 0, 0, 255],
            width: 2.0,
            fill: None,
            dashed: false,
            pts: pts.iter().enumerate().map(|(i, p)| Pt { x: p.0, y: p.1, p: 0.5, t: i as u32 * 8 }).collect(),
            at: 5,
        }))
    }

    #[test]
    fn late_readings_fit_into_history() {
        let mut nb = Notebook::new([100.0, 100.0], Background::Paper { kind: Paper::Blank, color: [255; 4] }, 0);
        let (mut h, id) = (History::default(), nb.pages[0].id);
        let (raw, level, other, neat) = (stroke(&[(0.0, 0.0)]), stroke(&[(0.0, 1.0)]), stroke(&[(50.0, 0.0)]), stroke(&[(9.0, 9.0)]));
        let has = |nb: &Notebook, v: &[&Arc<Item>]| nb.pages[0].items().len() == v.len() && v.iter().all(|x| nb.pages[0].items().iter().any(|i| Arc::ptr_eq(i, x)));
        h.set_items(&mut nb, 0, vec![raw.clone()]);
        h.set_items(&mut nb, 0, vec![level.clone()]);
        h.set_items(&mut nb, 0, vec![level.clone(), other.clone()]);
        assert!(h.replace(&mut nb, id, &[level.clone()], &neat));
        assert!(has(&nb, &[&other, &neat]));
        h.undo(&mut nb);
        assert!(has(&nb, &[&neat]), "a later stroke is undone alone");
        h.undo(&mut nb);
        assert!(has(&nb, &[&raw]), "then the ink returns");
        assert!(!h.replace(&mut nb, id, &[level], &neat) && has(&nb, &[&raw]), "undone ink is left alone");
        h.redo(&mut nb);
        assert!(has(&nb, &[&neat]));
    }

    #[test]
    fn points_survive_json() {
        let it = stroke(&[(1.25, 2.5), (-3.0, 400.12), (0.0, 0.0)]);
        let back: Item = serde_json::from_str(&serde_json::to_string(&*it).unwrap()).unwrap();
        assert_eq!(*it, back);
    }

    #[test]
    fn undo_redo_items_and_pages() {
        let bg = Background::Paper { kind: Paper::Blank, color: [255; 4] };
        let mut nb = Notebook::new(A4, bg.clone(), 0);
        let mut h = History::default();
        h.set_items(&mut nb, 0, vec![stroke(&[(0.0, 0.0), (9.0, 9.0)])]);
        h.edit_pages(&mut nb, |n| n.pages.push(Page::new(A4, bg)));
        h.edit_pages(&mut nb, |n| {
            n.pages.remove(0);
        });
        assert_eq!(nb.pages.len(), 1);
        h.undo(&mut nb);
        assert_eq!((nb.pages.len(), nb.pages[0].items().len()), (2, 1));
        h.undo(&mut nb);
        assert_eq!(h.undo(&mut nb), Some(0));
        assert_eq!((nb.pages.len(), nb.pages[0].items().len()), (1, 0));
        for _ in 0..3 {
            h.redo(&mut nb);
        }
        assert_eq!((nb.pages.len(), nb.pages[0].items().len()), (1, 0));
        assert!(!h.can_redo());
    }

    #[test]
    fn transform_scales_and_moves() {
        let mut it = (*stroke(&[(10.0, 10.0), (20.0, 10.0)])).clone();
        it.transform([10.0, 10.0], 2.0, 2.0, 0.0, [5.0, 0.0]);
        let Kind::Stroke(s) = &it.kind else { panic!() };
        assert_eq!((s.pts[0].x, s.pts[1].x, s.width), (15.0, 35.0, 4.0));
    }
}
