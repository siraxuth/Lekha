//! Turns pages into pixels. Everything visible goes through [`Sink`], which has one
//! implementation for the screen (here) and one for PDF export.

use crate::{
    ink::{self, Geom},
    model::*,
    text::{self, FACES},
};
use hayro::hayro_syntax::Pdf;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, mpsc},
};
use vello_cpu::{
    Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit,
    color::{AlphaColor, Srgb},
    kurbo::{Affine, BezPath, Cap, Join, Rect as KRect, Stroke as KStroke},
    peniko::{BlendMode, Compose, ImageSampler, Mix},
};

pub struct LineStyle {
    pub width: f32,
    pub dashed: bool,
    pub flat: bool,
}

pub trait Sink {
    fn fill(&mut self, p: &BezPath, c: Rgba, multiply: bool);
    fn line(&mut self, p: &BezPath, st: LineStyle, c: Rgba, multiply: bool);
    fn text(&mut self, t: &Text);
    fn picture(&mut self, p: &Picture);
    fn pdf(&mut self, asset: &str, page: usize, size: [f32; 2]);
}

// ---------------------------------------------------------------- assets

const PAGE_CACHE: usize = 6;

type PdfRaster = ((String, usize, u32), Arc<Pixmap>);

/// Decoded pictures and PDFs of one notebook, shared by all render threads.
pub struct Assets {
    pub dir: PathBuf,
    images: Mutex<HashMap<String, Option<Arc<Pixmap>>>>,
    pdfs: Mutex<HashMap<String, Option<Arc<Pdf>>>>,
    pages: Mutex<VecDeque<PdfRaster>>,
}

impl Assets {
    pub fn new(dir: PathBuf) -> Arc<Self> {
        Arc::new(Self { dir, images: Mutex::default(), pdfs: Mutex::default(), pages: Mutex::default() })
    }

    pub fn path(&self, asset: &str) -> PathBuf {
        self.dir.join("assets").join(asset)
    }

    pub fn image(&self, asset: &str) -> Option<Arc<Pixmap>> {
        let mut m = lock(&self.images);
        if let Some(i) = m.get(asset) {
            return i.clone();
        }
        let img = std::fs::read(self.path(asset)).ok().and_then(|b| decode(&b)).map(Arc::new);
        m.insert(asset.into(), img.clone());
        img
    }

    pub fn pdf(&self, asset: &str) -> Option<Arc<Pdf>> {
        let mut m = lock(&self.pdfs);
        if let Some(p) = m.get(asset) {
            return p.clone();
        }
        let pdf = std::fs::read(self.path(asset)).ok().and_then(|b| open_pdf(b).ok()).map(Arc::new);
        m.insert(asset.into(), pdf.clone());
        pdf
    }

    /// Rasterise a whole PDF page once per zoom level; tiles are cut from it.
    fn pdf_page(&self, asset: &str, page: usize, size: [f32; 2], scale: f32) -> Option<Arc<Pixmap>> {
        let key = (asset.to_string(), page, scale.to_bits());
        if let Some(p) = lock(&self.pages).iter().find(|p| p.0 == key) {
            return Some(p.1.clone());
        }
        let pdf = self.pdf(asset)?;
        let (w, h) = ((size[0] * scale).ceil() as u16, (size[1] * scale).ceil() as u16);
        let px = Arc::new(pdf_raster(&pdf, page, size, scale, [0.0; 2], w, h)?);
        let mut c = lock(&self.pages);
        c.push_back((key, px.clone()));
        if c.len() > PAGE_CACHE {
            c.pop_front();
        }
        Some(px)
    }
}

pub fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn open_pdf(data: Vec<u8>) -> Result<Pdf, String> {
    std::panic::catch_unwind(|| Pdf::new(data).map_err(|e| format!("{e:?}")))
        .unwrap_or_else(|_| Err("damaged PDF".into()))
}

fn decode(b: &[u8]) -> Option<Pixmap> {
    let mut img = image::load_from_memory(b).ok()?;
    if img.width().max(img.height()) > 4096 {
        img = img.resize(4096, 4096, image::imageops::FilterType::Triangle);
    }
    let img = img.into_rgba8();
    let (w, h) = (img.width() as u16, img.height() as u16);
    let mut pm = Pixmap::new(w, h);
    for (d, s) in pm.data_as_u8_slice_mut().chunks_exact_mut(4).zip(img.as_raw().chunks_exact(4)) {
        let a = s[3] as u16;
        for i in 0..3 {
            d[i] = ((s[i] as u16 * a + 127) / 255) as u8;
        }
        d[3] = s[3];
    }
    Some(pm)
}

/// Draw part of a PDF page. `off` is the top left corner in pixels.
fn pdf_raster(pdf: &Pdf, page: usize, size: [f32; 2], scale: f32, off: [f32; 2], w: u16, h: u16) -> Option<Pixmap> {
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let page = pdf.pages().get(page)?;
        let (pw, ph) = page.render_dimensions();
        let tf = Affine::translate((-off[0] as f64, -off[1] as f64))
            * Affine::scale_non_uniform((size[0] * scale / pw) as f64, (size[1] * scale / ph) as f64)
            * hayro_tf(page);
        let mut ctx = RenderContext::new(w.max(1), h.max(1));
        let cache = hayro::RenderCache::new();
        hayro::render_into(page, &cache, &Default::default(), &Default::default(), &mut ctx, tf);
        ctx.flush();
        Some(finish(&ctx, AlphaColor::WHITE))
    }));
    match r {
        Ok(p) => p,
        Err(_) => {
            log::warn!("PDF page {page} could not be rendered");
            None
        }
    }
}

fn hayro_tf(page: &hayro::hayro_syntax::page::Page<'_>) -> Affine {
    use hayro::hayro_interpret::util::TransformExt;
    page.initial_transform(true).to_kurbo()
}

fn finish(ctx: &RenderContext, clear: AlphaColor<Srgb>) -> Pixmap {
    let mut pm = Pixmap::new(ctx.width(), ctx.height());
    ctx.render_with(&mut pm, &mut Resources::default(), RasterizerSettings { target_init: TargetInit::Clear(clear), ..Default::default() });
    pm
}

/// Text of one PDF page, for search.
pub fn pdf_text(pdf: &Pdf, page: usize) -> String {
    use hayro::hayro_interpret::{self as hi, font::GlyphRun};
    #[derive(Default)]
    struct Grab {
        out: String,
        last: Option<(f64, f64)>,
    }
    impl<'a> hi::Device<'a> for Grab {
        fn draw_image(&mut self, _: hi::Image<'a, '_>, _: hi::ImageDrawProps<'a>) {}
        fn push_clip_path(&mut self, _: &hi::ClipPath) {}
        fn push_clip_rect(&mut self, _: &KRect) {}
        fn push_transparency_group(&mut self, _: f32, _: Option<hi::SoftMask<'a>>, _: hi::BlendMode, _: bool, _: bool) {}
        fn pop_clip(&mut self) {}
        fn pop_transparency_group(&mut self) {}
        fn draw_path(&mut self, _: &BezPath, _: hi::DrawProps<'a>, _: &hi::DrawMode) {}
        fn draw_rect(&mut self, _: &KRect, _: hi::DrawProps<'a>, _: &hi::DrawMode) {}
        fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: hi::DrawProps<'a>, _: &hi::DrawMode) {
            for g in run.glyphs() {
                let p = (props.transform * g.transform()).translation();
                if let Some((x, y)) = self.last {
                    if (p.y - y).abs() > 6.0 {
                        self.out.push('\n');
                    } else if p.x < x - 1.0 || p.x - x > 40.0 {
                        self.out.push(' ');
                    }
                }
                self.last = Some((p.x, p.y));
                match g.as_unicode() {
                    Some(hayro_cmap::BfString::Char(c)) => self.out.push(c),
                    Some(hayro_cmap::BfString::String(s)) => self.out.push_str(&s),
                    None => {}
                }
            }
        }
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Some(page) = pdf.pages().get(page) else { return String::new() };
        let mut g = Grab::default();
        let (w, h) = page.render_dimensions();
        let cache = hi::InterpreterCache::new();
        let mut st = hi::Context::new(hayro_tf(page), KRect::new(0.0, 0.0, w as f64, h as f64), &cache, page.xref(), Default::default());
        hi::interpret_page(page, &mut st, &mut g);
        g.out
    }))
    .unwrap_or_default()
}

// ---------------------------------------------------------------- screen sink

struct Raster<'a> {
    ctx: RenderContext,
    base: Affine,
    scale: f32,
    assets: &'a Assets,
}

fn col(c: Rgba) -> AlphaColor<Srgb> {
    AlphaColor::from_rgba8(c[0], c[1], c[2], c[3])
}

impl Raster<'_> {
    fn paint(&mut self, c: Rgba, multiply: bool) {
        self.ctx.set_transform(self.base);
        self.ctx.set_paint(col(c));
        let mix = if multiply { Mix::Multiply } else { Mix::Normal };
        self.ctx.set_blend_mode(BlendMode { mix, compose: Compose::SrcOver });
    }
    fn blit(&mut self, img: Arc<Pixmap>, tf: Affine) {
        let (w, h) = (img.width() as f64, img.height() as f64);
        self.ctx.set_blend_mode(BlendMode::default());
        self.ctx.set_transform(tf);
        self.ctx.reset_paint_transform();
        self.ctx.set_paint(vello_cpu::Image { image: vello_cpu::ImageSource::Pixmap(img), sampler: ImageSampler::default() });
        self.ctx.fill_rect(&KRect::new(0.0, 0.0, w, h));
    }
}

impl Sink for Raster<'_> {
    fn fill(&mut self, p: &BezPath, c: Rgba, multiply: bool) {
        self.paint(c, multiply);
        self.ctx.fill_path(p);
    }
    fn line(&mut self, p: &BezPath, st: LineStyle, c: Rgba, multiply: bool) {
        self.paint(c, multiply);
        // Hairlines thinner than a pixel would shimmer while zooming out.
        let w = st.width.max(0.6 / self.scale) as f64;
        let mut k = KStroke::new(w).with_join(Join::Round).with_caps(if st.flat { Cap::Butt } else { Cap::Round });
        if st.dashed {
            k = k.with_dashes(0.0, [w * 3.0, w * 2.6]);
        }
        self.ctx.set_stroke(k);
        self.ctx.stroke_path(p);
    }
    fn text(&mut self, t: &Text) {
        let l = text::layout(t);
        self.paint(t.color, false);
        for r in &l.runs {
            let s = t.size / FACES[r.face].upem;
            let mut x = t.pos[0] + r.x;
            for g in &r.glyphs {
                let tf = self.base * Affine::translate(((x + g.dx * s) as f64, (t.pos[1] + r.y - g.dy * s) as f64)) * Affine::scale(s as f64);
                self.ctx.set_transform(tf);
                let o = text::outline(r.face, g.id);
                self.ctx.fill_path(&o);
                if t.bold {
                    self.ctx.set_stroke(KStroke::new((FACES[r.face].upem * 0.045) as f64).with_join(Join::Round));
                    self.ctx.stroke_path(&o);
                }
                x += g.adv * s;
            }
        }
    }
    fn picture(&mut self, p: &Picture) {
        let Some(img) = self.assets.image(&p.asset) else { return };
        let [x, y, w, h] = p.rect.map(|v| v as f64);
        let tf = self.base
            * Affine::translate((x + w / 2.0, y + h / 2.0))
            * Affine::rotate(p.rot as f64)
            * Affine::translate((-w / 2.0, -h / 2.0))
            * Affine::scale_non_uniform(w / img.width() as f64, h / img.height() as f64);
        self.blit(img, tf);
    }
    fn pdf(&mut self, asset: &str, page: usize, size: [f32; 2]) {
        let big = size[0].max(size[1]) * self.scale;
        let c = self.base.as_coeffs();
        if big <= 3200.0 {
            if let Some(px) = self.assets.pdf_page(asset, page, size, self.scale) {
                self.blit(px, Affine::translate((c[4], c[5])));
            }
        } else if let Some(pdf) = self.assets.pdf(asset) {
            // Too large to keep whole: draw just this tile.
            let (w, h) = (self.ctx.width(), self.ctx.height());
            if let Some(px) = pdf_raster(&pdf, page, size, self.scale, [-c[4] as f32, -c[5] as f32], w, h) {
                self.blit(Arc::new(px), Affine::IDENTITY);
            }
        }
    }
}

// ---------------------------------------------------------------- what a page looks like

fn rect_path(r: [f32; 4]) -> BezPath {
    let [x, y, w, h] = r.map(|v| v as f64);
    let mut p = BezPath::new();
    p.move_to((x, y));
    p.line_to((x + w, y));
    p.line_to((x + w, y + h));
    p.line_to((x, y + h));
    p.close_path();
    p
}

pub fn is_dark(c: Rgba) -> bool {
    (c[0] as u32 * 299 + c[1] as u32 * 587 + c[2] as u32 * 114) / 1000 < 110
}

/// Paper as it looks at night: the light sheets turn dark, each keeping a hint of its tint.
pub fn night_paper(c: Rgba) -> Rgba {
    if is_dark(c) {
        return c;
    }
    let k = |v: u8, base: f32| (base + (v as f32 - 243.0) * 0.45).clamp(16.0, 60.0) as u8;
    [k(c[0], 29.0), k(c[1], 33.0), k(c[2], 35.0), c[3]]
}

/// Is the page dark as shown?
pub fn page_dark(bg: &Background, night: bool) -> bool {
    matches!(bg, Background::Paper { color, .. } if night || is_dark(*color))
}

/// Ink as it looks on this paper. Dark ink turns light on dark paper; saved colours never change.
pub fn ink_on(c: Rgba, dark: bool) -> Rgba {
    if !dark {
        return c;
    }
    let l = (c[0] as f32 * 0.299 + c[1] as f32 * 0.587 + c[2] as f32 * 0.114) / 255.0;
    if l > 0.55 {
        return c;
    }
    // Mix towards white, the darker the more; greys end near white and hues stay recognisable.
    let grey = c[..3].iter().max().zip(c[..3].iter().min()).is_some_and(|(a, b)| a - b < 40);
    let k = if grey { 0.92 - l * 0.7 } else { ((0.62 - l) * 0.95).clamp(0.0, 0.7) };
    let m = |v: u8| (v as f32 + (255.0 - v as f32) * k) as u8;
    [m(c[0]), m(c[1]), m(c[2]), c[3]]
}

/// `view` is the part that will be seen; patterns are only drawn there.
pub fn background(s: &mut dyn Sink, bg: &Background, size: [f32; 2], night: bool, view: &Rect) {
    let [w, h] = size;
    match bg {
        Background::Paper { kind, color } => {
            let c = if night { night_paper(*color) } else { *color };
            let e = Rect { x0: view.x0.max(0.0), y0: view.y0.max(0.0), x1: view.x1.min(w), y1: view.y1.min(h) };
            if e.x1 > e.x0 && e.y1 > e.y0 {
                s.fill(&rect_path([e.x0, e.y0, e.x1 - e.x0, e.y1 - e.y0]), c, false);
                paper(s, *kind, is_dark(c), w, h, &e);
            }
        }
        Background::Pdf { asset, page } => {
            s.fill(&rect_path([0.0, 0.0, w, h]), [255; 4], false);
            s.pdf(asset, *page, size);
        }
        Background::Image { asset } => {
            s.fill(&rect_path([0.0, 0.0, w, h]), [255; 4], false);
            s.picture(&Picture { rect: [0.0, 0.0, w, h], asset: asset.clone(), rot: 0.0 });
        }
    }
}

fn paper(s: &mut dyn Sink, kind: Paper, dark: bool, w: f32, h: f32, view: &Rect) {
    let faint: Rgba = if dark { [255, 255, 255, 44] } else { [70, 100, 140, 70] };
    let light: Rgba = if dark { [255, 255, 255, 22] } else { [70, 100, 140, 36] };
    let red: Rgba = if dark { [255, 130, 130, 90] } else { [225, 90, 90, 120] };
    let ink: Rgba = if dark { [255, 255, 255, 150] } else { [60, 70, 85, 200] };
    let lines = |s: &mut dyn Sink, v: &[[f32; 4]], c: Rgba, wd: f32| {
        let mut p = BezPath::new();
        for l in v {
            p.move_to((l[0] as f64, l[1] as f64));
            p.line_to((l[2] as f64, l[3] as f64));
        }
        s.line(&p, LineStyle { width: wd, dashed: false, flat: true }, c, false);
    };
    let steps = |from: f32, to: f32, by: f32| (0..).map(move |i| from + i as f32 * by).take_while(move |v| *v < to);
    // The same steps, starting just before what is seen: an endless page can be very large.
    let seen = |from: f32, to: f32, by: f32, a: f32, b: f32| {
        let skip = ((a - from) / by).floor().max(0.0);
        (0..).map(move |i| from + (skip + i as f32) * by).take_while(move |v| *v < to && *v <= b + by)
    };
    let (vx0, vx1, vy0, vy1) = (view.x0, view.x1, view.y0, view.y1);
    let ruled = |s: &mut dyn Sink, top: f32, gap: f32, x0: f32, x1: f32, y1: f32| {
        let (x0, x1) = (x0.max(vx0 - 2.0), x1.min(vx1 + 2.0));
        if x0 >= x1 {
            return;
        }
        let v: Vec<_> = seen(top, y1, gap, vy0, vy1).map(|y| [x0, y, x1, y]).collect();
        lines(s, &v, faint, 0.7);
    };
    let grid = |s: &mut dyn Sink, gap: f32, c: Rgba, wd: f32| {
        let mut v: Vec<_> = seen(gap, h, gap, vy0, vy1).map(|y| [vx0.max(0.0), y, vx1.min(w), y]).collect();
        v.extend(seen(gap, w, gap, vx0, vx1).map(|x| [x, vy0.max(0.0), x, vy1.min(h)]));
        lines(s, &v, c, wd);
    };
    let label = |s: &mut dyn Sink, x: f32, y: f32, size: f32, t: &str| {
        s.text(&Text { pos: [x, y], width: 400.0, text: t.into(), font: "IBM Plex Sans Thai".into(), size, color: ink, bold: false, underline: false, align: 0, fill: None });
    };
    match kind {
        Paper::Blank => {}
        Paper::Ruled => ruled(s, 72.0, 24.0, 0.0, w, h - 20.0),
        Paper::RuledNarrow => ruled(s, 60.0, 18.0, 0.0, w, h - 16.0),
        Paper::Dotted => {
            let mut p = BezPath::new();
            for y in seen(18.0, h, 18.0, vy0, vy1) {
                for x in seen(18.0, w, 18.0, vx0, vx1) {
                    p.move_to((x as f64, y as f64));
                    p.line_to((x as f64 + 0.01, y as f64));
                }
            }
            let c = [faint[0], faint[1], faint[2], faint[3].saturating_add(60)];
            s.line(&p, LineStyle { width: 1.4, dashed: false, flat: false }, c, false);
        }
        Paper::Grid => grid(s, 18.0, faint, 0.6),
        Paper::Graph => {
            let mm = 72.0 / 25.4;
            grid(s, mm, light, 0.3);
            grid(s, mm * 5.0, light, 0.6);
            grid(s, mm * 10.0, faint, 0.8);
        }
        Paper::Isometric => {
            let g = 20.0;
            let k = 3f32.sqrt();
            let mut v: Vec<_> = steps(g, w, g).map(|x| [x, 0.0, x, h]).collect();
            let mut c = -w / k;
            while c < h + w / k {
                v.push([0.0, c, w, c + w / k]);
                v.push([0.0, c, w, c - w / k]);
                c += 2.0 * g / k;
            }
            // Keep the slanted lines on the page.
            let clip = |l: [f32; 4]| -> Option<[f32; 4]> {
                let [x0, y0, x1, y1] = l;
                let (mut a, mut b) = (0.0f32, 1.0f32);
                let dy = y1 - y0;
                if dy != 0.0 {
                    let (p, q) = (-y0 / dy, (h - y0) / dy);
                    a = a.max(p.min(q));
                    b = b.min(p.max(q));
                }
                (a < b).then(|| [x0 + (x1 - x0) * a, y0 + dy * a, x0 + (x1 - x0) * b, y0 + dy * b])
            };
            let v: Vec<_> = v.into_iter().filter_map(clip).collect();
            lines(s, &v, light, 0.6);
        }
        Paper::Cornell => {
            let (cue, sum, top) = (w * 0.29, h * 0.8, 72.0);
            ruled(s, top + 24.0, 24.0, cue, w, sum - 4.0);
            lines(s, &[[0.0, top, w, top], [cue, top, cue, sum], [0.0, sum, w, sum]], red, 1.1);
        }
        Paper::Legal => {
            ruled(s, 72.0, 24.0, 0.0, w, h - 20.0);
            lines(s, &[[w * 0.16, 0.0, w * 0.16, h], [w * 0.16 + 3.0, 0.0, w * 0.16 + 3.0, h]], red, 0.8);
        }
        Paper::Music => {
            let mut v = vec![];
            for y in steps(64.0, h - 60.0, 74.0) {
                v.extend((0..5).map(|i| [40.0, y + i as f32 * 7.0, w - 40.0, y + i as f32 * 7.0]));
                v.push([40.0, y, 40.0, y + 28.0]);
                v.push([w - 40.0, y, w - 40.0, y + 28.0]);
            }
            lines(s, &v, ink, 0.6);
        }
        Paper::Todo => {
            label(s, 48.0, 36.0, 24.0, "To-do");
            for y in steps(98.0, h - 50.0, 30.0) {
                s.line(&rect_path([48.0, y - 15.0, 13.0, 13.0]), LineStyle { width: 1.0, dashed: false, flat: false }, ink, false);
                lines(s, &[[74.0, y, w - 48.0, y]], faint, 0.7);
            }
        }
        Paper::Weekly => {
            let days = ["Mon · จันทร์", "Tue · อังคาร", "Wed · พุธ", "Thu · พฤหัสบดี", "Fri · ศุกร์", "Sat · เสาร์", "Sun · อาทิตย์", "Notes · โน้ต"];
            let (m, top) = (32.0, 40.0);
            let (cw, ch) = ((w - 2.0 * m) / 2.0, (h - top - m) / 4.0);
            for (i, d) in days.iter().enumerate() {
                let (x, y) = (m + (i % 2) as f32 * cw, top + (i / 2) as f32 * ch);
                s.line(&rect_path([x, y, cw, ch]), LineStyle { width: 0.8, dashed: false, flat: true }, faint, false);
                label(s, x + 8.0, y + 5.0, 11.0, d);
            }
        }
    }
}

fn at_night(k: &Kind) -> Kind {
    let mut k = k.clone();
    match &mut k {
        Kind::Stroke(s) if s.brush != Brush::Highlighter => s.color = ink_on(s.color, true),
        // Text on its own coloured ground, such as a sticky note, already reads well.
        Kind::Text(t) if t.fill.is_none() => t.color = ink_on(t.color, true),
        Kind::Math(m) => m.color = ink_on(m.color, true),
        _ => {}
    }
    k
}

pub fn item(s: &mut dyn Sink, it: &Item, scale: f32, dark: bool) {
    let night;
    let kind = if dark {
        night = at_night(&it.kind);
        &night
    } else {
        &it.kind
    };
    match kind {
        Kind::Stroke(st) => {
            let hl = st.brush == Brush::Highlighter;
            if let Some(f) = st.fill
                && let Geom::Line(p, _) = ink::geometry(st, scale)
            {
                s.fill(&p, f, false);
            }
            let mut c = st.color;
            if hl {
                c[3] = (c[3] as f32 * if dark { 0.38 } else { 0.5 }) as u8;
            }
            match ink::geometry(st, scale) {
                Geom::Line(p, w) => s.line(&p, LineStyle { width: w, dashed: st.dashed, flat: false }, c, hl && !dark),
                Geom::Fill(p) if st.brush == Brush::Pencil => {
                    // Graphite: a soft body with a denser core.
                    s.fill(&p, [c[0], c[1], c[2], (c[3] as f32 * 0.55) as u8], false);
                    let core = Stroke { width: st.width * 0.55, ..st.clone() };
                    if let Geom::Fill(p) = ink::geometry(&core, scale) {
                        s.fill(&p, [c[0], c[1], c[2], (c[3] as f32 * 0.6) as u8], false);
                    }
                }
                Geom::Fill(p) => s.fill(&p, c, false),
            }
        }
        Kind::Text(t) => {
            let h = text::layout(t).height;
            if let Some(f) = t.fill {
                s.fill(&rect_path([t.pos[0] - 6.0, t.pos[1] - 4.0, t.width + 12.0, h + 8.0]), f, false);
            }
            s.text(t);
            if t.underline {
                let mut p = BezPath::new();
                for l in &text::layout(t).lines {
                    let y = (t.pos[1] + l[2] + t.size * 0.13) as f64;
                    p.move_to(((t.pos[0] + l[0]) as f64, y));
                    p.line_to(((t.pos[0] + l[1]) as f64, y));
                }
                s.line(&p, LineStyle { width: t.size * 0.055, dashed: false, flat: true }, t.color, false);
            }
        }
        Kind::Math(m) => match text::formula(&m.latex) {
            Ok(f) => {
                let tf = Affine::translate((m.pos[0] as f64, m.pos[1] as f64)) * Affine::scale(m.size as f64);
                s.fill(&(tf * &f.path), m.color, false);
            }
            Err(_) => s.text(&Text {
                pos: m.pos,
                width: 4000.0,
                text: m.latex.clone(),
                font: String::new(),
                size: m.size,
                color: m.color,
                bold: false,
                underline: false,
                align: 0,
                fill: None,
            }),
        },
        // Made of strokes and texts, which turn dark by themselves.
        Kind::Graph(g) => g.items().iter().for_each(|i| item(s, i, scale, dark)),
        Kind::Picture(p) => s.picture(p),
        Kind::Tape(t) => {
            let mut c = t.color;
            if t.open {
                c[3] = 40;
            }
            s.fill(&rect_path(t.rect), c, false);
            let mut p = BezPath::new();
            let [x, y, w, h] = t.rect;
            let mut d = 8.0;
            while d < w {
                let e = (d + h * 0.35).min(w);
                p.move_to(((x + d) as f64, (y + h) as f64));
                p.line_to(((x + e) as f64, (y + h - (e - d) / 0.35) as f64));
                d += 12.0;
            }
            s.line(&p, LineStyle { width: 2.0, dashed: false, flat: true }, [255, 255, 255, if t.open { 20 } else { 60 }], false);
        }
    }
}

// ---------------------------------------------------------------- jobs

#[derive(Clone)]
pub struct Scene {
    pub size: [f32; 2],
    /// `None` renders items alone on a transparent ground.
    pub bg: Option<Background>,
    pub items: Items,
    pub hide: Arc<HashSet<Id>>,
    pub assets: Arc<Assets>,
    /// Paper colour hint when `bg` is `None`.
    pub dark: bool,
    /// Show light paper as dark.
    pub night: bool,
}

impl Scene {
    pub fn of(p: &Page, assets: &Arc<Assets>) -> Self {
        Self { size: p.extent(), bg: Some(p.bg.clone()), items: p.items.clone().unwrap_or_default(), hide: Arc::default(), assets: assets.clone(), dark: false, night: false }
    }

    /// Render `w`x`h` pixels whose top left corner is at pixel `off` of the scaled page.
    pub fn raster(&self, scale: f32, off: [f32; 2], w: u16, h: u16) -> Pixmap {
        let base = Affine::translate((-off[0] as f64, -off[1] as f64)) * Affine::scale(scale as f64);
        let mut r = Raster { ctx: RenderContext::new(w.max(1), h.max(1)), base, scale, assets: &self.assets };
        let view = Rect { x0: off[0] / scale, y0: off[1] / scale, x1: (off[0] + w as f32) / scale, y1: (off[1] + h as f32) / scale };
        let mut dark = self.dark;
        if let Some(bg) = &self.bg {
            dark = page_dark(bg, self.night);
            background(&mut r, bg, self.size, self.night, &view.grow(1.0));
        }
        for it in self.items.iter() {
            if !self.hide.contains(&it.id) && it.bbox().grow(6.0).hits(&view) {
                item(&mut r, it, scale, dark);
            }
        }
        r.ctx.flush();
        finish(&r.ctx, AlphaColor::TRANSPARENT)
    }

    /// The whole page, `width` pixels wide.
    pub fn whole(&self, width: f32) -> Pixmap {
        let s = (width / self.size[0]).min(16_000.0 / self.size[0].max(self.size[1]));
        let width = self.size[0] * s;
        self.raster(s, [0.0; 2], (width - 0.01).ceil() as u16, (self.size[1] * s - 0.01).ceil() as u16)
    }
}

pub fn png(pm: &Pixmap) -> Vec<u8> {
    let mut rgba = pm.data_as_u8_slice().to_vec();
    for p in rgba.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    if let Some(i) = image::RgbaImage::from_raw(pm.width() as u32, pm.height() as u32, rgba) {
        let _ = i.write_to(&mut out, image::ImageFormat::Png);
    }
    out.into_inner()
}

/// A few background threads that run closures, newest first.
pub struct Pool {
    q: Arc<(Mutex<VecDeque<Job>>, Condvar)>,
}
type Job = Box<dyn FnOnce() + Send>;

impl Pool {
    pub fn new() -> Self {
        let q: Arc<(Mutex<VecDeque<Job>>, Condvar)> = Arc::default();
        let n = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 4));
        for _ in 0..n {
            let q = q.clone();
            let _ = std::thread::Builder::new().name("render".into()).stack_size(8 << 20).spawn(move || {
                loop {
                    let job = {
                        let mut g = lock(&q.0);
                        loop {
                            // What was asked for last is what is on screen now.
                            if let Some(j) = g.pop_back() {
                                break j;
                            }
                            g = q.1.wait(g).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                }
            });
        }
        Self { q }
    }
    pub fn run(&self, f: impl FnOnce() + Send + 'static) {
        lock(&self.q.0).push_back(Box::new(f));
        self.q.1.notify_one();
    }
    /// Run `f` in the background and receive its result.
    pub fn ask<T: Send + 'static>(&self, wake: impl FnOnce() + Send + 'static, f: impl FnOnce() -> T + Send + 'static) -> mpsc::Receiver<T> {
        let (tx, rx) = mpsc::channel();
        self.run(move || {
            let _ = tx.send(f());
            wake();
        });
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(items: Vec<Arc<Item>>, bg: Option<Background>) -> Scene {
        Scene { size: [200.0, 200.0], bg, items: Arc::new(items), hide: Arc::default(), assets: Assets::new("/nonexistent".into()), dark: false, night: false }
    }
    fn hl(y: f32) -> Arc<Item> {
        Item::new(Kind::Stroke(Stroke {
            brush: Brush::Highlighter,
            color: [255, 220, 0, 255],
            width: 20.0,
            fill: None,
            dashed: false,
            pts: [(10.0, y), (190.0, y), (10.0, y), (190.0, y)].iter().map(|p| Pt { x: p.0, y: p.1, p: 0.5, t: 0 }).collect(),
            at: 0,
        }))
    }

    #[test]
    fn highlighter_does_not_darken_itself() {
        let white = Background::Paper { kind: Paper::Blank, color: [255; 4] };
        let s = scene(vec![hl(100.0)], Some(white));
        let pm = s.raster(1.0, [0.0; 2], 200, 200);
        let (mid, edge) = (pm.sample(100, 100), pm.sample(100, 93));
        assert_eq!(mid.to_u32(), edge.to_u32());
        assert!(mid.b < 200 && mid.r == 255);
    }

    #[test]
    fn tiles_match_the_whole_page() {
        for kind in Paper::ALL {
            let s = scene(vec![hl(60.0)], Some(Background::Paper { kind, color: [255; 4] }));
            let whole = s.raster(1.0, [0.0; 2], 200, 200);
            let tile = s.raster(1.0, [100.0, 50.0], 64, 64);
            for (x, y) in [(3, 3), (30, 10), (63, 63), (17, 40)] {
                let (a, b) = (whole.sample(100 + x, 50 + y), tile.sample(x, y));
                assert!(a.r.abs_diff(b.r) < 3 && a.b.abs_diff(b.b) < 3, "{kind:?} differs at {x},{y}");
            }
        }
    }

    #[test]
    fn damaged_pdf_is_an_error() {
        assert!(open_pdf(b"%PDF-1.7 garbage".to_vec()).is_err());
    }
}
