//! PDF export. Imported PDF pages are embedded unchanged, so their text stays
//! sharp and selectable; ink is written as vector paths on top.

use crate::{
    model::*,
    render::{self, Assets, LineStyle, Scene, Sink},
    text::{self, FACES},
};
use krilla::{
    Document,
    blend::BlendMode,
    color::rgb,
    geom::{PathBuilder, Point, Size, Transform},
    image::Image,
    num::NormalizedF32,
    page::PageSettings,
    paint::{Fill, LineCap, LineJoin, Stroke as KStroke, StrokeDash},
    pdf::PdfDocument,
    surface::Surface,
    text::{Font, GlyphId, KrillaGlyph},
};
use std::{collections::HashMap, io, path::Path, sync::Arc};
use vello_cpu::kurbo::{BezPath, PathEl};

#[derive(Default)]
struct Shared {
    fonts: HashMap<usize, Font>,
    pdfs: HashMap<String, Option<PdfDocument>>,
    images: HashMap<String, Option<Image>>,
}

struct PdfSink<'a, 'b> {
    s: &'a mut Surface<'b>,
    sh: &'a mut Shared,
    assets: &'a Assets,
}

fn opacity(c: Rgba) -> NormalizedF32 {
    NormalizedF32::new(c[3] as f32 / 255.0).unwrap_or(NormalizedF32::ONE)
}

fn path(p: &BezPath) -> Option<krilla::geom::Path> {
    let mut b = PathBuilder::new();
    for e in p.elements() {
        match *e {
            PathEl::MoveTo(p) => b.move_to(p.x as f32, p.y as f32),
            PathEl::LineTo(p) => b.line_to(p.x as f32, p.y as f32),
            PathEl::QuadTo(a, p) => b.quad_to(a.x as f32, a.y as f32, p.x as f32, p.y as f32),
            PathEl::CurveTo(a, c, p) => b.cubic_to(a.x as f32, a.y as f32, c.x as f32, c.y as f32, p.x as f32, p.y as f32),
            PathEl::ClosePath => b.close(),
        }
    }
    b.finish()
}

impl PdfSink<'_, '_> {
    fn draw(&mut self, p: &BezPath, fill: Option<Fill>, stroke: Option<KStroke>, multiply: bool) {
        let Some(p) = path(p) else { return };
        if multiply {
            self.s.push_blend_mode(BlendMode::Multiply);
        }
        self.s.set_fill(fill);
        self.s.set_stroke(stroke);
        self.s.draw_path(&p);
        if multiply {
            self.s.pop();
        }
    }
}

impl Sink for PdfSink<'_, '_> {
    fn fill(&mut self, p: &BezPath, c: Rgba, multiply: bool) {
        let f = Fill { paint: rgb::Color::new(c[0], c[1], c[2]).into(), opacity: opacity(c), ..Default::default() };
        self.draw(p, Some(f), None, multiply);
    }
    fn line(&mut self, p: &BezPath, st: LineStyle, c: Rgba, multiply: bool) {
        let k = KStroke {
            paint: rgb::Color::new(c[0], c[1], c[2]).into(),
            width: st.width,
            opacity: opacity(c),
            line_cap: if st.flat { LineCap::Butt } else { LineCap::Round },
            line_join: LineJoin::Round,
            dash: st.dashed.then(|| StrokeDash { array: vec![st.width * 3.0, st.width * 2.6], offset: 0.0 }),
            ..Default::default()
        };
        self.draw(p, None, Some(k), multiply);
    }
    fn text(&mut self, t: &Text) {
        let c = t.color;
        for r in &text::layout(t).runs {
            let face = &FACES[r.face];
            let Some(font) = self
                .sh
                .fonts
                .get(&r.face)
                .cloned()
                .or_else(|| Font::new(face.data.into(), 0).inspect(|f| drop(self.sh.fonts.insert(r.face, f.clone()))))
            else {
                continue;
            };
            let glyphs: Vec<KrillaGlyph> = r
                .glyphs
                .iter()
                .map(|g| {
                    let end = r.glyphs.iter().map(|o| o.cluster).filter(|c| *c > g.cluster).min().unwrap_or(r.text.len());
                    let u = face.upem;
                    KrillaGlyph::new(GlyphId::new(g.id), g.adv / u, g.dx / u, g.dy / u, 0.0, g.cluster..end, None)
                })
                .collect();
            self.s.set_fill(Some(Fill { paint: rgb::Color::new(c[0], c[1], c[2]).into(), opacity: opacity(c), ..Default::default() }));
            self.s.set_stroke(t.bold.then(|| KStroke { paint: rgb::Color::new(c[0], c[1], c[2]).into(), width: t.size * 0.045, ..Default::default() }));
            self.s.draw_glyphs(Point::from_xy(t.pos[0] + r.x, t.pos[1] + r.y), &glyphs, font, &r.text, t.size, false);
        }
    }
    fn picture(&mut self, p: &Picture) {
        let assets = self.assets;
        let img = self
            .sh
            .images
            .entry(p.asset.clone())
            .or_insert_with(|| {
                let data = std::fs::read(assets.path(&p.asset)).ok()?;
                // Photos go in as they are; anything else is re-encoded.
                if data.starts_with(&[0xff, 0xd8])
                    && let Ok(i) = Image::from_jpeg(data.into(), true)
                {
                    return Some(i);
                }
                Image::from_png(render::png(&*assets.image(&p.asset)?).into(), true).ok()
            })
            .clone();
        let Some(img) = img else { return };
        let [x, y, w, h] = p.rect;
        let Some(size) = Size::from_wh(w, h) else { return };
        self.s.push_transform(&Transform::from_rotate_at(p.rot.to_degrees(), x + w / 2.0, y + h / 2.0));
        self.s.push_transform(&Transform::from_translate(x, y));
        self.s.draw_image(img, size);
        self.s.pop();
        self.s.pop();
    }
    fn pdf(&mut self, asset: &str, page: usize, size: [f32; 2]) {
        let assets = self.assets;
        let doc = self
            .sh
            .pdfs
            .entry(asset.into())
            .or_insert_with(|| {
                let data = std::fs::read(assets.path(asset)).ok()?;
                krilla::pdf::Pdf::new(data).ok().map(|p| PdfDocument::new(Arc::new(p)))
            })
            .clone();
        if let (Some(doc), Some(sz)) = (doc, Size::from_wh(size[0], size[1])) {
            self.s.draw_pdf_page(&doc, sz, page);
        }
    }
}

/// Pages must be loaded. `pick` limits the export to some of them.
pub fn pdf(pages: &[Page], pick: &[usize], assets: &Assets, title: &str) -> Result<Vec<u8>, String> {
    use krilla::{destination::XyzDestination, metadata::Metadata, outline::{Outline, OutlineNode}};
    let mut doc = Document::new();
    doc.set_metadata(Metadata::new().title(title.into()).creator("Lekha".into()));
    let mut sh = Shared::default();
    let mut toc = Outline::new();
    let mut has_toc = false;
    for (n, p) in pick.iter().filter_map(|i| pages.get(*i)).enumerate() {
        let Some(ps) = PageSettings::from_wh(p.extent()[0], p.extent()[1]) else { continue };
        if !p.heading.is_empty() {
            has_toc = true;
            toc.push_child(OutlineNode::new(p.heading.clone(), XyzDestination::new(n, Point::from_xy(0.0, 0.0))));
        }
        let mut page = doc.start_page_with(ps);
        let mut s = page.surface();
        let mut sink = PdfSink { s: &mut s, sh: &mut sh, assets };
        let [w, h] = p.extent();
        render::background(&mut sink, &p.bg, [w, h], false, &Rect::new(0.0, 0.0, w, h));
        let dark = render::page_dark(&p.bg, false);
        for it in p.items() {
            render::item(&mut sink, it, 4.0, dark);
        }
        s.finish();
        page.finish();
    }
    if has_toc {
        doc.set_outline(toc);
    }
    doc.finish().map_err(|e| format!("{e:?}"))
}

pub fn images(pages: &[Page], pick: &[usize], assets: &Arc<Assets>, dir: &Path, stem: &str) -> io::Result<usize> {
    let mut n = 0;
    for i in pick {
        let Some(p) = pages.get(*i) else { continue };
        let pm = Scene::of(p, assets).whole((p.extent()[0] * 3.0).min(6000.0));
        crate::store::write_atomic(&dir.join(format!("{stem}-{:03}.png", i + 1)), &render::png(&pm))?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_thai_text_and_embeds_pdf() {
        let dir = std::env::temp_dir().join(format!("lekha-pdf-{:x}", new_id()));
        let assets = Assets::new(dir.clone());
        let mut a = Page::new(A4, Background::Paper { kind: Paper::Cornell, color: [255, 252, 240, 255] });
        let t = Text { pos: [60.0, 80.0], width: 400.0, text: "ผู้ใหญ่บ้าน Hello".into(), font: "Sarabun".into(), size: 20.0, color: [0, 0, 0, 255], bold: true, underline: true, align: 0, fill: None };
        let m = Math { pos: [60.0, 140.0], size: 24.0, color: [0, 0, 120, 255], latex: r"\frac{a}{b}".into() };
        let mut items = vec![Item::new(Kind::Text(t)), Item::new(Kind::Math(m))];
        items.extend(crate::hwr::sample::write("ปั้น", "Mali", 80.0, 300.0, 40.0));
        a.set_items(Arc::new(items));
        a.heading = "บทที่ 1".into();
        let first = pdf(&[a.clone()], &[0], &assets, "ทดสอบ").unwrap();

        // Import our own export and annotate it again.
        if let Ok(p) = std::env::var("LEKHA_KEEP") {
            std::fs::write(p, &first).unwrap();
        }
        let asset = crate::store::add_asset(&dir, &first, "pdf").unwrap();
        let mut b = Page::new(A4, Background::Pdf { asset, page: 0 });
        b.set_items(Arc::new(crate::hwr::sample::write("OK", "Mali", 300.0, 400.0, 40.0)));
        let second = pdf(&[b.clone()], &[0], &assets, "x").unwrap();
        let doc = render::open_pdf(second).unwrap();
        assert_eq!(doc.pages().len(), 1);
        let txt = render::pdf_text(&doc, 0);
        assert!(txt.contains("Hello") && txt.contains("บ้าน"), "{txt:?}");

        // It must also look the same on screen.
        let (x, y) = (Scene::of(&a, &assets).whole(300.0), Scene::of(&b, &assets).whole(300.0));
        let diff = x.data()[..300 * 180].iter().zip(y.data()).filter(|(p, q)| p.g.abs_diff(q.g) > 90).count();
        assert!(diff < 150, "{diff} pixels differ");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
