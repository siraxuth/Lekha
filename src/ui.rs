//! Look and feel: colours, fonts, icons and a few small widgets.

use crate::{icons as ic, sys::{Config, Look}, text};
use eframe::egui::{self, *};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub desk: Color32,
    pub bar: Color32,
    pub card: Color32,
    pub line: Color32,
    pub ink: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub soft: Color32,
    pub warm: Color32,
    pub danger: Color32,
}

impl Theme {
    pub fn new(dark: bool) -> Self {
        let c = Color32::from_rgb;
        if dark {
            Self {
                dark,
                desk: c(24, 28, 30),
                bar: c(33, 38, 41),
                card: c(42, 48, 52),
                line: c(58, 66, 70),
                ink: c(232, 237, 238),
                dim: c(153, 165, 169),
                accent: c(94, 196, 184),
                soft: c(38, 66, 66),
                warm: c(243, 163, 60),
                danger: c(240, 112, 104),
            }
        } else {
            Self {
                dark,
                desk: c(227, 232, 233),
                bar: c(250, 251, 251),
                card: c(255, 255, 255),
                line: c(211, 218, 220),
                ink: c(26, 36, 40),
                dim: c(98, 112, 117),
                accent: c(28, 111, 105),
                soft: c(213, 233, 230),
                warm: c(214, 126, 22),
                danger: c(190, 48, 44),
            }
        }
    }
}

pub fn theme(ctx: &Context) -> Theme {
    Theme::new(ctx.global_style().visuals.dark_mode)
}

pub const COVERS: [[u8; 3]; 8] =
    [[28, 111, 105], [38, 78, 140], [176, 58, 60], [224, 148, 44], [104, 74, 150], [54, 62, 70], [196, 104, 134], [96, 132, 72]];

pub fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    let mut add = |n: &str, d: &'static [u8]| {
        f.font_data.insert(n.into(), Arc::new(FontData::from_static(d)));
    };
    add("ui", include_bytes!("../assets/fonts/IBMPlexSansThai-Regular.ttf"));
    add("ui-bold", include_bytes!("../assets/fonts/IBMPlexSansThai-SemiBold.ttf"));
    add("icons", include_bytes!("../assets/fonts/icons.ttf"));
    for t in &text::FACES[..text::TEXT_FONTS] {
        f.font_data.insert(t.name.into(), Arc::new(FontData::from_static(t.data)));
        let mut v = vec![t.name.to_string(), "ui".into()];
        v.extend(f.families[&FontFamily::Proportional].iter().cloned());
        f.families.insert(FontFamily::Name(t.name.into()), v);
    }
    let base = f.families[&FontFamily::Proportional].clone();
    let with = |first: &[&str]| first.iter().map(|s| s.to_string()).chain(base.iter().cloned()).collect::<Vec<_>>();
    f.families.insert(FontFamily::Name("bold".into()), with(&["ui-bold", "icons"]));
    f.families.insert(FontFamily::Name("line".into()), with(&["icons", "ui"]));
    f.families.insert(FontFamily::Proportional, with(&["ui", "icons"]));
    f
}

pub fn apply(ctx: &Context, cfg: &Config) {
    let system_dark = ctx.input(|i| i.raw.system_theme) == Some(egui::Theme::Dark);
    let dark = match cfg.look {
        Look::Light => false,
        Look::Dark => true,
        Look::Auto => system_dark,
    };
    let t = Theme::new(dark);
    ctx.set_theme(if dark { ThemePreference::Dark } else { ThemePreference::Light });
    ctx.set_zoom_factor(cfg.ui_scale.clamp(0.7, 2.0));
    ctx.all_styles_mut(|s| {
        use FontFamily::Proportional as P;
        s.text_styles = [
            (TextStyle::Small, FontId::new(12.5, P)),
            (TextStyle::Body, FontId::new(15.0, P)),
            (TextStyle::Button, FontId::new(15.0, P)),
            (TextStyle::Heading, FontId::new(22.0, FontFamily::Name("bold".into()))),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 34.0;
        s.spacing.icon_width = 20.0;
        s.spacing.menu_margin = Margin::same(8);
        s.spacing.window_margin = Margin::same(18);
        s.interaction.tooltip_delay = 0.4;
        let v = &mut s.visuals;
        *v = if dark { Visuals::dark() } else { Visuals::light() };
        v.panel_fill = t.bar;
        v.window_fill = t.card;
        v.window_stroke = Stroke::new(1.0, t.line);
        v.window_corner_radius = 12.into();
        v.menu_corner_radius = 10.into();
        v.extreme_bg_color = if dark { t.desk } else { Color32::from_rgb(243, 245, 245) };
        v.faint_bg_color = v.extreme_bg_color;
        v.hyperlink_color = t.accent;
        v.selection.bg_fill = t.soft;
        v.selection.stroke = Stroke::new(1.5, t.accent);
        v.override_text_color = Some(t.ink);
        v.weak_text_color = Some(t.dim);
        let sh = Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(if dark { 110 } else { 34 }) };
        v.window_shadow = sh;
        v.popup_shadow = sh;
        let w = &mut v.widgets;
        for (x, bg, st) in [
            (&mut w.noninteractive, t.card, t.line),
            (&mut w.inactive, if dark { t.line } else { Color32::from_rgb(236, 240, 240) }, Color32::TRANSPARENT),
            (&mut w.hovered, t.soft, Color32::TRANSPARENT),
            (&mut w.active, t.soft, t.accent),
            (&mut w.open, t.card, Color32::TRANSPARENT),
        ] {
            x.corner_radius = 8.into();
            x.bg_fill = bg;
            x.weak_bg_fill = bg;
            x.bg_stroke = Stroke::new(1.0, st);
            x.fg_stroke = Stroke::new(1.2, t.ink);
            x.expansion = 0.0;
        }
        // Empty check boxes and slider rails must stand out from the page.
        w.inactive.bg_fill = if dark { Color32::from_rgb(88, 99, 104) } else { Color32::from_rgb(200, 209, 211) };
    });
}

pub fn bold(s: impl Into<String>) -> RichText {
    RichText::new(s).family(FontFamily::Name("bold".into()))
}

/// Dialog in the middle of the window, with room to breathe.
pub fn modal(ctx: &Context, name: &str) -> Modal {
    Modal::new(Id::unique(("modal", name))).frame(Frame::popup(&ctx.global_style()).inner_margin(22).corner_radius(14))
}

pub fn icon(i: &str, size: f32) -> RichText {
    RichText::new(i).size(size)
}

/// Square icon button; tinted ground when active.
pub fn tool(ui: &mut Ui, glyph: &str, active: bool, tip: &str) -> Response {
    tool_sized(ui, glyph, active, tip, 42.0)
}

pub fn tool_sized(ui: &mut Ui, glyph: &str, active: bool, tip: &str, size: f32) -> Response {
    let t = theme(ui.ctx());
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let bg = if active { t.soft } else if resp.hovered() { t.accent.gamma_multiply(0.10) } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(r.shrink(1.0), 9.0, bg);
    if resp.has_focus() {
        ui.painter().rect_stroke(r.shrink(1.0), 9.0, Stroke::new(1.5, t.accent), StrokeKind::Inside);
    }
    let fam = FontFamily::Name("line".into());
    let c = if !ui.is_enabled() { t.dim.gamma_multiply(0.45) } else if active { t.accent } else { t.ink };
    ui.painter().text(r.center(), Align2::CENTER_CENTER, glyph, FontId::new(size * if glyph.is_ascii() || glyph == "ก" { 0.43 } else { 0.52 }, fam), c);
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, active, tip));
    resp.on_hover_text(tip)
}

/// A colour in the tool bar.
pub fn dot(ui: &mut Ui, c: [u8; 4], active: bool) -> Response {
    let t = theme(ui.ctx());
    let (r, resp) = ui.allocate_exact_size(vec2(29.0, 40.0), Sense::click());
    let p = ui.painter();
    if active {
        p.circle_stroke(r.center(), 13.0, Stroke::new(2.2, t.accent));
    }
    p.circle(r.center(), if active { 9.0 } else if resp.hovered() { 11.0 } else { 10.0 }, Color32::from_rgb(c[0], c[1], c[2]), Stroke::new(1.0, t.line));
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, active, format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])));
    resp
}

pub fn swatch(ui: &mut Ui, c: [u8; 4], active: bool) -> Response {
    let t = theme(ui.ctx());
    let (r, resp) = ui.allocate_exact_size(vec2(34.0, 42.0), Sense::click());
    let col = Color32::from_rgb(c[0], c[1], c[2]);
    let p = ui.painter();
    if active {
        p.circle_stroke(r.center(), 15.0, Stroke::new(2.4, t.accent));
    }
    p.circle(r.center(), if active { 11.0 } else { 12.0 }, col, Stroke::new(1.0, t.line));
    resp
}

pub fn primary(ui: &mut Ui, label: impl Into<String>) -> Response {
    let t = theme(ui.ctx());
    let fg = if t.dark { Color32::from_rgb(12, 34, 33) } else { Color32::WHITE };
    ui.add(Button::new(RichText::new(label).color(fg)).fill(t.accent).min_size(vec2(0.0, 40.0)))
}

pub fn sep(ui: &mut Ui) {
    let t = theme(ui.ctx());
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 42.0), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range().shrink(8.0), Stroke::new(1.0, t.line));
}

/// Menu entry with an icon.
pub fn entry(ui: &mut Ui, glyph: &str, label: &str) -> bool {
    let r = ui.add(Button::new(format!("{glyph}   {label}")).frame_when_inactive(false).min_size(vec2(220.0, 40.0)));
    if r.clicked() {
        ui.close();
    }
    r.clicked()
}

/// A notebook cover, drawn rather than stored.
pub fn cover(p: &Painter, r: Rect, n: u8, thumb: Option<TextureId>) {
    let c = COVERS[n as usize % COVERS.len()];
    let base = Color32::from_rgb(c[0], c[1], c[2]);
    let soft = Shadow { offset: [0, 3], blur: 10, spread: 0, color: Color32::from_black_alpha(46) };
    p.add(soft.as_shape(r, 7.0));
    if let Some(t) = thumb {
        // Bright pages are easier on the eye a little dimmed in the dark theme.
        let tint = if theme(p.ctx()).dark { Color32::from_gray(205) } else { Color32::WHITE };
        p.rect_filled(r, 7.0, tint);
        let inner = Rect::from_min_max(r.min + vec2(9.0, 0.0), r.max);
        p.add(epaint::RectShape::filled(inner, CornerRadius { nw: 0, sw: 0, ne: 7, se: 7 }, tint).with_texture(t, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
        p.rect_filled(Rect::from_min_size(r.min, vec2(9.0, r.height())), CornerRadius { nw: 7, sw: 7, ne: 0, se: 0 }, base);
    } else {
        p.rect_filled(r, 7.0, base);
        p.rect_filled(Rect::from_min_size(r.min, vec2(9.0, r.height())), CornerRadius { nw: 7, sw: 7, ne: 0, se: 0 }, base.gamma_multiply(0.7));
        let l = Rect::from_min_size(r.min + vec2(r.width() * 0.24, r.height() * 0.2), vec2(r.width() * 0.6, r.height() * 0.17));
        p.rect_filled(l, 3.0, Color32::from_white_alpha(225));
    }
    p.rect_stroke(r, 7.0, Stroke::new(1.0, Color32::from_black_alpha(28)), StrokeKind::Inside);
}

pub fn folder(p: &Painter, r: Rect, t: &Theme) {
    let c = if t.dark { Color32::from_rgb(74, 128, 124) } else { Color32::from_rgb(122, 178, 172) };
    let tab = Rect::from_min_size(r.min, vec2(r.width() * 0.42, r.height() * 0.3));
    p.rect_filled(tab, 8.0, c.gamma_multiply(0.82));
    let body = Rect::from_min_max(r.min + vec2(0.0, r.height() * 0.13), r.max);
    p.rect_filled(body, 9.0, c);
    p.hline(body.x_range().shrink(10.0), body.top() + 10.0, Stroke::new(1.5, Color32::from_white_alpha(70)));
}

pub fn empty(ui: &mut Ui, glyph: &str, title: &str, hint: &str) {
    let t = theme(ui.ctx());
    ui.add_space(ui.available_height() * 0.26);
    ui.vertical_centered(|ui| {
        ui.label(icon(glyph, 46.0).color(t.dim));
        ui.add_space(4.0);
        ui.label(bold(title).size(18.0));
        ui.label(RichText::new(hint).color(t.dim));
    });
}

pub const PAPER_COLORS: [[u8; 4]; 5] = [[255, 255, 255, 255], [255, 250, 232, 255], [232, 243, 238, 255], [44, 50, 54, 255], [20, 22, 25, 255]];

pub fn checkmark(ui: &mut Ui, on: bool, label: &str) -> bool {
    let r = ui.add(Button::new(format!("{}   {label}", if on { ic::CHECK } else { "     " })).frame_when_inactive(false).min_size(vec2(220.0, 40.0)));
    r.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_a_picture() {
        use skrifa::MetadataProvider;
        let f = skrifa::FontRef::new(include_bytes!("../assets/fonts/icons.ttf")).unwrap();
        for i in ic::ALL {
            let c = i.chars().next().unwrap();
            assert!(f.charmap().map(c).is_some_and(|g| g.to_u32() != 0), "{c:?}");
        }
    }
}
