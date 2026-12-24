//! Learning someone's handwriting: a pad for single letters, and one for trying whole lines.

use crate::{
    app::{App, Msg},
    canvas::Sample,
    hand::{self, Hand},
    hwr::{Recognizer, Seen, Want},
    icons as ic,
    model::{Brush, Item, Kind, Pt, Stroke},
    sys, ui as look,
};
use eframe::egui::*;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Height of a letter in the units the reader expects, whatever the size of the pad.
const LETTER: f32 = 16.0;

#[derive(Default)]
pub struct Tune {
    /// Which set of letters; the one after the last is for whole lines.
    set: usize,
    at: usize,
    /// Strokes so far, in pad units: the line at 0, letters `LETTER` high.
    ink: Vec<Arc<Item>>,
    cur: Vec<Pt>,
    up: Option<Instant>,
    /// Pen input meant for the pad.
    pub samples: Vec<Sample>,
    /// What the line was read as, to be corrected.
    text: Option<String>,
    /// Which reading is awaited.
    ticket: u64,
    note: Option<String>,
    sure: bool,
    /// Ink that came from the page rather than the pad.
    given: bool,
}

impl Tune {
    /// Start with ink from the page and what it is thought to say.
    pub fn teach(ink: Vec<Arc<Item>>, text: String) -> Self {
        Self { set: hand::sets().len(), ink, text: Some(text), given: true, ..Self::default() }
    }
    /// Ink as if it had just been written on the pad.
    pub fn write(&mut self, ink: Vec<Arc<Item>>) {
        self.wipe();
        (self.ink, self.up) = (ink, Some(Instant::now()));
    }
    fn stroke(pts: Vec<Pt>) -> Arc<Item> {
        Item::new(Kind::Stroke(Stroke { brush: Brush::Ball, color: [0, 0, 0, 255], width: LETTER * 0.1, fill: None, dashed: false, pts, at: 0 }))
    }
    fn wipe(&mut self) {
        (self.ink, self.cur, self.up, self.text, self.given) = (vec![], vec![], None, None, false);
        self.ticket += 1;
    }
}

/// Read a line the way the page would, but say even what is doubtful.
fn read(rec: &Recognizer, ink: &[Arc<Item>], have: [bool; 2]) -> String {
    let h = crate::assist::letter(ink);
    let base = crate::assist::baseline(ink, h).map_or(0.0, |b| b.y((b.x0 + b.x1) / 2.0));
    match rec.guess(ink, false, h, base, have, &Want { math: false, ..Want::ALL }) {
        Ok(Seen::Text(s)) => s,
        _ => rec.own(ink, h, base).unwrap_or_default(),
    }
}

impl App {
    pub fn learn(&mut self, f: impl FnOnce(&mut Hand)) {
        let h = self.rec.hand().edit(f);
        if let Err(e) = h.save(&sys::hand_file()) {
            self.s.fail(format!("{}: {e}", self.s.t("บันทึกลายมือไม่ได้", "Can't save your handwriting")));
        }
        self.rec.set_hand(h);
    }

    pub fn tuned(&mut self, ticket: u64, text: String) {
        if let Some(t) = self.tune.as_mut().filter(|t| t.ticket == ticket && t.text.is_none()) {
            t.text = Some(text);
        }
    }

    pub fn tune_ui(&mut self, ctx: &Context) {
        let Some(mut u) = self.tune.take() else { return };
        let mut open = true;
        let title = self.s.t("ปรับจูนตามลายมือของฉัน", "Learn my handwriting");
        Window::new(title).open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(560.0f32.min(ctx.content_rect().width() - 60.0));
            let sets = hand::sets();
            let h = self.rec.hand();
            ui.horizontal(|ui| {
                for (i, (th, en, v)) in sets.iter().enumerate() {
                    let n = v.iter().filter(|c| h.letters().contains_key(c)).count();
                    let g = ["12", "ก", "◌ิ", "abc", "ABC"][i];
                    if ui.add(Button::selectable(u.set == i, RichText::new(g).size(17.0)).min_size(vec2(52.0, 38.0))).on_hover_text(format!("{} {n}/{}", self.s.t(th, en), v.len())).clicked() {
                        u.wipe();
                        (u.set, u.at) = (i, v.iter().position(|c| !h.letters().contains_key(c)).unwrap_or(0));
                    }
                }
                look::sep(ui);
                if ui.add(Button::selectable(u.set == sets.len(), format!("{}  {}", ic::SIGNATURE, self.s.t("ลองเขียนทั้งบรรทัด", "Try a whole line"))).min_size(vec2(0.0, 38.0))).clicked() {
                    u.wipe();
                    u.set = sets.len();
                }
            });
            ui.add_space(6.0);
            match sets.get(u.set) {
                Some((_, _, v)) => self.tune_letters(ui, &mut u, v, &h),
                None => self.tune_line(ui, &mut u, &h),
            }
            u.samples.clear();
            if !h.letters().is_empty() {
                ui.add_space(4.0);
                let l = if u.sure { self.s.t("กดอีกครั้งเพื่อลืมทั้งหมด", "Press again to forget everything") } else { self.s.t("ลืมลายมือทั้งหมด", "Forget all of it") };
                if ui.add(Button::new(RichText::new(format!("{}  {l}", ic::TRASH)).small()).frame_when_inactive(false)).clicked() {
                    if u.sure {
                        self.learn(Hand::clear);
                    }
                    u.sure = !u.sure;
                }
            }
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            open = false;
        }
        if open {
            self.tune = Some(u);
        }
    }

    /// The sheet to write on. True once the pen has rested for `rest` seconds.
    fn pad(&self, ui: &mut Ui, u: &mut Tune, size: Vec2, unit: f32, left: f32, model: Option<(&str, bool)>, rest: f32) -> bool {
        let t = look::theme(ui.ctx());
        let (r, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let p = ui.painter().with_clip_rect(r);
        p.rect_filled(r, 12.0, if t.dark { Color32::from_rgb(28, 32, 35) } else { Color32::WHITE });
        p.rect_stroke(r, 12.0, epaint::Stroke::new(1.0, t.line), StrokeKind::Inside);
        let base = r.top() + r.height() * 0.62;
        let k = unit / LETTER;
        p.hline(r.x_range().shrink(10.0), base, epaint::Stroke::new(1.4, t.accent.gamma_multiply(0.6)));
        p.extend(Shape::dashed_line(&[pos2(r.left() + 10.0, base - unit), pos2(r.right() - 10.0, base - unit)], epaint::Stroke::new(1.0, t.accent.gamma_multiply(0.45)), 5.0, 5.0));
        if let Some((s, mark)) = model {
            // A faint letter shows where and how large; thirty points of this font are sixteen units high.
            let font = FontId::new(30.0 * k, FontFamily::Name(self.s.cfg.hand_font.as_str().into()));
            let w = p.layout_no_wrap(s.into(), font.clone(), t.dim).size().x;
            let g = p.layout_no_wrap(s.into(), font, t.dim.gamma_multiply(if mark { 0.30 } else { 0.20 }));
            // The galley's rows know where the letters stand.
            let ascent = g.rows.first().and_then(|r| r.row.glyphs.first()).map_or(0.0, |g| g.pos.y);
            p.galley(pos2(r.center().x - w / 2.0, base - ascent), g, t.dim);
        }
        let to = |q: Pos2| Pt { x: (q.x - r.left() - left) / k, y: (q.y - base) / k, p: 0.5, t: 0 };
        let back = |q: &Pt| pos2(r.left() + left + q.x * k, base + q.y * k);
        let mine = resp.is_pointer_button_down_on() || !u.cur.is_empty();
        for s in std::mem::take(&mut u.samples) {
            if s.down && mine && (s.pressed || !u.cur.is_empty()) {
                if s.pressed && !r.contains(s.pos) {
                    continue;
                }
                if u.given {
                    u.wipe();
                }
                u.cur.push(to(s.pos));
                u.up = None;
            } else if !s.down && !u.cur.is_empty() {
                let mut v = std::mem::take(&mut u.cur);
                if v.len() == 1 {
                    v.push(Pt { x: v[0].x + 0.3, ..v[0] });
                }
                u.ink.push(Tune::stroke(v));
                u.up = Some(Instant::now());
                u.text = None;
                u.ticket += 1;
                u.note = None;
            }
        }
        let ink = epaint::Stroke::new((unit * 0.07).max(2.0), t.ink);
        if u.given {
            // Fit what came from the page into the pad.
            let b = crate::assist::path_bounds(&u.ink);
            let z = ((r.width() - 40.0) / b.w().max(1.0)).min((r.height() - 40.0) / b.h().max(1.0)).min(6.0);
            for i in &u.ink {
                if let Kind::Stroke(s) = &i.kind {
                    p.line(s.pts.iter().map(|q| r.center() + vec2(q.x - (b.x0 + b.x1) / 2.0, q.y - (b.y0 + b.y1) / 2.0) * z).collect(), ink);
                }
            }
            return false;
        }
        for i in &u.ink {
            if let Kind::Stroke(s) = &i.kind {
                p.line(s.pts.iter().map(back).collect(), ink);
            }
        }
        p.line(u.cur.iter().map(back).collect(), ink);
        match u.up {
            Some(up) if !u.ink.is_empty() => {
                let left = Duration::from_secs_f32(rest).saturating_sub(up.elapsed());
                ui.ctx().request_repaint_after(left.max(Duration::from_millis(20)));
                left.is_zero()
            }
            _ => false,
        }
    }

    fn tune_letters(&mut self, ui: &mut Ui, u: &mut Tune, set: &[char], h: &Hand) {
        let t = look::theme(ui.ctx());
        u.at = u.at.min(set.len() - 1);
        let c = set[u.at];
        let mark = hand::is_mark(c);
        let shown = if mark { format!("ก{c}") } else { c.to_string() };
        ui.horizontal(|ui| {
            ui.label(RichText::new(&shown).size(44.0));
            ui.vertical(|ui| {
                let l = if mark { self.s.t("เขียนเฉพาะสระหรือวรรณยุกต์ ในตำแหน่งบนตัว ก ที่จางไว้", "Write only the mark, where it sits on the faint letter") } else { self.s.t("เขียนแบบที่เขียนเป็นปกติ แล้วยกปากการอสักครู่ จะไปตัวถัดไปเอง", "Write it your usual way and lift the pen; the next one follows") };
                ui.label(l);
                let n = set.iter().filter(|c| h.letters().contains_key(c)).count();
                ui.label(RichText::new(format!("{n}/{} · {}", set.len(), self.s.t("เขียนซ้ำได้ ยิ่งหลายแบบยิ่งแม่น ข้ามตัวที่ไม่ใช้ได้", "Repeat for more accuracy; skip what you never use"))).small().color(t.dim));
            });
        });
        let w = ui.available_width();
        if self.pad(ui, u, vec2(w, 230.0), 92.0, w / 2.0, Some((&shown, mark)), 0.9) {
            let ink = std::mem::take(&mut u.ink);
            self.learn(|h| h.show(c, &ink, LETTER, 0.0));
            u.wipe();
            u.at = (u.at + 1) % set.len();
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            if look::tool(ui, ic::CARET_LEFT, false, self.s.t("ตัวก่อนหน้า", "Previous")).clicked() {
                u.wipe();
                u.at = (u.at + set.len() - 1) % set.len();
            }
            if look::tool(ui, ic::CARET_RIGHT, false, self.s.t("ข้ามตัวนี้", "Skip")).clicked() {
                u.wipe();
                u.at = (u.at + 1) % set.len();
            }
            if look::tool(ui, ic::ARROW_COUNTER_CLOCKWISE, false, self.s.t("เขียนตัวนี้ใหม่", "Write this again")).clicked() {
                u.wipe();
            }
            if h.letters().contains_key(&c) && look::tool(ui, ic::TRASH, false, self.s.t("ลืมตัวนี้", "Forget this letter")).clicked() {
                u.wipe();
                self.learn(|h| h.forget(c));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(3.0);
            for (i, c) in set.iter().enumerate() {
                let n = h.letters().get(c).map_or(0, Vec::len);
                let (r, resp) = ui.allocate_exact_size(vec2(33.0, 34.0), Sense::click());
                let bg = if i == u.at { t.soft } else if resp.hovered() { t.accent.gamma_multiply(0.1) } else { ui.visuals().extreme_bg_color };
                ui.painter().rect_filled(r, 7.0, bg);
                let s = if hand::is_mark(*c) { format!("◌{c}") } else { c.to_string() };
                ui.painter().text(r.center() - vec2(0.0, 2.0), Align2::CENTER_CENTER, s, FontId::proportional(16.0), if n > 0 { t.accent } else { t.dim });
                for k in 0..n.min(6) {
                    ui.painter().circle_filled(r.center_bottom() + vec2(k as f32 * 4.5 - (n.min(6) - 1) as f32 * 2.25, -4.0), 1.5, t.accent);
                }
                if resp.clicked() {
                    u.wipe();
                    u.at = i;
                }
            }
        });
    }

    fn tune_line(&mut self, ui: &mut Ui, u: &mut Tune, h: &Hand) {
        let t = look::theme(ui.ctx());
        ui.label(self.s.t("เขียนคำหรือประโยค ดูว่าอ่านได้ว่าอะไร ถ้าผิดให้แก้แล้วกดจำ", "Write a word or a sentence and see how it is read. Correct it and press Remember"));
        let w = ui.available_width();
        let rested = self.pad(ui, u, vec2(w, 150.0), 40.0, 16.0, None, 1.0);
        if rested && u.text.is_none() {
            u.up = None;
            let (rec, tx, c, ink, ticket, have) = (self.rec.clone(), self.tx.clone(), ui.ctx().clone(), u.ink.clone(), u.ticket, self.models);
            self.model_used = Some(Instant::now());
            self.s.pool.run(move || {
                let _ = tx.send(Msg::Tuned { ticket, text: read(&rec, &ink, have) });
                c.request_repaint();
            });
        }
        let mut keep = false;
        ui.horizontal(|ui| {
            match &mut u.text {
                Some(s) => {
                    ui.add(TextEdit::singleline(s).hint_text(self.s.t("พิมพ์ว่าเขียนว่าอะไร", "Type what it says")).font(FontId::proportional(18.0)).desired_width(w - 210.0).margin(Margin::symmetric(8, 7)));
                    keep = ui.add_enabled_ui(!s.trim().is_empty(), |ui| look::primary(ui, format!("{}  {}", ic::CHECK, self.s.t("จำไว้", "Remember")))).inner.clicked();
                }
                None => {
                    if u.ink.is_empty() {
                        ui.label(RichText::new(self.s.t("เขียนในกรอบได้เลย", "Write in the box")).color(t.dim));
                    } else {
                        ui.spinner();
                    }
                }
            }
            if look::tool(ui, ic::ARROW_COUNTER_CLOCKWISE, false, self.s.t("ล้างแล้วเขียนใหม่", "Clear and write again")).clicked() {
                u.wipe();
                u.note = None;
            }
        });
        if keep && let Some(s) = u.text.clone() {
            let l = crate::assist::letter(&u.ink);
            let base = crate::assist::baseline(&u.ink, l).map_or(0.0, |b| b.y((b.x0 + b.x1) / 2.0));
            let ink = u.ink.clone();
            let mut n = 0;
            self.learn(|h| n = h.learn(&ink, l, base, s.trim()));
            u.wipe();
            u.note = Some(if n > 0 { format!("{} {n} {}", self.s.t("จำตัวอักษรได้", "Learned"), self.s.t("ตัว", "letters")) } else { self.s.t("จำคำไว้แล้ว แต่แยกทีละตัวไม่ออก ลองสอนทีละตัวก่อน", "The words are kept, but the letters could not be told apart. Teach single letters first").into() });
        }
        if let Some(n) = &u.note {
            ui.label(RichText::new(n).color(t.accent));
        }
        if !h.words().is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(self.s.t("คำของฉัน (คลิกเพื่อเอาออก)", "My words (click to remove)")).small().color(t.dim));
            let mut gone = None;
            ScrollArea::vertical().max_height(90.0).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for w in h.words() {
                        if ui.small_button(w).clicked() {
                            gone = Some(w.clone());
                        }
                    }
                });
            });
            if let Some(w) = gone {
                self.learn(|h| h.forget_word(&w));
            }
        }
    }
}
