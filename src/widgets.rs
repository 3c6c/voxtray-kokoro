//! Small custom widgets in deskbuddy's idiom: painted line icons (no emoji), icon buttons,
//! the accent primary button, the pill switch and the segmented level meter.

use crate::theme::{sans, P, RADIUS};
use eframe::egui::{self, pos2, vec2, Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    Stop,
    Close,
    /// App mark: three sound bars.
    Wave,
}

/// Paints `icon` centred on `c`; `s` scales the 16 px design grid.
pub fn paint_icon(p: &egui::Painter, c: Pos2, icon: Icon, color: Color32, s: f32) {
    let at = |x: f32, y: f32| c + vec2(x * s, y * s);
    let stroke = Stroke::new(1.6 * s, color);
    match icon {
        Icon::Play => {
            p.add(Shape::convex_polygon(
                vec![at(-3.5, -5.0), at(5.5, 0.0), at(-3.5, 5.0)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Pause => {
            for x in [-2.75, 2.75] {
                p.rect_filled(
                    Rect::from_center_size(at(x, 0.0), vec2(2.4 * s, 10.0 * s)),
                    0.8 * s,
                    color,
                );
            }
        }
        Icon::Stop => {
            p.rect_filled(
                Rect::from_center_size(c, vec2(9.0 * s, 9.0 * s)),
                1.5 * s,
                color,
            );
        }
        Icon::Close => {
            p.line_segment([at(-4.0, -4.0), at(4.0, 4.0)], stroke);
            p.line_segment([at(4.0, -4.0), at(-4.0, 4.0)], stroke);
        }
        Icon::Wave => {
            for (x, h) in [(-4.5, 6.0), (0.0, 12.0), (4.5, 8.0)] {
                p.rect_filled(
                    Rect::from_center_size(at(x, 0.0), vec2(2.6 * s, h * s)),
                    1.3 * s,
                    color,
                );
            }
        }
    }
}

/// 1.5 px accent ring 2 px outside `rect`: the keyboard-focus indicator.
pub fn focus_ring(p: &egui::Painter, rect: Rect, rounding: f32) {
    p.rect_stroke(
        rect.expand(2.0),
        rounding + 2.0,
        Stroke::new(1.5_f32, P.accent),
    );
}

/// Square bordered button holding a painted icon. Disabled: dimmed, no hover, tooltip explains.
pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32, enabled: bool, tip: &str) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), sense);
    let hover = ui
        .ctx()
        .animate_bool_with_time(resp.id, enabled && resp.hovered(), 0.12);
    let fill = lerp(P.surface, P.elevated, hover);
    let border = if enabled && resp.hovered() {
        P.accent.gamma_multiply(0.75)
    } else {
        P.border
    };
    let p = ui.painter();
    p.rect(rect, RADIUS, fill, Stroke::new(1.0_f32, border));
    let color = if !enabled {
        P.muted.gamma_multiply(0.5)
    } else if resp.is_pointer_button_down_on() {
        P.accent
    } else {
        lerp(P.secondary, P.fg, hover)
    };
    paint_icon(p, rect.center(), icon, color, 1.0);
    if resp.has_focus() {
        focus_ring(p, rect, RADIUS);
    }
    let resp = resp.on_hover_text(tip);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Borderless icon (header close button).
pub fn ghost_icon(ui: &mut Ui, icon: Icon, tip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    let color = if resp.hovered() { P.fg } else { P.muted };
    if resp.hovered() {
        ui.painter().rect_filled(rect, RADIUS, P.elevated);
    }
    paint_icon(ui.painter(), rect.center(), icon, color, 0.9);
    if resp.has_focus() {
        focus_ring(ui.painter(), rect, RADIUS);
    }
    resp.on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Accent-filled primary action with a leading icon (deskbuddy's "Start Focus" button).
pub fn primary_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    width: f32,
    enabled: bool,
    tip: &str,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 34.0), sense);
    let hover = ui
        .ctx()
        .animate_bool_with_time(resp.id, enabled && resp.hovered(), 0.12);
    let fill = if !enabled {
        P.elevated
    } else if resp.is_pointer_button_down_on() {
        lerp(P.accent, Color32::BLACK, 0.12)
    } else {
        lerp(P.accent, Color32::WHITE, 0.10 * hover)
    };
    let ink = if enabled { P.on_accent } else { P.muted };
    let p = ui.painter();
    p.rect_filled(rect, RADIUS, fill);
    let galley = p.layout_no_wrap(label.to_string(), sans(600, 14.0), ink);
    let total = 12.0 + 8.0 + galley.size().x;
    let x0 = rect.center().x - total / 2.0;
    paint_icon(p, pos2(x0 + 6.0, rect.center().y), icon, ink, 0.9);
    p.galley(
        pos2(x0 + 20.0, rect.center().y - galley.size().y / 2.0),
        galley,
        ink,
    );
    if resp.has_focus() {
        focus_ring(p, rect, RADIUS);
    }
    let resp = resp.on_hover_text(tip);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// On/off pill with a sliding knob (deskbuddy's settings switch).
pub fn switch(ui: &mut Ui, on: &mut bool, tip: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(36.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.15);
    let p = ui.painter();
    p.rect(
        rect,
        10.0,
        lerp(P.elevated, P.accent, t),
        Stroke::new(1.0_f32, lerp(P.border, P.accent, t)),
    );
    let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
    p.circle_filled(
        pos2(x, rect.center().y),
        7.0,
        lerp(P.secondary, P.on_accent, t),
    );
    if resp.has_focus() {
        focus_ring(p, rect, 10.0);
    }
    resp.on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Row of small blocks; the first `lit` of `cells` glow in accent (deskbuddy's segmented bar).
pub fn segment_meter(ui: &mut Ui, cells: usize, lit: f32, width: f32) {
    let h = 10.0;
    let gap = 3.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let n = cells.max(1) as f32;
    let w = (rect.width() - gap * (n - 1.0)) / n;
    for i in 0..cells {
        let x = rect.left() + i as f32 * (w + gap);
        let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(w, h));
        // partially lit edge cell fades in, so the meter moves smoothly
        let fill = (lit - i as f32).clamp(0.0, 1.0);
        ui.painter()
            .rect_filled(cell, 2.0, lerp(P.elevated, P.accent, fill));
    }
}

pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lerp_hits_endpoints_and_clamps() {
        assert_eq!(lerp(P.bg, P.accent, 0.0), P.bg);
        assert_eq!(lerp(P.bg, P.accent, 1.0), P.accent);
        assert_eq!(lerp(P.bg, P.accent, 7.0), P.accent);
        let mid = lerp(Color32::BLACK, Color32::WHITE, 0.5);
        assert_eq!(mid.r(), 128);
    }
}
