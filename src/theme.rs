//! Design tokens shared with deskbuddy ("Signal Matte"): palette, spacing, fonts, visuals.

use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke};

pub struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    pub elevated: Color32,
    pub border: Color32,
    pub fg: Color32,
    pub secondary: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub green: Color32,
    pub yellow: Color32,
    pub red: Color32,
}

/// deskbuddy's Signal Matte theme, same hexes.
pub const P: Palette = Palette {
    bg: Color32::from_rgb(0x10, 0x10, 0x10),
    surface: Color32::from_rgb(0x18, 0x18, 0x18),
    elevated: Color32::from_rgb(0x23, 0x23, 0x23),
    border: Color32::from_rgb(0x2a, 0x2a, 0x2a),
    fg: Color32::from_rgb(0xee, 0xee, 0xee),
    secondary: Color32::from_rgb(0xb0, 0xb0, 0xb0),
    muted: Color32::from_rgb(0x8c, 0x8c, 0x8c),
    accent: Color32::from_rgb(0xff, 0x78, 0x3d),
    on_accent: Color32::from_rgb(0x10, 0x10, 0x10),
    green: Color32::from_rgb(0x3f, 0xb9, 0x79),
    yellow: Color32::from_rgb(0xe5, 0xa9, 0x3b),
    red: Color32::from_rgb(0xe5, 0x53, 0x4b),
};

/// 8 px grid.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 16.0;
}

/// One radius for controls, the card gets a softer one.
pub const RADIUS: f32 = 5.0;
pub const CARD_RADIUS: f32 = 12.0;

const SANS_400: &[u8] = include_bytes!("../assets/fonts/PlusJakartaSans-Regular.ttf");
const SANS_600: &[u8] = include_bytes!("../assets/fonts/PlusJakartaSans-SemiBold.ttf");
const SANS_700: &[u8] = include_bytes!("../assets/fonts/PlusJakartaSans-Bold.ttf");
const MONO_500: &[u8] = include_bytes!("../assets/fonts/JetBrainsMonoNL-Medium.ttf");

pub fn sans(weight: u16, size: f32) -> FontId {
    let family = match weight {
        0..=499 => "sans-400",
        500..=649 => "sans-600",
        _ => "sans-700",
    };
    FontId::new(size, FontFamily::Name(family.into()))
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("mono-500".into()))
}

/// Tracked-out uppercase mono label, deskbuddy's "kicker" (e.g. `VOICE`, `GPU · WARM`).
pub fn kicker(text: &str, color: Color32) -> egui::text::LayoutJob {
    egui::text::LayoutJob::single_section(
        text.to_uppercase(),
        egui::text::TextFormat {
            font_id: mono(10.5),
            color,
            extra_letter_spacing: 1.0,
            ..Default::default()
        },
    )
}

/// Fonts, type scale, spacing and visuals. Called once at startup.
pub fn apply(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    // egui's own fonts stay as fallbacks for glyphs the bundled ones lack
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for (name, bytes) in [
        ("sans-400", SANS_400),
        ("sans-600", SANS_600),
        ("sans-700", SANS_700),
        ("mono-500", MONO_500),
    ] {
        fonts
            .font_data
            .insert(name.into(), egui::FontData::from_static(bytes));
        let mut chain = vec![name.to_string()];
        chain.extend(fallbacks.iter().cloned());
        fonts.families.insert(FontFamily::Name(name.into()), chain);
    }
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "sans-400".into());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "mono-500".into());
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = P.surface;
    v.extreme_bg_color = P.surface; // text box, slider rail
    v.faint_bg_color = P.elevated;
    v.override_text_color = Some(P.fg);
    v.selection.bg_fill = P.accent;
    v.selection.stroke = Stroke::new(1.5_f32, P.accent); // focus ring
    v.slider_trailing_fill = true;
    v.window_stroke = Stroke::new(1.0_f32, P.border);
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    v.window_rounding = Rounding::same(RADIUS + 1.0);
    v.menu_rounding = Rounding::same(RADIUS + 1.0);
    v.widgets.noninteractive.bg_fill = P.bg;
    v.widgets.noninteractive.weak_bg_fill = P.bg;
    v.widgets.inactive.bg_fill = P.elevated; // slider rail + handle base
    v.widgets.inactive.weak_bg_fill = P.surface; // buttons, combo
    for w in [
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.bg_fill = P.elevated;
        w.weak_bg_fill = P.elevated;
    }
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.fg_stroke.color = P.fg;
        w.bg_stroke = Stroke::new(1.0_f32, P.border);
        w.rounding = Rounding::same(RADIUS);
        w.expansion = 0.0;
    }
    v.widgets.inactive.fg_stroke.color = P.secondary;
    v.widgets.hovered.bg_stroke.color = P.accent.gamma_multiply(0.75);
    v.widgets.active.bg_stroke.color = P.accent;
    v.widgets.active.fg_stroke.color = P.accent; // slider handle while dragged
    ctx.set_visuals(v);

    ctx.style_mut(|s| {
        use egui::TextStyle;
        s.text_styles = [
            (TextStyle::Heading, sans(700, 18.0)),
            (TextStyle::Body, sans(400, 13.5)),
            (TextStyle::Button, sans(600, 13.0)),
            (TextStyle::Small, mono(10.5)),
            (TextStyle::Monospace, mono(12.0)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(space::SM, space::SM);
        s.spacing.button_padding = egui::vec2(space::SM, 2.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.slider_rail_height = 4.0;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance.
    fn luminance(c: Color32) -> f64 {
        let lin = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let (la, lb) = (luminance(a), luminance(b));
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn text_pairs_meet_wcag_aa() {
        for (name, fg, bg) in [
            ("fg/bg", P.fg, P.bg),
            ("fg/surface", P.fg, P.surface),
            ("secondary/surface", P.secondary, P.surface),
            ("muted/bg", P.muted, P.bg),
            ("muted/surface", P.muted, P.surface),
            ("on_accent/accent", P.on_accent, P.accent),
            ("red/bg", P.red, P.bg),
        ] {
            let c = contrast(fg, bg);
            assert!(c >= 4.5, "{name} contrast {c:.2} < 4.5");
        }
    }

    #[test]
    fn accent_and_status_dots_stand_out_from_the_card() {
        for (name, c) in [
            ("accent", P.accent),
            ("green", P.green),
            ("yellow", P.yellow),
            ("muted", P.muted),
        ] {
            assert!(contrast(c, P.bg) >= 3.0, "{name} on bg");
        }
    }

    #[test]
    fn weights_map_to_bundled_families() {
        assert_eq!(sans(400, 13.0).family, FontFamily::Name("sans-400".into()));
        assert_eq!(sans(600, 13.0).family, FontFamily::Name("sans-600".into()));
        assert_eq!(sans(800, 13.0).family, FontFamily::Name("sans-700".into()));
    }
}
