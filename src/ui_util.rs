//! Theme, fonts and small custom widgets.

use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontData, FontFamily, FontId, Pos2, Rect, Response, Sense, Shadow, Stroke, TextStyle, Ui,
    Vec2,
};

pub const ACCENT: Color32 = Color32::from_rgb(255, 136, 51);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(196, 98, 30);
pub const PANEL: Color32 = Color32::from_rgb(28, 28, 28);
pub const POPUP: Color32 = Color32::from_rgb(40, 40, 40);
pub const TEXT: Color32 = Color32::from_rgb(235, 235, 235);
pub const TEXT_DIM: Color32 = Color32::from_rgb(160, 160, 160);
pub const OVERLAY: Color32 = Color32::from_rgba_premultiplied(14, 14, 14, 232);

pub fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    load_system_ui_font(&mut fonts);
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);

    ctx.options_mut(|o| {
        o.zoom_with_keyboard = false;
    });

    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::proportional(11.5)),
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Heading, FontId::proportional(19.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(10.0, 5.0);
        style.spacing.menu_margin = egui::Margin::same(6);
        style.spacing.slider_width = 200.0;
        style.spacing.interact_size.y = 26.0;
        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.override_text_color = Some(TEXT);
        v.panel_fill = PANEL;
        v.window_fill = POPUP;
        v.extreme_bg_color = Color32::from_rgb(16, 16, 16);
        v.faint_bg_color = Color32::from_rgb(34, 34, 34);
        v.window_stroke = Stroke::new(1.0, Color32::from_rgb(58, 58, 58));
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(8);
        v.window_shadow = Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(120) };
        v.popup_shadow = Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(110) };
        v.selection.bg_fill = ACCENT_DIM;
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.hyperlink_color = ACCENT;
        v.slider_trailing_fill = true;
        let r = CornerRadius::same(5);
        v.widgets.noninteractive.corner_radius = r;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(50, 50, 50));
        v.widgets.inactive.corner_radius = r;
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(48, 48, 48);
        v.widgets.inactive.bg_fill = Color32::from_rgb(70, 70, 70);
        v.widgets.inactive.bg_stroke = Stroke::NONE;
        v.widgets.hovered.corner_radius = r;
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(60, 60, 60);
        v.widgets.hovered.bg_fill = Color32::from_rgb(90, 90, 90);
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        v.widgets.active.corner_radius = r;
        v.widgets.active.weak_bg_fill = Color32::from_rgb(72, 72, 72);
        v.widgets.active.bg_fill = ACCENT;
        v.widgets.active.bg_stroke = Stroke::NONE;
        v.widgets.open.corner_radius = r;
        v.widgets.open.weak_bg_fill = Color32::from_rgb(60, 60, 60);
    });
}

/// Use the platform UI font when available (Segoe UI on Windows).
fn load_system_ui_font(fonts: &mut egui::FontDefinitions) {
    let candidates: &[&str] = if cfg!(windows) {
        &["C:\\Windows\\Fonts\\segoeui.ttf"]
    } else if cfg!(target_os = "macos") {
        &[]
    } else {
        &[
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ]
    };
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert("ui".into(), Arc::new(FontData::from_owned(bytes)));
            fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "ui".into());
            return;
        }
    }
}

/// Mouse wheel movement this frame, in "lines" (positive = away from user).
pub fn wheel_lines(ctx: &egui::Context) -> f32 {
    ctx.input(|i| {
        let mut lines = 0.0;
        for e in &i.events {
            if let egui::Event::MouseWheel { unit, delta, .. } = e {
                lines += match unit {
                    egui::MouseWheelUnit::Line => delta.y,
                    egui::MouseWheelUnit::Point => delta.y / 50.0,
                    egui::MouseWheelUnit::Page => delta.y * 10.0,
                };
            }
        }
        lines
    })
}

/// Paint `text` (usually a single icon glyph) so that its visible ink is centered on `center`.
///
/// `Align2::CENTER_CENTER` centers the font's line box instead, which leaves icon glyphs a few
/// pixels low and slightly off to one side.
pub fn paint_icon(p: &egui::Painter, center: Pos2, text: &str, size: f32, color: Color32) {
    let galley = p.layout_no_wrap(text.to_string(), FontId::proportional(size), color);
    let ink = galley.mesh_bounds;
    let ink_center = if ink.is_positive() { ink.center().to_vec2() } else { galley.size() * 0.5 };
    let ppp = p.pixels_per_point();
    let pos = ((center - ink_center).to_vec2() * ppp).round() / ppp;
    p.galley(pos.to_pos2(), galley, color);
}

/// Style for popup menus: egui's menu style, but with item padding that matches the menu frame
/// margin so icons and shortcut text don't hug the hover highlight.
pub fn menu_style(style: &mut egui::Style) {
    egui::containers::menu::menu_style(style);
    style.spacing.button_padding = Vec2::new(MENU_PAD_X, 4.0);
    style.spacing.item_spacing.y = 2.0;
    style.spacing.interact_size.y = 28.0;
}

pub const MENU_PAD_X: f32 = 8.0;

/// Indent non-button menu content (labels, checkboxes, sliders) to line up with button text.
pub fn menu_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(MENU_PAD_X as i8, 2))
        .show(ui, add)
        .inner
}

/// A round, frameless icon button.
pub fn icon_button(ui: &mut Ui, icon: &str, size: f32, tooltip: &str) -> Response {
    icon_button_ex(ui, icon, size, tooltip, false, true)
}

pub fn icon_button_ex(ui: &mut Ui, icon: &str, size: f32, tooltip: &str, active: bool, enabled: bool) -> Response {
    let side = size + 16.0;
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(side), if enabled { Sense::click() } else { Sense::hover() });
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if enabled && (resp.hovered() || resp.is_pointer_button_down_on()) {
            let a = if resp.is_pointer_button_down_on() { 30 } else { 20 };
            p.rect_filled(rect.shrink(2.0), CornerRadius::same(6), Color32::from_white_alpha(a));
        }
        let color = if !enabled {
            Color32::from_gray(90)
        } else if active {
            ACCENT
        } else {
            TEXT
        };
        paint_icon(p, rect.center(), icon, size, color);
    }
    if !tooltip.is_empty() {
        resp = resp.on_hover_text(tooltip);
    }
    resp
}

/// The big round play/pause button.
pub fn play_button(ui: &mut Ui, playing: bool, tooltip: &str) -> Response {
    let side = 46.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    let p = ui.painter();
    let fill = if resp.hovered() { Color32::from_rgb(255, 156, 82) } else { ACCENT };
    p.circle_filled(rect.center(), side * 0.5 - 2.0, fill);
    // Drawn as shapes: font glyphs carry side bearings that push them off center.
    let ink = Color32::from_rgb(20, 20, 20);
    let c = rect.center();
    if playing {
        let (bar_w, bar_h, gap) = (4.0, 15.0, 4.0);
        for dx in [-(gap * 0.5 + bar_w * 0.5), gap * 0.5 + bar_w * 0.5] {
            let r = Rect::from_center_size(c + Vec2::new(dx, 0.0), Vec2::new(bar_w, bar_h));
            p.rect_filled(r, CornerRadius::same(1), ink);
        }
    } else {
        // Equilateral-ish triangle whose centroid sits on the circle's center.
        let h = 16.0;
        let w = h * 0.866;
        let pts = vec![
            Pos2::new(c.x - w / 3.0, c.y - h * 0.5),
            Pos2::new(c.x - w / 3.0, c.y + h * 0.5),
            Pos2::new(c.x + w * 2.0 / 3.0, c.y),
        ];
        p.add(egui::Shape::convex_polygon(pts, ink, egui::Stroke::NONE));
    }
    resp.on_hover_text(tooltip)
}

/// Skip-back / skip-forward button with the number of seconds inside the arrow.
pub fn skip_button(ui: &mut Ui, forward: bool, secs: f64, tooltip: &str) -> Response {
    let side = 40.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect.shrink(2.0), CornerRadius::same(6), Color32::from_white_alpha(20));
    }
    // Drawn as shapes so the number sits exactly in the middle of the ring.
    let c = rect.center();
    let r = 10.5;
    let flip = if forward { -1.0 } else { 1.0 };
    let at = |deg: f32| {
        let t = deg.to_radians();
        c + Vec2::new(flip * r * t.cos(), r * t.sin())
    };
    // A 310° arc with its opening at the upper left (upper right when mirrored).
    let (start, end) = (-110.0_f32, 200.0_f32);
    let pts: Vec<Pos2> = (0..=48).map(|i| at(start + (end - start) * i as f32 / 48.0)).collect();
    p.add(egui::Shape::line(pts, Stroke::new(1.7, TEXT)));
    // Arrowhead at the arc's start, pointing along the direction of travel.
    let t = start.to_radians();
    let dir = Vec2::new(flip * t.sin(), -t.cos()).normalized();
    let perp = Vec2::new(-dir.y, dir.x);
    let base = at(start);
    let head = vec![base + dir * 4.0, base - dir * 1.0 + perp * 3.8, base - dir * 1.0 - perp * 3.8];
    p.add(egui::Shape::convex_polygon(head, TEXT, Stroke::NONE));
    paint_icon(p, c, &format!("{}", secs as i64), 9.5, TEXT);
    resp.on_hover_text(tooltip)
}

/// A slim slider used for volume. Returns the response; `value` is updated while dragging.
pub fn slim_slider(ui: &mut Ui, value: &mut f64, range: std::ops::RangeInclusive<f64>, width: f32, mark: Option<f64>) -> Response {
    let height = 22.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click_and_drag());
    let (lo, hi) = (*range.start(), *range.end());
    let track = Rect::from_center_size(rect.center(), Vec2::new(width - 12.0, 4.0));
    if let Some(pos) = resp.interact_pointer_pos() {
        let t = ((pos.x - track.left()) / track.width()).clamp(0.0, 1.0) as f64;
        *value = lo + t * (hi - lo);
    }
    let t = ((*value - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
    let p = ui.painter();
    p.rect_filled(track, CornerRadius::same(2), Color32::from_gray(90));
    let filled = Rect::from_min_max(track.min, Pos2::new(track.left() + track.width() * t, track.bottom()));
    p.rect_filled(filled, CornerRadius::same(2), ACCENT);
    if let Some(m) = mark {
        let mt = ((m - lo) / (hi - lo)) as f32;
        let x = track.left() + track.width() * mt;
        p.line_segment([Pos2::new(x, track.top() - 3.0), Pos2::new(x, track.bottom() + 3.0)], Stroke::new(1.0, Color32::from_gray(150)));
    }
    let knob = Pos2::new(track.left() + track.width() * t, track.center().y);
    let r = if resp.hovered() || resp.dragged() { 7.0 } else { 6.0 };
    p.circle_filled(knob, r, Color32::from_gray(60));
    p.circle_filled(knob, r - 2.5, ACCENT);
    resp
}

/// Segmented control: returns the newly selected index if it changed.
/// Allocates one rect, so it works in any layout direction.
pub fn segmented(ui: &mut Ui, options: &[&str], selected: usize) -> Option<usize> {
    let font = FontId::proportional(13.0);
    let galleys: Vec<_> = options.iter().map(|l| ui.painter().layout_no_wrap(l.to_string(), font.clone(), TEXT)).collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 20.0).collect();
    let total = widths.iter().sum::<f32>() + 4.0 + 2.0 * (options.len().saturating_sub(1)) as f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total, 28.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(44, 44, 44));
    let mut out = None;
    let mut x = rect.left() + 2.0;
    for (i, galley) in galleys.into_iter().enumerate() {
        let r = Rect::from_min_size(Pos2::new(x, rect.top() + 2.0), Vec2::new(widths[i], rect.height() - 4.0));
        let resp = ui.interact(r, ui.scope_id().with(("seg", options[i])), Sense::click());
        let fill = if i == selected {
            Color32::from_rgb(78, 78, 78)
        } else if resp.hovered() {
            Color32::from_rgb(58, 58, 58)
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(r, CornerRadius::same(5), fill);
        let color = if i == selected { ACCENT } else { TEXT };
        ui.painter().galley(r.center() - galley.size() * 0.5, galley, color);
        if resp.clicked() && i != selected {
            out = Some(i);
        }
        x += widths[i] + 2.0;
    }
    out
}

/// An on/off toggle switch.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let size = Vec2::new(40.0, 20.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool(resp.id, *on);
    let p = ui.painter();
    let bg = if *on { ACCENT } else { Color32::from_gray(70) };
    p.rect_filled(rect, CornerRadius::same(10), bg);
    let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
    p.circle_filled(Pos2::new(x, rect.center().y), 6.5, Color32::from_rgb(25, 25, 25));
    resp
}

pub fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
