//! macOS-style look: system colors for light and dark mode, Inter as the text
//! font (the closest freely licensed match for SF Pro) and Phosphor icons.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Theme, vec2,
};
use std::sync::Arc;

pub use egui_phosphor::regular as icon;

const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Variable.ttf");

pub const SEMIBOLD: &str = "semibold";
pub const BOLD: &str = "bold";
pub const ICON_FILL: &str = "icons-fill";
pub const ICONS: &str = "icons";

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub accent: Color32,
    pub content: Color32,
    pub sidebar: Color32,
    pub toolbar: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub tertiary: Color32,
    pub separator: Color32,
    pub row_alt: Color32,
    pub hover: Color32,
    pub selection: Color32,
    pub sidebar_selection: Color32,
    pub control: Color32,
    pub control_border: Color32,
    pub field: Color32,
    pub search: Color32,
    pub danger: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub folder: Color32,
    pub sheet: Color32,
}

impl Palette {
    pub const LIGHT: Palette = Palette {
        dark: false,
        accent: Color32::from_rgb(0, 122, 255),
        content: Color32::from_rgb(255, 255, 255),
        sidebar: Color32::from_rgb(240, 240, 243),
        toolbar: Color32::from_rgb(246, 246, 248),
        text: Color32::from_rgb(29, 29, 31),
        secondary: Color32::from_rgb(110, 110, 115),
        tertiary: Color32::from_rgb(161, 161, 166),
        separator: Color32::from_rgb(226, 226, 230),
        row_alt: Color32::from_rgb(245, 245, 247),
        hover: Color32::from_black_alpha(12),
        selection: Color32::from_rgb(0, 99, 225),
        sidebar_selection: Color32::from_black_alpha(22),
        control: Color32::from_rgb(255, 255, 255),
        control_border: Color32::from_rgb(208, 208, 214),
        field: Color32::from_rgb(255, 255, 255),
        search: Color32::from_black_alpha(14),
        danger: Color32::from_rgb(255, 59, 48),
        success: Color32::from_rgb(52, 199, 89),
        warning: Color32::from_rgb(255, 149, 0),
        folder: Color32::from_rgb(64, 160, 245),
        sheet: Color32::from_rgb(246, 246, 248),
    };

    pub const DARK: Palette = Palette {
        dark: true,
        accent: Color32::from_rgb(10, 132, 255),
        content: Color32::from_rgb(30, 30, 30),
        sidebar: Color32::from_rgb(38, 38, 40),
        toolbar: Color32::from_rgb(44, 44, 46),
        text: Color32::from_rgb(245, 245, 247),
        secondary: Color32::from_rgb(152, 152, 157),
        tertiary: Color32::from_rgb(99, 99, 102),
        separator: Color32::from_rgb(58, 58, 60),
        row_alt: Color32::from_rgb(36, 36, 38),
        hover: Color32::from_rgba_premultiplied(16, 16, 16, 16),
        selection: Color32::from_rgb(0, 88, 208),
        sidebar_selection: Color32::from_rgba_premultiplied(28, 28, 28, 28),
        control: Color32::from_rgb(64, 64, 67),
        control_border: Color32::from_rgb(80, 80, 84),
        field: Color32::from_rgb(40, 40, 42),
        search: Color32::from_rgba_premultiplied(20, 20, 20, 20),
        danger: Color32::from_rgb(255, 69, 58),
        success: Color32::from_rgb(48, 209, 88),
        warning: Color32::from_rgb(255, 159, 10),
        folder: Color32::from_rgb(78, 170, 248),
        sheet: Color32::from_rgb(44, 44, 46),
    };
}

pub fn palette(ctx: &egui::Context) -> Palette {
    if ctx.global_style().visuals.dark_mode {
        Palette::DARK
    } else {
        Palette::LIGHT
    }
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD.into()))
}

/// Font for Phosphor icons. Icons must use this family: Inter has its own
/// glyphs in the same private-use codepoints.
pub fn ic(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(ICONS.into()))
}

pub fn icon_fill(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(ICON_FILL.into()))
}

fn inter(weight: f32) -> FontData {
    FontData::from_static(INTER).tweak(egui::FontTweak {
        coords: egui::epaint::text::VariationCoords::new([("wght", weight)]),
        ..Default::default()
    })
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("inter".into(), Arc::new(inter(420.0)));
    fonts.font_data.insert("inter-semibold".into(), Arc::new(inter(590.0)));
    fonts.font_data.insert("inter-bold".into(), Arc::new(inter(700.0)));

    // Inter first, egui's own fonts (emoji, symbols) stay as fallbacks.
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    fonts
        .families
        .get_mut(&FontFamily::Proportional)
        .unwrap()
        .insert(0, "inter".into());
    for (family, font) in [(SEMIBOLD, "inter-semibold"), (BOLD, "inter-bold")] {
        let mut list = vec![font.to_string()];
        list.extend(fallbacks.iter().cloned());
        fonts.families.insert(FontFamily::Name(family.into()), list);
    }
    fonts.font_data.insert(
        "phosphor".into(),
        Arc::new(egui_phosphor::Variant::Regular.font_data()),
    );
    fonts.font_data.insert(
        "phosphor-fill".into(),
        Arc::new(egui_phosphor::Variant::Fill.font_data()),
    );
    fonts.families.insert(FontFamily::Name(ICONS.into()), vec!["phosphor".into()]);
    fonts.families.insert(FontFamily::Name(ICON_FILL.into()), vec!["phosphor-fill".into()]);
    ctx.set_fonts(fonts);

    for (theme, p) in [(Theme::Light, Palette::LIGHT), (Theme::Dark, Palette::DARK)] {
        ctx.set_style_of(theme, style_for(theme, &p));
    }
    ctx.set_theme(egui::ThemePreference::System);
}

fn style_for(theme: Theme, p: &Palette) -> egui::Style {
    let mut style = egui::Style {
        visuals: theme.default_visuals(),
        ..Default::default()
    };
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(11.0)),
        (TextStyle::Body, FontId::proportional(13.0)),
        (TextStyle::Button, FontId::proportional(13.0)),
        (TextStyle::Heading, semibold(15.0)),
        (TextStyle::Monospace, FontId::monospace(12.0)),
    ]
    .into();

    let s = &mut style.spacing;
    s.item_spacing = vec2(8.0, 6.0);
    s.button_padding = vec2(10.0, 4.0);
    s.interact_size = vec2(24.0, 24.0);
    s.window_margin = Margin::same(16);
    s.menu_margin = Margin::same(5);
    s.icon_width = 14.0;
    s.icon_width_inner = 8.0;
    s.combo_height = 300.0;
    s.scroll = egui::style::ScrollStyle::floating();
    s.scroll.bar_width = 7.0;

    style.interaction.selectable_labels = false;
    style.interaction.tooltip_delay = 0.6;

    let v = &mut style.visuals;
    v.override_text_color = None;
    v.panel_fill = p.content;
    v.window_fill = p.sheet;
    v.extreme_bg_color = p.field;
    v.text_edit_bg_color = Some(p.field);
    v.faint_bg_color = p.row_alt;
    v.hyperlink_color = p.accent;
    v.error_fg_color = p.danger;
    v.warn_fg_color = p.warning;
    v.selection.bg_fill = p.accent.gamma_multiply(if p.dark { 0.55 } else { 0.28 });
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_stroke = Stroke::new(1.0, p.separator);
    v.window_shadow = Shadow {
        offset: [0, 12],
        blur: 36,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 140 } else { 55 }),
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 120 } else { 40 }),
    };
    v.button_frame = true;
    v.collapsing_header_frame = false;
    v.indent_has_left_vline = false;
    v.interact_cursor = None;

    let radius = CornerRadius::same(6);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.content;
    w.noninteractive.weak_bg_fill = p.content;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.separator);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = radius;

    w.inactive.bg_fill = p.control;
    w.inactive.weak_bg_fill = p.control;
    w.inactive.bg_stroke = Stroke::new(1.0, p.control_border);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.corner_radius = radius;
    w.inactive.expansion = 0.0;

    w.hovered.bg_fill = p.control;
    w.hovered.weak_bg_fill = blend(p.control, p.hover);
    w.hovered.bg_stroke = Stroke::new(1.0, p.control_border);
    w.hovered.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.corner_radius = radius;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = blend(p.control, p.hover);
    w.active.weak_bg_fill = blend(blend(p.control, p.hover), p.hover);
    w.active.bg_stroke = Stroke::new(1.0, p.control_border);
    w.active.fg_stroke = Stroke::new(1.0, p.text);
    w.active.corner_radius = radius;
    w.active.expansion = 0.0;

    w.open = w.active;
    style
}

/// `top` drawn over `base`.
pub fn blend(base: Color32, top: Color32) -> Color32 {
    let a = top.a() as f32 / 255.0;
    if a <= 0.0 {
        return base;
    }
    // `top` is premultiplied.
    let mix = |b: u8, t: u8| ((b as f32) * (1.0 - a) + t as f32).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(mix(base.r(), top.r()), mix(base.g(), top.g()), mix(base.b(), top.b()))
}


pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}
