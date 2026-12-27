//! macOS-style look: system colors for light and dark mode, Inter as the text
//! font (the closest freely licensed match for SF Pro), Phosphor icons, and a
//! handful of controls drawn the way AppKit draws them.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontFamily, FontId, Margin, Rect, Response, RichText,
    Sense, Shadow, Stroke, StrokeKind, TextStyle, Theme, Ui, pos2, vec2,
};
use std::sync::Arc;

pub use egui_phosphor::regular as icon;

const INTER: &[u8] = include_bytes!("../assets/fonts/Inter-Variable.ttf");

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

// ---------------------------------------------------------------------------
// Controls

/// A borderless toolbar button: icon only, rounded highlight on hover.
pub fn tool_button(ui: &mut Ui, glyph: &str, tooltip: &str, enabled: bool) -> Response {
    tool_button_sized(ui, glyph, tooltip, enabled, false)
}

pub fn tool_button_sized(
    ui: &mut Ui,
    glyph: &str,
    tooltip: &str,
    enabled: bool,
    active: bool,
) -> Response {
    let p = palette(ui.ctx());
    let size = vec2(30.0, 26.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let bg = if active {
            p.sidebar_selection
        } else if enabled && resp.is_pointer_button_down_on() {
            blend(p.hover, p.hover)
        } else if enabled && resp.hovered() {
            p.hover
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
        let color = if !enabled {
            p.tertiary
        } else if active {
            p.accent
        } else {
            p.secondary
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            glyph,
            ic(17.0),
            color,
        );
    }
    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    }
}

/// The blue default button of a sheet or alert.
pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let p = palette(ui.ctx());
    let fill = if enabled { p.accent } else { p.accent.gamma_multiply(0.45) };
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).color(Color32::WHITE).font(semibold(13.0)))
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(6))
            .min_size(vec2(76.0, 26.0)),
    )
}

pub fn destructive_button(ui: &mut Ui, text: &str) -> Response {
    let p = palette(ui.ctx());
    ui.add(
        egui::Button::new(RichText::new(text).color(Color32::WHITE).font(semibold(13.0)))
            .fill(p.danger)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(6))
            .min_size(vec2(76.0, 26.0)),
    )
}

pub fn secondary_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(egui::Button::new(text).min_size(vec2(76.0, 26.0)))
}

/// Small grey uppercase-free section title, as in the Finder sidebar.
pub fn section_header(ui: &mut Ui, text: &str) {
    let p = palette(ui.ctx());
    ui.add_space(6.0);
    ui.label(RichText::new(text).font(semibold(11.0)).color(p.tertiary));
    ui.add_space(1.0);
}

/// A row of the sidebar: icon + label, rounded highlight when selected.
pub fn sidebar_item(
    ui: &mut Ui,
    glyph: &str,
    glyph_color: Option<Color32>,
    label: &str,
    selected: bool,
) -> Response {
    let p = palette(ui.ctx());
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if selected {
            p.sidebar_selection
        } else if resp.hovered() {
            p.hover
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
        let icon_pos = pos2(rect.left() + 18.0, rect.center().y);
        ui.painter().text(
            icon_pos,
            egui::Align2::CENTER_CENTER,
            glyph,
            ic(16.0),
            glyph_color.unwrap_or(p.accent),
        );
        let text_rect = Rect::from_min_max(pos2(rect.left() + 34.0, rect.top()), rect.max);
        let galley = ui.painter().layout(
            label.to_string(),
            FontId::proportional(13.0),
            p.text,
            text_rect.width() - 6.0,
        );
        let galley = if galley.rows.len() > 1 {
            // Truncate long names with an ellipsis.
            let mut job = egui::text::LayoutJob::simple_singleline(
                label.to_string(),
                FontId::proportional(13.0),
                p.text,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(text_rect.width() - 6.0);
            ui.ctx().fonts_mut(|f| f.layout_job(job))
        } else {
            galley
        };
        ui.painter().galley(
            pos2(text_rect.left(), rect.center().y - galley.size().y / 2.0),
            galley,
            p.text,
        );
    }
    resp
}

/// Rounded search field with a magnifier and a clear button.
pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    let p = palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(7), p.search);
    ui.painter().text(
        pos2(rect.left() + 13.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        icon::MAGNIFYING_GLASS,
        ic(14.0),
        p.secondary,
    );
    let clear_w = if text.is_empty() { 0.0 } else { 22.0 };
    let edit_rect = Rect::from_min_max(
        pos2(rect.left() + 26.0, rect.top()),
        pos2(rect.right() - 6.0 - clear_w, rect.bottom()),
    );
    // A child Ui inside the rect already allocated: `ui.put` would move the
    // parent's cursor again and, in a right-to-left toolbar, let the next
    // button overlap the field.
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(edit_rect)
            .layout(egui::Layout::centered_and_justified(egui::Direction::TopDown)),
    );
    let resp = child.add(
        egui::TextEdit::singleline(text)
            .hint_text(RichText::new(hint).color(p.tertiary))
            .frame(egui::Frame::NONE)
            .align(egui::Align2::LEFT_CENTER)
            .margin(Margin::symmetric(0, 4)),
    );
    if !text.is_empty() {
        let r = Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), vec2(18.0, 18.0));
        let c = ui.interact(r, resp.id.with("clear"), Sense::click());
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            egui_phosphor::fill::X_CIRCLE,
            icon_fill(14.0),
            if c.hovered() { p.secondary } else { p.tertiary },
        );
        if c.clicked() {
            text.clear();
            let mut r = resp.clone();
            r.mark_changed();
            return r;
        }
    }
    resp
}

/// A text field drawn like an AppKit text field.
pub fn text_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    text_field_ext(ui, text, hint, width, false)
}

pub fn text_field_ext(
    ui: &mut Ui,
    text: &mut String,
    hint: &str,
    width: f32,
    password: bool,
) -> Response {
    let p = palette(ui.ctx());
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(RichText::new(hint).color(p.tertiary))
            .password(password)
            .desired_width(width)
            .margin(Margin::symmetric(8, 5)),
    )
}

/// iOS/macOS style switch.
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let p = palette(ui.ctx());
    let size = vec2(34.0, 20.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let off = if p.dark {
        Color32::from_rgb(72, 72, 76)
    } else {
        Color32::from_rgb(222, 222, 226)
    };
    let bg = lerp_color(off, p.accent, t);
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
    let knob = pos2(x, rect.center().y);
    ui.painter().circle_filled(knob + vec2(0.0, 0.6), 8.6, Color32::from_black_alpha(40));
    ui.painter().circle_filled(knob, 8.0, Color32::WHITE);
    resp
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// A segmented control. Returns true when the value changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let p = palette(ui.ctx());
    let font = FontId::proportional(12.5);
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, l)| {
            ui.ctx().fonts_mut(|f| f.layout_no_wrap(l.to_string(), font.clone(), p.text))
                .size()
                .x
                + 22.0
        })
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + 4.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total, 26.0), Sense::hover());
    let track = if p.dark {
        Color32::from_rgb(52, 52, 55)
    } else {
        Color32::from_rgb(228, 228, 232)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(7), track);
    let mut changed = false;
    let mut x = rect.left() + 2.0;
    for ((v, label), w) in options.iter().zip(widths) {
        let r = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(w, rect.height() - 4.0));
        let id = ui.scope_id().with(("seg", label));
        let resp = ui.interact(r, id, Sense::click());
        let selected = *value == *v;
        if selected {
            ui.painter().rect(
                r,
                CornerRadius::same(5),
                if p.dark { Color32::from_rgb(99, 99, 102) } else { Color32::WHITE },
                Stroke::NONE,
                StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(5), p.hover);
        }
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            if selected { semibold(12.5) } else { font.clone() },
            p.text,
        );
        if resp.clicked() && !selected {
            *value = *v;
            changed = true;
        }
        x += w;
    }
    changed
}

/// Thin rounded progress bar.
pub fn progress(ui: &mut Ui, fraction: f32, width: f32, color: Color32) {
    let p = palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(width, 4.0), Sense::hover());
    let track = if p.dark {
        Color32::from_rgb(60, 60, 64)
    } else {
        Color32::from_rgb(226, 226, 230)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(2), track);
    let mut fill = rect;
    fill.set_width(rect.width() * fraction.clamp(0.0, 1.0));
    if fill.width() > 0.5 {
        ui.painter().rect_filled(fill, CornerRadius::same(2), color);
    }
}

/// Circular progress ring (drawn around the transfers toolbar button).
pub fn ring(painter: &egui::Painter, center: egui::Pos2, radius: f32, fraction: f32, color: Color32, track: Color32) {
    painter.circle_stroke(center, radius, Stroke::new(2.0, track));
    let n = 48;
    let end = (fraction.clamp(0.0, 1.0) * n as f32).round() as usize;
    if end < 1 {
        return;
    }
    let pts: Vec<egui::Pos2> = (0..=end)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + i as f32 / n as f32 * std::f32::consts::TAU;
            center + radius * vec2(a.cos(), a.sin())
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(2.0, color)));
}

/// Frame for sheets (modal dialogs that drop from the toolbar).
pub fn sheet_frame(ctx: &egui::Context) -> egui::Frame {
    let p = palette(ctx);
    egui::Frame::NONE
        .fill(p.sheet)
        .corner_radius(CornerRadius::same(12))
        .stroke(Stroke::new(1.0, p.separator))
        .inner_margin(Margin::same(20))
        .shadow(ctx.global_style().visuals.window_shadow)
}

/// The row of buttons at the bottom of a sheet, laid out from the right. Its
/// height is fixed: a plain `with_layout` fills whatever height the sheet had
/// in the last frame, which kept a sheet big after its content shrank.
pub fn sheet_footer<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let size = vec2(ui.available_width(), 26.0);
    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), add).inner
}

/// Large symbol used in alerts and empty states.
pub fn big_icon(ui: &mut Ui, glyph: &str, size: f32, color: Color32) {
    ui.label(RichText::new(glyph).font(ic(size)).color(color));
}

/// Right-aligned form label of a fixed width, followed by the control.
pub fn form_row(ui: &mut Ui, label: &str, label_width: f32, add: impl FnOnce(&mut Ui)) {
    let p = palette(ui.ctx());
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(label_width, 26.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.label(RichText::new(label).color(p.text));
            },
        );
        add(ui);
    });
}

pub fn separator(ui: &mut Ui) {
    let p = palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, p.separator));
}

pub fn file_glyph(name: &str) -> (&'static str, Option<Color32>) {
    let ext = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "heic" | "tiff" => {
            (icon::FILE_IMAGE, Some(Color32::from_rgb(52, 170, 220)))
        }
        "mp4" | "mkv" | "mov" | "webm" | "avi" => (icon::FILE_VIDEO, Some(Color32::from_rgb(175, 82, 222))),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => {
            (icon::FILE_AUDIO, Some(Color32::from_rgb(255, 45, 85)))
        }
        "zip" | "gz" | "tar" | "7z" | "rar" | "zst" | "bz2" | "xz" | "tgz" => {
            (icon::FILE_ZIP, Some(Color32::from_rgb(162, 132, 94)))
        }
        "pdf" => (icon::FILE_PDF, Some(Color32::from_rgb(255, 59, 48))),
        "rs" | "js" | "ts" | "tsx" | "jsx" | "py" | "go" | "java" | "c" | "cpp" | "h" | "cs" | "rb"
        | "php" | "sh" | "html" | "css" | "sql" | "wasm" => (icon::FILE_CODE, None),
        "txt" | "md" | "log" | "csv" | "json" | "xml" | "yml" | "yaml" | "toml" | "ini" => {
            (icon::FILE_TEXT, None)
        }
        _ => (icon::FILE, None),
    }
}

pub fn kind_label(name: &str, is_dir: bool) -> String {
    if is_dir {
        return "Pasta".into();
    }
    let ext = match name.rsplit_once('.') {
        Some((_, e)) if !e.is_empty() && e.len() <= 8 => e.to_ascii_lowercase(),
        _ => return "Documento".into(),
    };
    let known = match ext.as_str() {
        "png" => "Imagem PNG",
        "jpg" | "jpeg" => "Imagem JPEG",
        "gif" => "Imagem GIF",
        "webp" => "Imagem WebP",
        "svg" => "Imagem SVG",
        "pdf" => "Documento PDF",
        "txt" => "Texto simples",
        "md" => "Markdown",
        "json" => "JSON",
        "csv" => "CSV",
        "html" | "htm" => "Página HTML",
        "zip" => "Arquivo ZIP",
        "gz" | "tgz" => "Arquivo gzip",
        "mp4" => "Vídeo MPEG-4",
        "mov" => "Vídeo QuickTime",
        "mp3" => "Áudio MP3",
        "wav" => "Áudio WAV",
        _ => "",
    };
    if known.is_empty() {
        format!("Documento {}", ext.to_uppercase())
    } else {
        known.into()
    }
}


/// A segmented control of icons, like the view switcher in Finder's toolbar.
pub fn icon_segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str, &str)]) -> bool {
    let p = palette(ui.ctx());
    let seg = vec2(30.0, 22.0);
    let (rect, _) = ui.allocate_exact_size(vec2(seg.x * options.len() as f32 + 4.0, seg.y + 4.0), Sense::hover());
    let track = if p.dark { Color32::from_rgb(52, 52, 55) } else { Color32::from_rgb(228, 228, 232) };
    ui.painter().rect_filled(rect, CornerRadius::same(7), track);
    let mut changed = false;
    for (i, (v, glyph, tip)) in options.iter().enumerate() {
        let r = Rect::from_min_size(pos2(rect.left() + 2.0 + i as f32 * seg.x, rect.top() + 2.0), seg);
        let resp = ui.interact(r, ui.scope_id().with(("iseg", i)), Sense::click()).on_hover_text(*tip);
        let selected = *value == *v;
        if selected {
            ui.painter().rect_filled(r, CornerRadius::same(5), if p.dark { Color32::from_rgb(99, 99, 102) } else { Color32::WHITE });
        } else if resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(5), p.hover);
        }
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            *glyph,
            ic(15.0),
            if selected { p.text } else { p.secondary },
        );
        if resp.clicked() && !selected {
            *value = *v;
            changed = true;
        }
    }
    changed
}
