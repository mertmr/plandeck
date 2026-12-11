//! Design tokens: colours for the light and dark themes, phase colours, and the egui
//! visuals built from them. Everything that draws asks `th()` for its colours, so the
//! whole window follows the current theme.

use egui::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Theme {
    pub dark: bool,
    pub bg: Color32, pub surface: Color32, pub sidebar: Color32, pub raised: Color32, pub sunken: Color32,
    pub ink: Color32, pub ink2: Color32, pub ink3: Color32,
    pub line: Color32, pub line_strong: Color32, pub hover: Color32, pub chip: Color32,
    pub accent: Color32, pub accent_hover: Color32, pub accent_soft: Color32, pub accent_ink: Color32, pub on_accent: Color32,
    pub success: Color32, pub success_soft: Color32, pub warn: Color32, pub warn_soft: Color32, pub danger: Color32, pub danger_soft: Color32,
    pub weekend: Color32, pub summary: Color32, pub baseline: Color32, pub link: Color32, pub manual: Color32,
    pub shadow: Color32,
    pub phases: [Color32; 8],
}

const fn hex(v: u32) -> Color32 { Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8) }

pub const LIGHT: Theme = Theme {
    dark: false,
    bg: hex(0xF4F5F8), surface: hex(0xFFFFFF), sidebar: hex(0xF9FAFB), raised: hex(0xFFFFFF), sunken: hex(0xF8F9FB),
    ink: hex(0x181C25), ink2: hex(0x575E6D), ink3: hex(0x9299A8),
    line: hex(0xE9EBF0), line_strong: hex(0xD6DAE2), hover: hex(0xF3F4F8), chip: hex(0xEDEFF3),
    accent: hex(0x5450E8), accent_hover: hex(0x433ED4), accent_soft: hex(0xEEEEFE), accent_ink: hex(0x3E38C4), on_accent: hex(0xFFFFFF),
    success: hex(0x169B62), success_soft: hex(0xE1F5EB), warn: hex(0xC48000), warn_soft: hex(0xFFF3D6), danger: hex(0xE23E48), danger_soft: hex(0xFDE7E8),
    weekend: hex(0xF8F9FB), summary: hex(0x2E3442), baseline: hex(0xC4C9D3), link: hex(0x969DAD), manual: hex(0x0DA696),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 22),
    phases: [hex(0x635BFF), hex(0x0EA5AF), hex(0xEC8024), hex(0xDB448C), hex(0x258CEB), hex(0x8B52E6), hex(0x1CA360), hex(0xD6A014)],
};

pub const DARK: Theme = Theme {
    dark: true,
    bg: hex(0x0D0F13), surface: hex(0x15171D), sidebar: hex(0x111318), raised: hex(0x1D2028), sunken: hex(0x191C23),
    ink: hex(0xE8EAEF), ink2: hex(0xA4AAB8), ink3: hex(0x6C7382),
    line: hex(0x262A33), line_strong: hex(0x363B47), hover: hex(0x1F232B), chip: hex(0x272B35),
    accent: hex(0x7C78FF), accent_hover: hex(0x908DFF), accent_soft: hex(0x25244A), accent_ink: hex(0xB8B6FF), on_accent: hex(0xFFFFFF),
    success: hex(0x34D086), success_soft: hex(0x123022), warn: hex(0xF4B840), warn_soft: hex(0x3A2E10), danger: hex(0xFF6369), danger_soft: hex(0x3E181C),
    weekend: hex(0x121419), summary: hex(0xCDD2DC), baseline: hex(0x4A505E), link: hex(0x62697A), manual: hex(0x2DC8B6),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 90),
    phases: [hex(0x807AFF), hex(0x22BEC8), hex(0xF59642), hex(0xEC5CA0), hex(0x46A5FA), hex(0xA06EF5), hex(0x34C47C), hex(0xE8B630)],
};

static IS_DARK: AtomicBool = AtomicBool::new(false);

/// The current theme.
pub fn th() -> &'static Theme { if is_dark() { &DARK } else { &LIGHT } }

pub fn is_dark() -> bool { IS_DARK.load(Ordering::Relaxed) }

/// Blend `a` toward `b` by `t` (0 = a, 1 = b).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// A darker (light theme) or lighter (dark theme) shade of `c`, for progress fills and borders.
pub fn deepen(c: Color32) -> Color32 { mix(c, if is_dark() { Color32::WHITE } else { Color32::BLACK }, 0.28) }

pub fn phase(k: usize) -> Color32 { let p = &th().phases; p[k % p.len()] }

/// Theme choice kept in the settings.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum ThemeMode { #[default] System, Light, Dark }

impl ThemeMode {
    pub fn label(self) -> &'static str {
        match self { ThemeMode::System => "Match system", ThemeMode::Light => "Light", ThemeMode::Dark => "Dark" }
    }
}

fn widget_vis(vis: &mut style::WidgetVisuals, bg: Color32, weak: Color32, stroke: Color32, fg: Stroke, flat: bool) {
    (vis.bg_fill, vis.weak_bg_fill, vis.bg_stroke, vis.fg_stroke, vis.corner_radius) = (bg, weak, Stroke::new(1.0, stroke), fg, CornerRadius::same(7));
    if flat { vis.expansion = 0.0; }
}

/// Switch to the light or dark theme and restyle the egui widgets (dialogs, text boxes).
pub fn apply(ctx: &Context, dark: bool) {
    IS_DARK.store(dark, Ordering::Relaxed);
    let t = th();
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    (v.panel_fill, v.window_fill, v.window_stroke, v.window_corner_radius) = (t.surface, t.raised, Stroke::new(1.0, t.line), CornerRadius::same(14));
    v.window_shadow = epaint::Shadow { offset: [0, 12], blur: 40, spread: 0, color: Color32::from_black_alpha(if dark { 140 } else { 40 }) };
    v.popup_shadow = epaint::Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(if dark { 120 } else { 30 }) };
    (v.menu_corner_radius, v.handle_shape, v.slider_trailing_fill) = (CornerRadius::same(10), style::HandleShape::Circle, true);
    v.extreme_bg_color = if dark { hex(0x0F1116) } else { t.surface };
    // Text boxes: a field colour a step away from the card they sit on, so they read as wells in both themes.
    v.text_edit_bg_color = Some(if dark { hex(0x14161C) } else { t.surface });
    (v.faint_bg_color, v.code_bg_color, v.hyperlink_color, v.override_text_color) = (t.sunken, t.chip, t.accent, Some(t.ink));
    v.selection.bg_fill = if dark { mix(t.accent, t.surface, 0.55) } else { mix(t.accent, Color32::WHITE, 0.72) };
    (v.selection.stroke, v.text_cursor.stroke) = (Stroke::new(1.5, t.accent), Stroke::new(2.0, t.accent));
    widget_vis(&mut v.widgets.noninteractive, t.surface, t.surface, t.line, Stroke::new(1.0, t.ink2), false);
    widget_vis(&mut v.widgets.inactive, t.chip, t.chip, t.line_strong, Stroke::new(1.0, t.ink), false);
    widget_vis(&mut v.widgets.hovered, t.hover, mix(t.chip, t.ink3, 0.18), mix(t.line_strong, t.ink3, 0.55), Stroke::new(1.0, t.ink), true);
    widget_vis(&mut v.widgets.active, t.accent_soft, t.accent_soft, t.accent, Stroke::new(1.5, t.accent_ink), true);
    v.widgets.open = v.widgets.active;
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        let sp = &mut s.spacing;
        (sp.item_spacing, sp.button_padding, sp.interact_size.y) = (vec2(8.0, 6.0), vec2(12.0, 6.0), 30.0);
        (sp.window_margin, sp.menu_margin, sp.slider_rail_height, sp.combo_height) = (Margin::same(22), Margin::same(6), 5.0, 320.0);
        (sp.icon_width, sp.icon_width_inner, sp.icon_spacing) = (16.0, 9.0, 8.0);
        s.interaction.tooltip_delay = 0.35;
        for (style, font) in [
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Heading, FontId::new(20.0, FontFamily::Name("display".into()))),
        ] { s.text_styles.insert(style, font); }
    });
}
