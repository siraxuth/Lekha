//! Shows the page being written on, and nothing else, in another program on this computer.
//! STUDIO connects to a socket only this user can open. It gets the paper with the ink on it:
//! never the tools, a selection, or the library. Nothing is sent until sharing is switched on.
//!
//! A viewer says `<width> <height>\n`, the size it shows at. It receives messages made of a
//! little-endian `u32` length, one kind byte and a body:
//! 1. JSON: the part of the page in view, in page points, the paper's colour and the laser.
//! 2. A new picture: `f32` pixels per point, `i32` x, y (place on the page in pixels), `u32` w, h, RGBA.
//! 3. A changed part of it: `i32` x, y inside the picture, `u32` w, h, RGBA.

use crate::{
    model::{Id, Item, Items, Kind, Rect, Stroke},
    render::{Scene, lock},
};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// What the writer sees at one moment.
pub struct Snap {
    pub page: Id,
    pub number: usize,
    pub scene: Scene,
    /// The stroke under the pen.
    pub live: Option<Arc<Item>>,
    pub paper: [u8; 4],
    /// Left, top, width, height in page points; always inside the page.
    pub view: [f32; 4],
    pub laser: Vec<Vec<[f32; 2]>>,
    pub fade: f32,
}

static ON: AtomicBool = AtomicBool::new(false);
static VIEWERS: AtomicUsize = AtomicUsize::new(0);
static NOW: Mutex<(u64, Option<Arc<Snap>>)> = Mutex::new((0, None));
static NEWS: Condvar = Condvar::new();

/// Whether drawing a frame should also `publish` it.
pub fn on() -> bool {
    ON.load(Relaxed)
}
pub fn viewers() -> usize {
    VIEWERS.load(Relaxed)
}
pub fn publish(s: Snap) {
    let mut n = lock(&NOW);
    n.0 += 1;
    n.1 = Some(Arc::new(s));
    NEWS.notify_all();
}
/// Forget what was shared, so nothing old is shown when sharing starts again.
fn clear() {
    *lock(&NOW) = (0, None);
    NEWS.notify_all();
}

#[cfg(unix)]
pub fn path() -> std::path::PathBuf {
    if let Some(h) = std::env::var_os("LEKHA_HOME") {
        return std::path::PathBuf::from(h).join("paper.sock");
    }
    dirs::runtime_dir().unwrap_or_else(std::env::temp_dir).join("lekha-paper.sock")
}

#[cfg(not(unix))]
pub fn set(_: bool, _: impl Fn() + Send + 'static) -> std::io::Result<()> {
    Err(std::io::Error::other("not available on this system yet"))
}

/// Start or stop sharing. `wake` is called when a viewer arrives and needs a first picture.
#[cfg(unix)]
pub fn set(want: bool, wake: impl Fn() + Send + 'static) -> std::io::Result<()> {
    use std::os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    };
    if want == on() {
        return Ok(());
    }
    let p = path();
    if !want {
        ON.store(false, Relaxed);
        clear();
        // Wakes the thread below, which then lets go of the socket.
        let _ = UnixStream::connect(&p);
        return Ok(());
    }
    if UnixStream::connect(&p).is_ok() {
        return Err(std::io::Error::other("another window is already sharing"));
    }
    let _ = std::fs::remove_file(&p);
    let l = UnixListener::bind(&p)?;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600))?;
    ON.store(true, Relaxed);
    std::thread::Builder::new().name("paper".into()).spawn(move || {
        for c in l.incoming().flatten() {
            if !on() {
                break;
            }
            if viewers() >= 6 {
                continue;
            }
            VIEWERS.fetch_add(1, Relaxed);
            wake();
            let run = move || {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serve(c)));
                VIEWERS.fetch_sub(1, Relaxed);
            };
            if std::thread::Builder::new().name("paper-view".into()).stack_size(8 << 20).spawn(run).is_err() {
                VIEWERS.fetch_sub(1, Relaxed);
            }
        }
        let _ = std::fs::remove_file(path());
    })?;
    Ok(())
}

#[cfg(unix)]
fn serve(c: std::os::unix::net::UnixStream) -> std::io::Result<()> {
    c.set_write_timeout(Some(Duration::from_secs(3)))?;
    let size = Arc::new(Mutex::new((1920.0f32, 1080.0f32)));
    let gone = Arc::new(AtomicBool::new(false));
    let (read, size2, gone2) = (c.try_clone()?, size.clone(), gone.clone());
    std::thread::spawn(move || {
        for l in BufReader::new(read).lines().map_while(Result::ok) {
            let mut v = l.split(' ').filter_map(|x| x.parse::<f32>().ok()).filter(|x| (16.0..=7680.0).contains(x));
            if let (Some(w), Some(h)) = (v.next(), v.next()) {
                *lock(&size2) = (w, h);
                NEWS.notify_all();
            }
        }
        gone2.store(true, Relaxed);
        NEWS.notify_all();
    });
    let mut c = c;
    let mut v = Viewer::default();
    let mut seen = u64::MAX;
    let mut wait = Duration::from_secs(1);
    while on() && !gone.load(Relaxed) {
        let snap = {
            let mut n = lock(&NOW);
            if n.0 == seen {
                n = NEWS.wait_timeout(n, wait).unwrap_or_else(|e| e.into_inner()).0;
            }
            seen = n.0;
            n.1.clone()
        };
        wait = Duration::from_secs(1);
        if let Some(s) = snap {
            let size = *lock(&size);
            let mut out = Vec::new();
            if v.step(&s, size, &mut out) {
                wait = SETTLE;
            }
            if !out.is_empty() {
                c.write_all(&out)?;
            }
        }
    }
    let _ = c.shutdown(std::net::Shutdown::Both);
    Ok(())
}

/// How long the zoom must rest before the picture is made again at its new size.
const SETTLE: Duration = Duration::from_millis(100);
/// Pixels in one picture, at most.
const MOST: f32 = 14e6;

/// What one viewer has been sent so far.
#[derive(Default)]
struct Viewer {
    page: Option<Id>,
    scale: f32,
    /// Place of the picture on the page, in pixels.
    at: [i32; 2],
    px: [i32; 2],
    items: Items,
    live: Option<Arc<Item>>,
    look: Option<(crate::model::Background, bool, Arc<std::collections::HashSet<Id>>)>,
    said: String,
    zoom: Option<(f32, Instant)>,
}

fn message(out: &mut Vec<u8>, kind: u8, parts: &[&[u8]]) {
    let n: usize = parts.iter().map(|p| p.len()).sum();
    out.extend(((n + 1) as u32).to_le_bytes());
    out.push(kind);
    parts.iter().for_each(|p| out.extend(*p));
}

impl Viewer {
    /// Bring the viewer up to date. Returns whether to look again soon.
    fn step(&mut self, s: &Snap, box_: (f32, f32), out: &mut Vec<u8>) -> bool {
        let [x, y, w, h] = s.view;
        let (w, h) = (w.max(1.0), h.max(1.0));
        let want = (box_.0 / w).min(box_.1 / h).clamp(0.05, 24.0);
        // The box is seldom shaped like the writer's window, so more of the page shows around the view.
        let (bw, bh) = (box_.0 / want, box_.1 / want);
        let size = s.scene.size;
        let need = around([x + w / 2.0, y + h / 2.0], [bw, bh], size);
        let look = (s.scene.bg.clone(), s.scene.night, s.scene.hide.clone());
        let same_look = self.look.as_ref().is_some_and(|(b, n, h)| Some(b) == look.0.as_ref() && *n == look.1 && *h == look.2);
        let have = Rect { x0: self.at[0] as f32 / self.scale, y0: self.at[1] as f32 / self.scale, x1: (self.at[0] + self.px[0]) as f32 / self.scale, y1: (self.at[1] + self.px[1]) as f32 / self.scale };
        let holds = self.page == Some(s.page) && same_look && have.x0 <= need.x0 + 1.0 && have.y0 <= need.y0 + 1.0 && have.x1 >= need.x1 - 1.0 && have.y1 >= need.y1 - 1.0;
        let sharp = (self.scale / want - 1.0).abs() < 0.002;
        let mut soon = false;
        if holds && !sharp {
            match self.zoom {
                Some((z, t)) if z == want => soon = t.elapsed() < SETTLE,
                _ => {
                    self.zoom = Some((want, Instant::now()));
                    soon = true;
                }
            }
        }
        if !holds || !sharp && !soon {
            self.zoom = None;
            let room = (MOST / (box_.0 * box_.1)).sqrt().clamp(1.0, 1.6);
            let r = around([(need.x0 + need.x1) / 2.0, (need.y0 + need.y1) / 2.0], [bw * room, bh * room], size);
            let scale = want.min((MOST / (r.w() * r.h())).sqrt());
            self.scale = scale;
            self.at = [(r.x0 * scale).floor() as i32, (r.y0 * scale).floor() as i32];
            self.px = [((r.x1 * scale).ceil() as i32 - self.at[0]).max(1), ((r.y1 * scale).ceil() as i32 - self.at[1]).max(1)];
            self.page = Some(s.page);
            self.items = s.scene.items.clone();
            self.live = s.live.clone();
            self.look = look.0.map(|b| (b, look.1, look.2));
            let pm = self.raster(s, [0, 0], self.px);
            message(out, 2, &[&scale.to_le_bytes(), &self.at[0].to_le_bytes(), &self.at[1].to_le_bytes(), &self.px[0].to_le_bytes(), &self.px[1].to_le_bytes(), pm.data_as_u8_slice()]);
        } else {
            let mut dirty = changed(&self.items, &s.scene.items);
            dirty = dirty.union(&stroke_change(self.live.as_deref(), s.live.as_deref()));
            self.items = s.scene.items.clone();
            self.live = s.live.clone();
            if dirty.x0 <= dirty.x1 {
                let g = dirty.grow(6.0);
                let lo = [((g.x0 * self.scale).floor() as i32 - self.at[0]).max(0), ((g.y0 * self.scale).floor() as i32 - self.at[1]).max(0)];
                let hi = [((g.x1 * self.scale).ceil() as i32 - self.at[0]).min(self.px[0]), ((g.y1 * self.scale).ceil() as i32 - self.at[1]).min(self.px[1])];
                let d = [hi[0] - lo[0], hi[1] - lo[1]];
                if d[0] > 0 && d[1] > 0 {
                    let pm = self.raster(s, lo, d);
                    message(out, 3, &[&lo[0].to_le_bytes(), &lo[1].to_le_bytes(), &d[0].to_le_bytes(), &d[1].to_le_bytes(), pm.data_as_u8_slice()]);
                }
            }
        }
        let r = |v: f32| (v * 100.0).round() / 100.0;
        let laser: Vec<Vec<[f32; 2]>> = s.laser.iter().map(|l| l.iter().map(|p| [r(p[0]), r(p[1])]).collect()).collect();
        let said = serde_json::json!({"view": s.view, "size": size, "page": s.number, "paper": s.paper, "laser": laser, "fade": s.fade}).to_string();
        if said != self.said {
            message(out, 1, &[said.as_bytes()]);
            self.said = said;
        }
        soon
    }

    fn raster(&self, s: &Snap, off: [i32; 2], size: [i32; 2]) -> vello_cpu::Pixmap {
        let mut sc = s.scene.clone();
        if let Some(l) = &s.live {
            Arc::make_mut(&mut sc.items).push(l.clone());
        }
        sc.raster(self.scale, [(self.at[0] + off[0]) as f32, (self.at[1] + off[1]) as f32], size[0] as u16, size[1] as u16)
    }
}

/// A box of this size around `c`, moved back onto the page where it hangs over.
fn around(c: [f32; 2], size: [f32; 2], page: [f32; 2]) -> Rect {
    let f = |k: usize| {
        let n = size[k].min(page[k]);
        let a = (c[k] - n / 2.0).clamp(0.0, page[k] - n);
        (a, a + n)
    };
    let ((x0, x1), (y0, y1)) = (f(0), f(1));
    Rect { x0, y0, x1, y1 }
}

/// The box holding everything that differs between two states of a page.
fn changed(a: &Items, b: &Items) -> Rect {
    if Arc::ptr_eq(a, b) {
        return Rect::EMPTY;
    }
    let old: HashMap<*const Item, usize> = a.iter().enumerate().map(|(i, x)| (Arc::as_ptr(x), i)).collect();
    let mut kept = vec![false; a.len()];
    let mut r = Rect::EMPTY;
    let mut last = 0;
    for x in b.iter() {
        match old.get(&Arc::as_ptr(x)) {
            // Moved in front of or behind others counts as changed.
            Some(&i) if i >= last => {
                kept[i] = true;
                last = i;
            }
            _ => r = r.union(&x.bbox()),
        }
    }
    a.iter().zip(kept).filter(|(_, k)| !k).fold(r, |r, (x, _)| r.union(&x.bbox()))
}

/// Only the end of a growing stroke changes, unless it turned into something else.
fn stroke_change(a: Option<&Item>, b: Option<&Item>) -> Rect {
    let ink = |i: Option<&Item>| i.and_then(|i| if let Kind::Stroke(s) = &i.kind { Some(s.clone()) } else { None });
    match (ink(a), ink(b)) {
        (None, None) => Rect::EMPTY,
        (Some(a), Some(b)) if a.brush == b.brush && a.color == b.color && a.width == b.width && a.at == b.at => {
            let same = a.pts.iter().zip(&b.pts).take_while(|(p, q)| p == q).count();
            if same == a.pts.len() && same == b.pts.len() {
                return Rect::EMPTY;
            }
            // Smoothing reaches a few points back.
            let from = same.saturating_sub(5);
            tail(&a, from).union(&tail(&b, from))
        }
        (a, b) => a.iter().chain(b.iter()).fold(Rect::EMPTY, |r, s| r.union(&tail(s, 0))),
    }
}
fn tail(s: &Stroke, from: usize) -> Rect {
    let mut r = Rect::EMPTY;
    s.pts.iter().skip(from).for_each(|p| r.add(p.x, p.y));
    if r.x0 > r.x1 { r } else { r.grow(s.width * 1.1 + 1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Background, Brush, Paper, Pt};

    fn stroke(brush: Brush, n: usize, y: f32) -> Arc<Item> {
        let pts = (0..n).map(|i| Pt { x: 100.0 + i as f32 * 3.0, y: y + (i as f32 * 0.4).sin() * 8.0, p: 0.5, t: i as u32 * 8 }).collect();
        Item::new(Kind::Stroke(Stroke { brush, color: [20, 30, 60, 255], width: 2.4, fill: None, dashed: false, pts, at: 1 }))
    }
    fn snap(items: Vec<Arc<Item>>, live: Option<Arc<Item>>, view: [f32; 4]) -> Snap {
        let scene = Scene { size: [595.0, 842.0], bg: Some(Background::Paper { kind: Paper::Ruled, color: [255, 255, 255, 255] }), items: Arc::new(items), hide: Arc::default(), assets: crate::render::Assets::new(std::env::temp_dir()), dark: false, night: false };
        Snap { page: 7 as _, number: 1, scene, live, paper: [255; 4], view, laser: vec![], fade: 1.0 }
    }
    /// Plays messages the way the page in STUDIO does.
    #[derive(Default)]
    struct Screen {
        w: usize,
        px: Vec<u8>,
        full: usize,
        parts: Vec<usize>,
    }
    impl Screen {
        fn take(&mut self, mut m: &[u8]) {
            let int = |b: &[u8], i: usize| i32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize;
            while !m.is_empty() {
                let n = int(m, 0);
                let (kind, b) = (m[4], &m[5..4 + n]);
                m = &m[4 + n..];
                if kind == 2 {
                    self.w = int(b, 12);
                    self.px = b[20..].to_vec();
                    self.full += 1;
                } else if kind == 3 {
                    let (x, y, w, h) = (int(b, 0), int(b, 4), int(b, 8), int(b, 12));
                    for r in 0..h {
                        let at = ((y + r) * self.w + x) * 4;
                        self.px[at..at + w * 4].copy_from_slice(&b[16 + r * w * 4..][..w * 4]);
                    }
                    self.parts.push(w * h);
                }
            }
        }
    }

    /// Writing sends small parts, and what they add up to is exactly the page drawn afresh.
    #[test]
    fn parts_add_up_to_the_page() {
        for b in [Brush::Ball, Brush::Fountain, Brush::Pencil, Brush::Highlighter] {
            adds_up(b);
        }
    }
    fn adds_up(b: Brush) {
        let (mut v, mut d, view) = (Viewer::default(), Screen::default(), [0.0, 0.0, 595.0, 400.0]);
        let mut go = |v: &mut Viewer, s: &Snap| {
            let mut o = vec![];
            v.step(s, (1920.0, 1080.0), &mut o);
            d.take(&o);
        };
        let first = stroke(b, 60, 100.0);
        go(&mut v, &snap(vec![first.clone()], None, view));
        for n in (2..90).step_by(3) {
            go(&mut v, &snap(vec![first.clone()], Some(stroke(b, n, 200.0)), view));
        }
        let done = stroke(b, 90, 200.0);
        go(&mut v, &snap(vec![first.clone(), done.clone()], None, view));
        // The first one is erased.
        let last = snap(vec![done], None, view);
        go(&mut v, &last);
        let fresh = v.raster(&last, [0, 0], v.px);
        assert_eq!(d.full, 1);
        // Edges may round one step differently when only a part is drawn.
        let off: Vec<(usize, u8)> = d.px.iter().zip(fresh.data_as_u8_slice()).enumerate().map(|(i, (a, b))| (i, a.abs_diff(*b))).filter(|x| x.1 > 3).collect();
        assert!(off.is_empty(), "{b:?}: {} values differ, most {:?}, first at {:?}", off.len(), off.iter().map(|x| x.1).max(), off.first().map(|x| (x.0 / 4 % d.w, x.0 / 4 / d.w)));
        let whole = (v.px[0] * v.px[1]) as usize;
        assert!(d.parts[..20].iter().all(|p| *p < whole / 40), "{:?} of {whole}", d.parts);
    }

    #[test]
    fn a_turned_page_and_a_zoom_make_a_new_picture() {
        let mut v = Viewer::default();
        let mut n = |s: &Snap| {
            let (mut o, mut d) = (vec![], Screen::default());
            let soon = v.step(s, (1920.0, 1080.0), &mut o);
            d.take(&o);
            (d.full, soon)
        };
        assert_eq!(n(&snap(vec![], None, [0.0, 0.0, 595.0, 400.0])), (1, false));
        assert_eq!(n(&snap(vec![], None, [0.0, 20.0, 595.0, 400.0])), (0, false), "a small move needs none");
        assert_eq!(n(&snap(vec![], None, [100.0, 20.0, 300.0, 200.0])), (0, true), "zooming waits until it rests");
        std::thread::sleep(SETTLE);
        assert_eq!(n(&snap(vec![], None, [100.0, 20.0, 300.0, 200.0])), (1, false));
        assert_eq!(n(&Snap { page: 8 as _, ..snap(vec![], None, [100.0, 20.0, 300.0, 200.0]) }).0, 1);
    }
}
