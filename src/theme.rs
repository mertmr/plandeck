//! Design tokens: colours for the light and dark themes, phase colours, and the egui
//! visuals built from them. Everything that draws asks `th()` for its colours, so the
//! whole window follows the current theme.

use egui::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Theme {
    pub dark: bool,
    /// Window background behind cards and panels.
    pub bg: Color32,
    /// Cards, tables, the main working surfaces.
    pub surface: Color32,
    /// The sidebar.
    pub sidebar: Color32,
    /// Menus, pop-ups and floating cards.
    pub raised: Color32,
    /// A slightly tinted surface (table headers, summary rows).
    pub sunken: Color32,
    pub ink: Color32,
    pub ink2: Color32,
    pub ink3: Color32,
    pub line: Color32,
    pub line_strong: Color32,
    pub hover: Color32,
    pub chip: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub accent_ink: Color32,
    pub on_accent: Color32,
    pub success: Color32,
    pub success_soft: Color32,
    pub warn: Color32,
    pub warn_soft: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    pub weekend: Color32,
    pub summary: Color32,
    pub baseline: Color32,
    pub link: Color32,
    pub manual: Color32,
    pub shadow: Color32,
    pub phases: [Color32; 8],
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const LIGHT: Theme = Theme {
    dark: false,
    bg: rgb(244, 245, 248),
    surface: rgb(255, 255, 255),
    sidebar: rgb(249, 250, 251),
    raised: rgb(255, 255, 255),
    sunken: rgb(248, 249, 251),
    ink: rgb(24, 28, 37),
    ink2: rgb(87, 94, 109),
    ink3: rgb(146, 153, 168),
    line: rgb(233, 235, 240),
    line_strong: rgb(214, 218, 226),
    hover: rgb(243, 244, 248),
    chip: rgb(237, 239, 243),
    accent: rgb(84, 80, 232),
    accent_hover: rgb(67, 62, 212),
    accent_soft: rgb(238, 238, 254),
    accent_ink: rgb(62, 56, 196),
    on_accent: rgb(255, 255, 255),
    success: rgb(22, 155, 98),
    success_soft: rgb(225, 245, 235),
    warn: rgb(196, 128, 0),
    warn_soft: rgb(255, 243, 214),
    danger: rgb(226, 62, 72),
    danger_soft: rgb(253, 231, 232),
    weekend: rgb(248, 249, 251),
    summary: rgb(46, 52, 66),
    baseline: rgb(196, 201, 211),
    link: rgb(150, 157, 173),
    manual: rgb(13, 166, 150),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 22),
    phases: [
        rgb(99, 91, 255),
        rgb(14, 165, 175),
        rgb(236, 128, 36),
        rgb(219, 68, 140),
        rgb(37, 140, 235),
        rgb(139, 82, 230),
        rgb(28, 163, 96),
        rgb(214, 160, 20),
    ],
};

pub const DARK: Theme = Theme {
    dark: true,
    bg: rgb(13, 15, 19),
    surface: rgb(21, 23, 29),
    sidebar: rgb(17, 19, 24),
    raised: rgb(29, 32, 40),
    sunken: rgb(25, 28, 35),
    ink: rgb(232, 234, 239),
    ink2: rgb(164, 170, 184),
    ink3: rgb(108, 115, 130),
    line: rgb(38, 42, 51),
    line_strong: rgb(54, 59, 71),
    hover: rgb(31, 35, 43),
    chip: rgb(39, 43, 53),
    accent: rgb(124, 120, 255),
    accent_hover: rgb(144, 141, 255),
    accent_soft: rgb(37, 36, 74),
    accent_ink: rgb(184, 182, 255),
    on_accent: rgb(255, 255, 255),
    success: rgb(52, 208, 134),
    success_soft: rgb(18, 48, 34),
    warn: rgb(244, 184, 64),
    warn_soft: rgb(58, 46, 16),
    danger: rgb(255, 99, 105),
    danger_soft: rgb(62, 24, 28),
    weekend: rgb(18, 20, 25),
    summary: rgb(205, 210, 220),
    baseline: rgb(74, 80, 94),
    link: rgb(98, 105, 122),
    manual: rgb(45, 200, 182),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 90),
    phases: [
        rgb(128, 122, 255),
        rgb(34, 190, 200),
        rgb(245, 150, 66),
        rgb(236, 92, 160),
        rgb(70, 165, 250),
        rgb(160, 110, 245),
        rgb(52, 196, 124),
        rgb(232, 182, 48),
    ],
};

static IS_DARK: AtomicBool = AtomicBool::new(false);

/// The current theme.
pub fn th() -> &'static Theme {
    if IS_DARK.load(Ordering::Relaxed) {
        &DARK
    } else {
        &LIGHT
    }
}

pub fn is_dark() -> bool {
    IS_DARK.load(Ordering::Relaxed)
}

/// Blend `a` toward `b` by `t` (0 = a, 1 = b).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// A darker (light theme) or lighter (dark theme) shade of `c`, for progress fills and borders.
pub fn deepen(c: Color32) -> Color32 {
    if is_dark() {
        mix(c, Color32::WHITE, 0.28)
    } else {
        mix(c, Color32::BLACK, 0.28)
    }
}

pub fn phase(k: usize) -> Color32 {
    let p = &th().phases;
    p[k % p.len()]
}

/// Theme choice kept in the settings.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::System => "Match system",
            ThemeMode::Light => "Light",
            ThemeMode::Dark => "Dark",
        }
    }
}

/// Switch to the light or dark theme and restyle the egui widgets (dialogs, text boxes).
pub fn apply(ctx: &Context, dark: bool) {
    IS_DARK.store(dark, Ordering::Relaxed);
    let t = th();
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = t.surface;
    v.window_fill = t.raised;
    v.window_stroke = Stroke::new(1.0, t.line);
    v.window_corner_radius = CornerRadius::same(14);
    v.window_shadow = epaint::Shadow { offset: [0, 12], blur: 40, spread: 0, color: Color32::from_black_alpha(if dark { 140 } else { 40 }) };
    v.popup_shadow = epaint::Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(if dark { 120 } else { 30 }) };
    v.menu_corner_radius = CornerRadius::same(10);
    v.extreme_bg_color = if dark { rgb(15, 17, 22) } else { t.surface };
    // Text boxes: a field colour a step away from the card they sit on, so they read as
    // wells in both themes.
    v.text_edit_bg_color = Some(if dark { rgb(20, 22, 28) } else { t.surface });
    v.handle_shape = style::HandleShape::Circle;
    v.slider_trailing_fill = true;
    v.faint_bg_color = t.sunken;
    v.code_bg_color = t.chip;
    v.hyperlink_color = t.accent;
    v.override_text_color = Some(t.ink);
    v.selection.bg_fill = if dark { mix(t.accent, t.surface, 0.55) } else { mix(t.accent, Color32::WHITE, 0.72) };
    v.selection.stroke = Stroke::new(1.5, t.accent);
    v.text_cursor.stroke = Stroke::new(2.0, t.accent);
    let r = CornerRadius::same(7);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = t.surface;
    w.noninteractive.weak_bg_fill = t.surface;
    w.noninteractive.bg_stroke = Stroke::new(1.0, t.line);
    w.noninteractive.fg_stroke = Stroke::new(1.0, t.ink2);
    w.noninteractive.corner_radius = r;
    w.inactive.bg_fill = t.chip;
    w.inactive.weak_bg_fill = t.chip;
    w.inactive.bg_stroke = Stroke::new(1.0, t.line_strong);
    w.inactive.fg_stroke = Stroke::new(1.0, t.ink);
    w.inactive.corner_radius = r;
    w.hovered.bg_fill = t.hover;
    w.hovered.weak_bg_fill = mix(t.chip, t.ink3, 0.18);
    w.hovered.bg_stroke = Stroke::new(1.0, mix(t.line_strong, t.ink3, 0.55));
    w.hovered.fg_stroke = Stroke::new(1.0, t.ink);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;
    w.active.bg_fill = t.accent_soft;
    w.active.weak_bg_fill = t.accent_soft;
    w.active.bg_stroke = Stroke::new(1.0, t.accent);
    w.active.fg_stroke = Stroke::new(1.5, t.accent_ink);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;
    w.open = w.active;
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.window_margin = Margin::same(22);
        s.spacing.menu_margin = Margin::same(6);
        s.spacing.icon_width = 16.0;
        s.spacing.icon_width_inner = 9.0;
        s.spacing.icon_spacing = 8.0;
        s.spacing.slider_rail_height = 5.0;
        s.spacing.combo_height = 320.0;
        s.interaction.tooltip_delay = 0.35;
        s.text_styles.insert(TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(12.0));
        s.text_styles.insert(TextStyle::Heading, FontId::new(20.0, FontFamily::Name("display".into())));
    });
}
