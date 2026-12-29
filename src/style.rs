//! Look and feel: a calm ledger-style theme (light and dark), Phosphor icons,
//! number tiles, colour chips for the three 進項 classes, toasts and empty states.
//!
//! Icons are Phosphor (MIT licence), embedded through the `egui-phosphor` crate.

use crate::classify::Cat;
use eframe::egui::{self, Align2, Color32, CornerRadius, Id, Pos2, Response, RichText, Sense, Stroke, Ui, Vec2, emath};
use std::time::{Duration, Instant};

pub use egui_phosphor::regular as ic;

pub fn accent(dark: bool) -> Color32 {
    if dark { Color32::from_rgb(0x5C, 0xC8, 0xC0) } else { Color32::from_rgb(0x0E, 0x7C, 0x86) }
}

pub fn cat_color(c: Cat, dark: bool) -> Color32 {
    match (c, dark) {
        (Cat::Yes, false) => Color32::from_rgb(0x17, 0x73, 0x3F),
        (Cat::Yes, true) => Color32::from_rgb(0x6F, 0xD3, 0x94),
        (Cat::No, false) => Color32::from_rgb(0xC0, 0x3A, 0x2B),
        (Cat::No, true) => Color32::from_rgb(0xFF, 0x8A, 0x7A),
        (Cat::Manual, false) => Color32::from_rgb(0x9A, 0x5B, 0x00),
        (Cat::Manual, true) => Color32::from_rgb(0xF5, 0xB9, 0x4F),
    }
}

pub fn cat_icon(c: Cat) -> &'static str {
    match c {
        Cat::Yes => ic::CHECK_CIRCLE,
        Cat::No => ic::PROHIBIT,
        Cat::Manual => ic::QUESTION,
    }
}

/// Short transitions, or none when he asks for fewer animations.
pub fn set_motion(ctx: &egui::Context, on: bool) {
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.style_mut_of(theme, |s| s.animation_time = if on { 0.14 } else { 0.0 });
    }
}

pub fn motion_on(ui: &Ui) -> bool {
    ui.style().animation_time > 0.0
}

pub fn is_dark(ui: &Ui) -> bool {
    ui.visuals().dark_mode
}

pub fn apply(ctx: &egui::Context, dark: bool) {
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    for (theme, dark) in [(egui::Theme::Dark, true), (egui::Theme::Light, false)] {
        ctx.style_mut_of(theme, |s| {
            let acc = accent(dark);
            s.animation_time = 0.14;
            s.spacing.item_spacing = Vec2::new(8.0, 6.0);
            s.spacing.button_padding = Vec2::new(10.0, 4.0);
            s.spacing.interact_size.y = 26.0;
            s.spacing.scroll = egui::style::ScrollStyle::floating();
            // labels must not swallow clicks meant for table rows
            s.interaction.selectable_labels = false;
            let v = &mut s.visuals;
            *v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
            let rgb = |r, g, b| Color32::from_rgb(r, g, b);
            if dark {
                v.panel_fill = rgb(0x1B, 0x1E, 0x22);
                v.window_fill = rgb(0x23, 0x27, 0x2C);
                v.extreme_bg_color = rgb(0x15, 0x17, 0x1A);
                v.faint_bg_color = rgb(0x22, 0x26, 0x2B);
                v.window_stroke = Stroke::new(1.0, rgb(0x33, 0x38, 0x3F));
                // text at 4.5:1 or better on every background, weak text included (egui's default weak is about 2.5:1)
                v.widgets.noninteractive.fg_stroke.color = rgb(0xDD, 0xE1, 0xE6);
                v.widgets.inactive.fg_stroke.color = rgb(0xDD, 0xE1, 0xE6);
                v.weak_text_color = Some(rgb(0xA4, 0xAC, 0xB5));
                v.warn_fg_color = rgb(0xF5, 0xB9, 0x4F);
                v.error_fg_color = rgb(0xFF, 0x8A, 0x7A);
            } else {
                v.panel_fill = rgb(0xF6, 0xF7, 0xF5);
                v.window_fill = rgb(0xFF, 0xFF, 0xFF);
                v.extreme_bg_color = rgb(0xFF, 0xFF, 0xFF);
                v.faint_bg_color = rgb(0xEE, 0xF1, 0xEF);
                v.window_stroke = Stroke::new(1.0, rgb(0xDC, 0xE0, 0xDD));
                v.widgets.noninteractive.fg_stroke.color = rgb(0x24, 0x29, 0x2F);
                v.widgets.inactive.fg_stroke.color = rgb(0x24, 0x29, 0x2F);
                v.weak_text_color = Some(rgb(0x5B, 0x63, 0x6B));
                v.warn_fg_color = rgb(0x9A, 0x5B, 0x00);
                v.error_fg_color = rgb(0xB3, 0x26, 0x1E);
            }
            v.window_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if dark { 110 } else { 34 }) };
            v.popup_shadow = egui::Shadow { offset: [0, 5], blur: 16, spread: 0, color: Color32::from_black_alpha(if dark { 90 } else { 28 }) };
            v.hyperlink_color = acc;
            v.selection.bg_fill = acc.gamma_multiply(if dark { 0.30 } else { 0.20 });
            // text on a selected row uses this colour: a deeper teal, so it reads at 4.5:1 or better on the selected fill
            v.selection.stroke = Stroke::new(1.0, if dark { rgb(0xA6, 0xEC, 0xE6) } else { rgb(0x0A, 0x5A, 0x61) });
            v.text_cursor.stroke = Stroke::new(2.0, acc);
            v.window_corner_radius = CornerRadius::same(10);
            v.menu_corner_radius = CornerRadius::same(8);
            for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
                w.corner_radius = CornerRadius::same(6);
            }
            v.widgets.inactive.bg_stroke = Stroke::NONE;
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, acc); // also the keyboard focus ring, so it must be easy to see
            v.widgets.active.bg_stroke = Stroke::new(1.0, acc);
            v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, if dark { rgb(0x2E, 0x33, 0x39) } else { rgb(0xE1, 0xE5, 0xE2) });
        });
    }
}

/// A side-navigation item: icon, label and an optional count badge.
pub fn nav_item(ui: &mut Ui, selected: bool, icon: &str, label: &str, badge: Option<String>) -> Response {
    let dark = is_dark(ui);
    let acc = accent(dark);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
    // named for screen readers (and the window tests), with its count when it has one
    let name = match &badge {
        Some(b) => format!("{label}（{b}）"),
        None => label.to_string(),
    };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, &name));
    let painter = ui.painter_at(rect);
    let bg = if selected {
        acc.gamma_multiply(if dark { 0.22 } else { 0.13 })
    } else if resp.hovered() {
        ui.visuals().faint_bg_color
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, 7.0, bg);
    if selected {
        painter.rect_filled(egui::Rect::from_min_size(rect.left_top() + Vec2::new(0.0, 7.0), Vec2::new(3.0, rect.height() - 14.0)), 2.0, acc);
    }
    let fg = if selected { acc } else { ui.visuals().text_color() };
    painter.text(rect.left_center() + Vec2::new(14.0, 0.0), Align2::LEFT_CENTER, icon, egui::FontId::proportional(18.0), fg);
    painter.text(rect.left_center() + Vec2::new(42.0, 0.0), Align2::LEFT_CENTER, label, egui::FontId::proportional(15.0), fg);
    if let Some(b) = badge {
        let galley = painter.layout_no_wrap(b, egui::FontId::proportional(12.0), Color32::WHITE);
        let w = galley.size().x + 12.0;
        let r = egui::Rect::from_center_size(rect.right_center() - Vec2::new(10.0 + w / 2.0, 0.0), Vec2::new(w, 18.0));
        painter.rect_filled(r, 9.0, cat_color(Cat::Manual, dark));
        painter.galley(r.center() - galley.size() / 2.0, galley, Color32::WHITE);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A number tile: small caption, big figure, optional sub line. Clickable when `sel` is Some.
pub fn tile(ui: &mut Ui, width: f32, caption: &str, value: &str, sub: &str, color: Option<Color32>, sel: Option<bool>) -> Response {
    let dark = is_dark(ui);
    let v = ui.visuals().clone();
    let selected = sel == Some(true);
    let stroke = if selected { Stroke::new(1.5, color.unwrap_or(accent(dark))) } else { v.window_stroke };
    let frame = egui::Frame::new().fill(v.window_fill).stroke(stroke).corner_radius(10.0).inner_margin(egui::Margin::symmetric(14, 10));
    let r = frame
        .show(ui, |ui| {
            ui.set_width(width - 28.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let cap = RichText::new(caption).size(13.0).color(color.unwrap_or(v.weak_text_color()));
                ui.label(cap);
                // a very large figure shrinks to stay inside its tile
                let mut size = 22.0;
                while size > 13.0 && value.chars().count() as f32 * size * 0.58 > width - 28.0 {
                    size -= 1.0;
                }
                ui.label(RichText::new(value).size(size).strong().color(color.unwrap_or(v.strong_text_color())));
                if !sub.is_empty() {
                    ui.add(egui::Label::new(RichText::new(sub).size(12.0).weak()).truncate()).on_hover_text(sub);
                }
            });
        })
        .response;
    if sel.is_some() {
        let r = ui.interact(r.rect, ui.scope_id().with(("tile", caption)), Sense::click());
        let name = format!("{caption} {value}");
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, sel.unwrap_or(false), &name));
        return r.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    r
}

/// Coloured pill for a 進項 class.
pub fn cat_chip(ui: &mut Ui, c: Cat, moved: bool) -> Response {
    let dark = is_dark(ui);
    let col = cat_color(c, dark);
    let text = format!("{} {}{}", cat_icon(c), c.label(), if moved { "＊" } else { "" });
    egui::Frame::new()
        .fill(col.gamma_multiply(if dark { 0.18 } else { 0.12 }))
        .corner_radius(10.0)
        .inner_margin(egui::Margin::symmetric(7, 1))
        .show(ui, |ui| ui.label(RichText::new(text).color(col).size(13.0)))
        .response
}

/// Primary (filled accent) button.
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    let acc = accent(is_dark(ui));
    let fg = if is_dark(ui) { Color32::from_rgb(0x10, 0x20, 0x22) } else { Color32::WHITE };
    ui.add(egui::Button::new(RichText::new(text).color(fg).strong()).fill(acc))
}

/// Centered icon + title + hint, for empty pages.
pub fn empty_state(ui: &mut Ui, icon: &str, title: &str, hint: &str) {
    ui.add_space(70.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(icon).size(46.0).color(ui.visuals().weak_text_color().gamma_multiply(0.8)));
        ui.add_space(6.0);
        ui.label(RichText::new(title).size(18.0).strong());
        for l in hint.lines() {
            ui.label(RichText::new(l).weak());
        }
    });
}

pub fn page_title(ui: &mut Ui, icon: &str, title: &str) {
    ui.label(RichText::new(format!("{icon}  {title}")).size(21.0).strong());
}

// ------------------------------------------------------------------ toasts

pub struct Toast {
    pub text: String,
    pub warn: bool,
    pub born: Instant,
}

impl Toast {
    fn life(&self) -> Duration {
        if self.warn { Duration::from_secs(8) } else { Duration::from_millis(4500) }
    }
}

/// Short messages in the bottom-right corner that slide in and fade out. Click to dismiss.
pub fn show_toasts(ctx: &egui::Context, toasts: &mut Vec<Toast>) {
    toasts.retain(|t| t.born.elapsed() < t.life());
    while toasts.len() > 4 {
        toasts.remove(0);
    }
    if toasts.is_empty() {
        return;
    }
    let screen = ctx.content_rect();
    let mut y = screen.bottom() - 40.0;
    let mut dismiss = None;
    for (i, t) in toasts.iter().enumerate().rev() {
        let age = t.born.elapsed().as_secs_f32();
        let left = (t.life().as_secs_f32() - age).max(0.0);
        let tin = emath::easing::cubic_out((age / 0.22).clamp(0.0, 1.0));
        let tout = (left / 0.35).clamp(0.0, 1.0);
        let a = tin.min(tout);
        let slide = (1.0 - tin) * 18.0;
        // a fixed id per slot: egui keeps area state per id for the whole session
        let area =
            egui::Area::new(Id::unique(("eid-toast-slot", i))).order(egui::Order::Foreground).pivot(Align2::RIGHT_BOTTOM).fixed_pos(Pos2::new(screen.right() - 16.0, y + slide)).interactable(true);
        let r = area.show(ctx, |ui| {
            ui.multiply_opacity(a);
            let v = ui.visuals().clone();
            egui::Frame::new()
                .fill(v.window_fill)
                .stroke(v.window_stroke)
                .shadow(v.popup_shadow)
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_max_width(420.0);
                    ui.horizontal(|ui| {
                        let (icon, col) = if t.warn { (ic::WARNING_CIRCLE, v.warn_fg_color) } else { (ic::CHECK_CIRCLE, accent(v.dark_mode)) };
                        ui.label(RichText::new(icon).size(18.0).color(col));
                        ui.add(egui::Label::new(t.text.as_str()).wrap());
                    });
                })
                .response
        });
        if r.response.clicked() {
            dismiss = Some(i);
        }
        y = r.response.rect.top() - 8.0 + slide;
        if tin < 1.0 || tout < 1.0 {
            ctx.request_repaint();
        }
    }
    if let Some(i) = dismiss {
        toasts.remove(i);
    }
    if let Some(next) = toasts.iter().map(|t| t.life().saturating_sub(t.born.elapsed()).saturating_sub(Duration::from_millis(350))).min() {
        ctx.request_repaint_after(next);
    }
}

/// Gives an icon-only button a spoken name (screen readers, and the window tests find it by it).
pub fn named(r: Response, name: &str) -> Response {
    let enabled = r.enabled();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    r
}
