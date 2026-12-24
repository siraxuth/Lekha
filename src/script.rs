//! Drives the real window from a text file, for automated checks: `LEKHA_SCRIPT=file lekha`.
//! One command per line; see `step` for the list.

use crate::{
    app::{App, Cmd, parse_key},
    pen::{PenEvent, PenHub, PenSample},
};
use eframe::egui::*;
use std::collections::VecDeque;

pub struct Script {
    lines: VecDeque<String>,
    wait: u32,
    /// Raw events to deliver, one group per frame.
    input: VecDeque<Vec<Event>>,
    pen: VecDeque<Vec<PenEvent>>,
    held: Vec<Pos2>,
    frames: Vec<f32>,
}

impl Script {
    pub fn from_env() -> Option<Self> {
        let s = std::fs::read_to_string(std::env::var_os("LEKHA_SCRIPT")?).ok()?;
        Some(Self { lines: s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect(), wait: 5, input: VecDeque::new(), pen: VecDeque::new(), held: vec![], frames: vec![] })
    }

    pub fn feed(&mut self, raw: &mut RawInput, hub: &PenHub) {
        if let Some(v) = self.input.pop_front() {
            raw.events.extend(v);
        }
        if let Some(v) = self.pen.pop_front() {
            v.into_iter().for_each(|e| hub.push(e));
        }
    }

    pub fn step(&mut self, ctx: &Context, app: &mut App) {
        ctx.request_repaint();
        self.frames.extend(app.last_frame_ms());
        if !self.input.is_empty() || !self.pen.is_empty() {
            return;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        let Some(l) = self.lines.pop_front() else { return };
        self.wait = 2;
        let (c, rest) = l.split_once(' ').unwrap_or((&l, ""));
        let nums: Vec<f32> = rest.split('|').next().unwrap_or("").split([' ', ',']).filter_map(|x| x.parse().ok()).collect();
        let btn = |p: Pos2, b, d| Event::PointerButton { pos: p, button: b, pressed: d, modifiers: Modifiers::NONE };
        match c {
            "wait" => self.wait = nums.first().map_or(10, |n| *n as u32),
            // Wait until a condition holds, for at most about 40 seconds.
            "until" => {
                let ok = match rest {
                    "converted" => app.convert.as_ref().is_some_and(|c| c.ready()),
                    "saved" => app.tabs.iter().all(|t| t.changed.is_none()),
                    "reading" => app.neat_busy(),
                    "neat" => app.tabs.iter().all(|t| !t.waiting()) && !app.neat_busy(),
                    "indexed" => app.tabs.iter().all(|t| t.to_index.is_empty() && t.changed.is_none()) && !app.indexing(),
                    _ => true,
                };
                if !ok {
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    self.lines.push_front(l.clone());
                    self.wait = 0;
                }
            }
            "cmd" => match Cmd::ALL.iter().find(|x| x.1 == rest) {
                Some(x) => app.cmd(ctx, x.0),
                None => println!("no command {rest}"),
            },
            "key" => {
                if let Some(k) = parse_key(rest) {
                    let e = |pressed| Event::Key { key: k.logical_key, physical_key: None, pressed, repeat: false, modifiers: k.modifiers };
                    self.input.push_back(vec![e(true)]);
                    self.input.push_back(vec![e(false)]);
                }
            }
            "type" => self.input.push_back(vec![Event::Text(rest.replace("\\n", "\n"))]),
            "click" | "rclick" | "dblclick" if nums.len() >= 2 => {
                let p = pos2(nums[0], nums[1]);
                let b = if c == "rclick" { PointerButton::Secondary } else { PointerButton::Primary };
                self.input.push_back(vec![Event::PointerMoved(p)]);
                for _ in 0..if c == "dblclick" { 2 } else { 1 } {
                    self.input.push_back(vec![btn(p, b, true)]);
                    self.input.push_back(vec![btn(p, b, false)]);
                }
            }
            "move" if nums.len() >= 2 => self.input.push_back(vec![Event::PointerMoved(pos2(nums[0], nums[1]))]),
            // drag x y x y ... with the mouse
            "drag" if nums.len() >= 4 => {
                let v: Vec<Pos2> = path(&nums);
                self.input.push_back(vec![Event::PointerMoved(v[0])]);
                self.input.push_back(vec![btn(v[0], PointerButton::Primary, true)]);
                for g in v.chunks(3) {
                    self.input.push_back(g.iter().map(|p| Event::PointerMoved(*p)).collect());
                }
                self.input.push_back(vec![btn(v[v.len() - 1], PointerButton::Primary, false)]);
            }
            // pen strokes go through the tablet queue, with pressure rising and falling
            "pen" | "penerase" if nums.len() >= 4 => {
                let v = path(&nums);
                let n = v.len();
                let s = |i: usize, down| {
                    let p = v[i.min(n - 1)];
                    let pr = (i as f32 / n as f32 * std::f32::consts::PI).sin() * 0.8 + 0.15;
                    PenEvent::Sample(PenSample { pos: [p.x, p.y], pressure: if down { pr } else { 0.0 }, tilt: [0.0; 2], down, eraser: c == "penerase", buttons: 0, time_ms: i as u32 * 5 })
                };
                self.pen.push_back(vec![s(0, false)]);
                for g in (0..n).collect::<Vec<_>>().chunks(4) {
                    self.pen.push_back(g.iter().map(|i| s(*i, true)).collect());
                }
                self.pen.push_back(vec![s(n, false), PenEvent::Leave]);
            }
            // the pen goes down along a path and stays; penup lifts it
            "penhold" | "penup" => {
                let v = if c == "penup" { self.held.drain(..).collect() } else { path(&nums) };
                let s = |p: Pos2, down| PenEvent::Sample(PenSample { pos: [p.x, p.y], pressure: 0.5, tilt: [0.0; 2], down, eraser: false, buttons: 0, time_ms: 0 });
                if c == "penup" {
                    v.last().iter().for_each(|p| self.pen.push_back(vec![s(**p, false), PenEvent::Leave]));
                } else {
                    v.iter().for_each(|p| self.pen.push_back(vec![s(*p, true)]));
                    self.held = v;
                }
            }
            // two strokes with lift and touch-down inside one frame, then a whole dash in one frame
            "burst" => {
                let s = |x: f32, y: f32, down| PenEvent::Sample(PenSample { pos: [x, y], pressure: 0.5, tilt: [0.0; 2], down, eraser: false, buttons: 0, time_ms: 0 });
                self.pen.push_back(vec![s(400.0, 300.0, false)]);
                self.pen.push_back(vec![s(400.0, 300.0, true), s(450.0, 300.0, true)]);
                self.pen.push_back(vec![s(500.0, 300.0, true), s(500.0, 300.0, false), s(400.0, 400.0, false), s(400.0, 400.0, true)]);
                self.pen.push_back(vec![s(500.0, 400.0, true)]);
                self.pen.push_back(vec![s(500.0, 400.0, false)]);
                self.pen.push_back(vec![s(400.0, 500.0, false)]);
                self.pen.push_back(vec![s(400.0, 500.0, true), s(450.0, 500.0, true), s(500.0, 500.0, true), s(500.0, 500.0, false)]);
            }
            // hand <x> <y> <size> <climb>|<text>: uneven writing that drifts, treated as if written by pen
            "hand" if nums.len() >= 3 => {
                let text = rest.split_once('|').map_or("", |x| x.1);
                let (x, climb) = (nums[0], nums.get(3).copied().unwrap_or(0.0));
                let v = crate::hwr::sample::write(text, "Mali", x, nums[1], nums[2]);
                if let Some(t) = app.open.and_then(|i| app.tabs.get_mut(i)) {
                    for (n, i) in v.iter().enumerate() {
                        let dx = i.bbox().x0 - x;
                        let j = ((n * 7919) % 13) as f32 / 13.0 - 0.5;
                        t.write_as_pen(i.shifted(j, -climb * dx + j), &app.s);
                    }
                }
            }
            // formula <x> <y> <size> <latex>: a formula as if written by pen
            "formula" if nums.len() >= 3 => {
                let latex = rest.splitn(4, ' ').nth(3).unwrap_or("");
                if let Ok(f) = crate::text::formula(latex)
                    && let Some(t) = app.open.and_then(|i| app.tabs.get_mut(i))
                {
                    use vello_cpu::kurbo::Affine;
                    let p = Affine::translate((nums[0] as f64, nums[1] as f64)) * Affine::scale(nums[2] as f64) * &f.path;
                    crate::hwr::sample::trace(&p, 1.2).into_iter().for_each(|i| t.write_as_pen(i, &app.s));
                }
            }
            // scroll <dy> <times>: wheel over the middle of the page
            "scroll" => {
                self.input.push_back(vec![Event::PointerMoved(pos2(500.0, 500.0))]);
                for _ in 0..nums.get(1).map_or(1, |n| *n as usize) {
                    self.input.push_back(vec![Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(0.0, nums[0]), phase: TouchPhase::Move, modifiers: Modifiers::NONE, source: MouseWheelSource::Unknown }]);
                }
            }
            "strokes" => {
                if let Some(t) = app.open.and_then(|i| app.tabs.get(i)) {
                    for i in t.nb.pages[t.cur].items().iter().filter(|i| matches!(i.kind, crate::model::Kind::Stroke(_))) {
                        let b = crate::assist::path_box(i);
                        println!("  {rest} stroke {:.0},{:.0} {:.0}x{:.0} ink {}", b.x0, b.y0, b.w(), b.h(), i.ink.len());
                    }
                }
            }
            "items" => {
                if let Some(t) = app.open.and_then(|i| app.tabs.get(i)) {
                    for i in t.nb.pages[t.cur].items() {
                        let b = i.bbox();
                        let k = match &i.kind {
                            crate::model::Kind::Text(t) => format!("text {:?} size {:.1}", t.text, t.size),
                            crate::model::Kind::Math(m) => format!("math {:?}", m.latex),
                            crate::model::Kind::Stroke(s) if s.brush == crate::model::Brush::Shape => format!("shape {} points", s.pts.len()),
                            crate::model::Kind::Graph(g) => format!("graph {:?}", g.curves.iter().map(|c| c.src.as_str()).collect::<Vec<_>>()),
                            _ => continue,
                        };
                        println!("  {rest} {k} at {:.0},{:.0} {:.0}x{:.0} ink {}", b.x0, b.y0, b.w(), b.h(), i.ink.len());
                    }
                }
            }
            "copy" => self.input.push_back(vec![Event::Copy]),
            // paste <text>, or the text our last copy put on the clipboard
            "paste" => self.input.push_back(vec![Event::Paste(if rest.is_empty() { app.s.clip_mark.clone() } else { rest.into() })]),
            "audio" => match app.player.as_mut() {
                None => println!("{rest}: recordings={} no player", app.open.map_or(0, |i| app.tabs[i].nb.recordings.len())),
                Some(p) => println!("{rest}: playing={} {}/{} ms", p.playing, p.ms(), p.total()),
            },
            // write <x> <y> <size> <font>|<text>: handwriting-like strokes on the current page
            "write" => {
                let (a, text) = rest.split_once('|').unwrap_or((rest, ""));
                let mut it = a.splitn(4, ' ');
                let mut f = || it.next().and_then(|x| x.parse().ok()).unwrap_or(40.0);
                let (x, y, size) = (f(), f(), f());
                let font = a.splitn(4, ' ').nth(3).unwrap_or("Mali");
                let v = crate::hwr::sample::write(text, font, x, y, size);
                if let Some(t) = app.open.and_then(|i| app.tabs.get_mut(i)) {
                    t.add(t.cur, v);
                }
            }
            // penhand <x> <y> <size> <font>|<text>: single pen strokes, as if just written
            "penhand" => {
                let (a, text) = rest.split_once('|').unwrap_or((rest, ""));
                let font = a.splitn(4, ' ').nth(3).unwrap_or("Mali");
                let v = crate::hwr::sample::pen(text, font, nums[0], nums[1], nums[2]);
                if let Some(u) = &mut app.tune {
                    u.write(v);
                } else if let Some(t) = app.open.and_then(|i| app.tabs.get_mut(i)) {
                    v.into_iter().for_each(|i| t.write_as_pen(i, &app.s));
                }
            }
            // cfg <setting> <json>
            "cfg" => {
                let (k, v) = rest.split_once(' ').unwrap_or((rest, "null"));
                let new = serde_json::to_value(&app.s.cfg).and_then(|mut c| {
                    c[k] = serde_json::from_str(v)?;
                    serde_json::from_value(c)
                });
                match new {
                    Ok(c) => app.s.cfg = c,
                    Err(e) => println!("cfg {rest}: {e}"),
                }
            }
            "plot" => {
                if let Some(p) = &mut app.plot {
                    p.g.curves = rest.split(';').enumerate().map(|(i, s)| crate::graph::Curve { src: s.trim().into(), color: crate::graph::COLORS[i % 6] }).collect();
                }
            }
            "open" => app.open_path(std::path::Path::new(rest)),
            "import" => drop(app.tx.send(crate::app::Msg::Import { files: vec![rest.into()], into: crate::app::Dest::Folder(app.lib.dir.clone()) })),
            "export" => {
                let n = app.open.map_or(0, |i| app.tabs[i].nb.pages.len());
                let job = if rest.ends_with("png") { crate::app::Job::Png(vec![0]) } else if rest.ends_with("lekha") { crate::app::Job::Pack } else { crate::app::Job::Pdf((0..n).collect()) };
                app.run_export(ctx, rest.into(), job);
            }
            "settings" => {
                app.settings = true;
                app.settings_tab = nums.first().map_or(0, |n| *n as u8);
            }
            "dark" => {
                app.s.cfg.look = crate::sys::Look::Dark;
                crate::ui::apply(ctx, &app.s.cfg);
            }
            "lang" => app.s.cfg.lang = if rest == "th" { crate::sys::Lang::Th } else { crate::sys::Lang::En },
            "state" => match app.open.and_then(|i| app.tabs.get(i)) {
                Some(t) => {
                    let p = &t.nb.pages[t.cur];
                    let kinds: Vec<&str> = p.items().iter().map(|i| match &i.kind { crate::model::Kind::Stroke(_) => "S", crate::model::Kind::Text(_) => "T", crate::model::Kind::Math(_) => "M", crate::model::Kind::Picture(_) => "P", crate::model::Kind::Tape(_) => "C", crate::model::Kind::Graph(_) => "G" }).collect();
                    println!("{rest}: tabs={} page={}/{} items={} sel={} tool={:?} zoom={:.2} index={:?}", app.tabs.len(), t.cur + 1, t.nb.pages.len(), kinds.concat(), t.selected().len(), app.s.tool, t.zoom, p.index.replace('\n', " "));
                }
                None => println!("{rest}: library entries={} tabs={}", app.lib.entries.len(), app.tabs.len()),
            },
            "shot" => {
                let to = rest.to_string();
                ctx.request_screenshot(move |img| {
                    let [w, h] = img.resolution();
                    let v: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_array()).collect();
                    if let Some(i) = image::RgbaImage::from_raw(w as u32, h as u32, v) {
                        println!("shot {to} {:?}", i.save(&to));
                    }
                });
                self.wait = 4;
            }
            // Longest and mean time between frames since the last `perf`, and memory in use.
            "perf" => {
                let v = std::mem::take(&mut self.frames);
                let (n, sum, max) = (v.len().max(1) as f32, v.iter().sum::<f32>(), v.iter().copied().fold(0.0, f32::max));
                let rss = std::fs::read_to_string("/proc/self/status").ok().and_then(|s| s.lines().find(|l| l.starts_with("VmRSS")).map(String::from)).unwrap_or_default();
                println!("{rest}: {} frames, mean {:.1} ms, worst {:.1} ms, {rss}", v.len(), sum / n, max);
            }
            "quit" => ctx.send_viewport_cmd(ViewportCommand::Close),
            _ => println!("? {l}"),
        }
    }
}

/// Corner points to a densely sampled path.
fn path(n: &[f32]) -> Vec<Pos2> {
    let c: Vec<Pos2> = n.chunks_exact(2).map(|p| pos2(p[0], p[1])).collect();
    let mut v = vec![c[0]];
    for w in c.windows(2) {
        let k = (w[0].distance(w[1]) / 6.0).ceil().max(1.0) as usize;
        v.extend((1..=k).map(|i| w[0].lerp(w[1], i as f32 / k as f32)));
    }
    v
}
