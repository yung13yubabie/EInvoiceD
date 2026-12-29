//! Look and feel: a calm ledger-style theme (light and dark), Phosphor icons,
//! number tiles, colour chips for the three 進項 classes, toasts and empty states.
//!
//! Icons are Phosphor (MIT licence), embedded through the `egui-phosphor` crate.

use crate::classify::Cat;
use eframe::egui::{self, Align2, Color32, CornerRadius, Id, Pos2, Response, RichText, Sense, Stroke, Ui, Vec2, emath};
use std::time::{Duration, Instant};

pub use egui_phosphor::regular as ic;

/// Design tokens: every size the pages use comes from here, so pages stay consistent.
/// Spacing is on a 4 px grid; type uses four sizes (Fluent 2's caption, body, subtitle and a page title).
pub mod tok {
    pub const S1: f32 = 4.0;
    pub const S2: f32 = 8.0;
    pub const S3: f32 = 12.0;
    pub const S4: f32 = 16.0;
    pub const CAPTION: f32 = 12.0;
    pub const BODY: f32 = 14.0;
    pub const SUBTITLE: f32 = 16.0;
    pub const TITLE: f32 = 20.0;
    pub const CONTROL: f32 = 28.0;
    pub const ROW: f32 = 28.0;
    pub const HEAD_ROW: f32 = 30.0;
    pub const TOPBAR: f32 = 44.0;
    pub const STATUS: f32 = 26.0;
    pub const NAV: f32 = 184.0;
    pub const RADIUS: u8 = 4;
    pub const RADIUS_POPUP: u8 = 6;
}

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
            s.spacing.item_spacing = Vec2::new(tok::S2, 6.0);
            s.spacing.button_padding = Vec2::new(tok::S3 - 2.0, 3.0);
            s.spacing.interact_size.y = tok::CONTROL;
            for (st, size) in [(egui::TextStyle::Body, tok::BODY), (egui::TextStyle::Button, tok::BODY), (egui::TextStyle::Small, tok::CAPTION), (egui::TextStyle::Heading, tok::TITLE)] {
                if let Some(f) = s.text_styles.get_mut(&st) {
                    f.size = size;
                }
            }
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
            // one soft shadow, only on things that float (dialogs, menus, toasts)
            v.window_shadow = egui::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(if dark { 90 } else { 26 }) };
            v.popup_shadow = egui::Shadow { offset: [0, 3], blur: 10, spread: 0, color: Color32::from_black_alpha(if dark { 80 } else { 22 }) };
            v.hyperlink_color = acc;
            v.selection.bg_fill = acc.gamma_multiply(if dark { 0.30 } else { 0.20 });
            // text on a selected row uses this colour: a deeper teal, so it reads at 4.5:1 or better on the selected fill
            v.selection.stroke = Stroke::new(1.0, if dark { rgb(0xA6, 0xEC, 0xE6) } else { rgb(0x0A, 0x5A, 0x61) });
            v.text_cursor.stroke = Stroke::new(2.0, acc);
            v.window_corner_radius = CornerRadius::same(tok::RADIUS_POPUP);
            v.menu_corner_radius = CornerRadius::same(tok::RADIUS_POPUP);
            for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
                w.corner_radius = CornerRadius::same(tok::RADIUS);
            }
            v.widgets.inactive.bg_stroke = Stroke::NONE;
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, acc); // also the keyboard focus ring, so it must be easy to see
            v.widgets.active.bg_stroke = Stroke::new(1.0, acc);
            v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, if dark { rgb(0x2E, 0x33, 0x39) } else { rgb(0xE1, 0xE5, 0xE2) });
        });
    }
}

/// A side-navigation item: icon, label and an optional count badge.
/// `badge` is (needs attention, text).
pub fn nav_item(ui: &mut Ui, selected: bool, icon: &str, label: &str, badge: Option<(bool, String)>) -> Response {
    let dark = is_dark(ui);
    let acc = accent(dark);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click());
    // named for screen readers (and the window tests), with its count when it has one
    let name = match &badge {
        Some(b) => format!("{label}（{}）", b.1),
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
    painter.rect_filled(rect, tok::RADIUS, bg);
    if selected {
        painter.rect_filled(egui::Rect::from_min_size(rect.left_top() + Vec2::new(0.0, 8.0), Vec2::new(3.0, rect.height() - 16.0)), 2.0, acc);
    }
    let fg = ui.visuals().text_color();
    painter.text(rect.left_center() + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, icon, egui::FontId::proportional(16.0), if selected { acc } else { ui.visuals().weak_text_color() });
    painter.text(rect.left_center() + Vec2::new(36.0, 0.0), Align2::LEFT_CENTER, label, egui::FontId::proportional(tok::BODY), fg);
    // a count, in small text: what still needs him (人工判斷, open checks) in the 人工 colour, other counts grey
    if let Some(b) = badge {
        let col = if b.0 { cat_color(Cat::Manual, dark) } else { ui.visuals().weak_text_color() };
        painter.text(rect.right_center() - Vec2::new(8.0, 0.0), Align2::RIGHT_CENTER, b.1, egui::FontId::proportional(tok::CAPTION), col);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// One cell of a figure strip: caption, optional colour dot, the figure and a small note.
pub struct StripCell<'a> {
    pub caption: &'a str,
    pub dot: Option<Color32>,
    pub value: String,
    pub sub: String,
}

/// A row of figures joined in one frame; each cell is also a filter. Returns the cell pressed.
/// `sel` marks the cell in effect with a line under it.
pub fn strip(ui: &mut Ui, id: &str, cells: &[StripCell], sel: Option<usize>) -> Option<usize> {
    let dark = is_dark(ui);
    let v = ui.visuals().clone();
    let h = 50.0;
    let w = ui.available_width();
    // cells stop growing past 260 px, so on a wide window the figures stay close together
    let cw = (w / cells.len().max(1) as f32).min(260.0);
    let (outer, _) = ui.allocate_exact_size(Vec2::new(cw * cells.len() as f32, h), Sense::hover());
    let painter = ui.painter_at(outer.expand(1.0));
    painter.rect(outer, CornerRadius::same(tok::RADIUS), v.window_fill, v.window_stroke, egui::StrokeKind::Inside);
    let mut pressed = None;
    for (k, c) in cells.iter().enumerate() {
        let r = egui::Rect::from_min_size(Pos2::new(outer.left() + k as f32 * cw, outer.top()), Vec2::new(cw, h));
        let resp = ui.interact(r, ui.scope_id().with((id, k)), Sense::click());
        let name = format!("{} {}", c.caption, c.value);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, sel == Some(k), &name));
        if resp.hovered() {
            painter.rect_filled(r.shrink(1.0), CornerRadius::same(tok::RADIUS), v.faint_bg_color);
        }
        if resp.clicked() {
            pressed = Some(k);
        }
        if k > 0 {
            painter.vline(r.left(), (r.top() + 8.0)..=(r.bottom() - 8.0), v.window_stroke);
        }
        if sel == Some(k) {
            painter.rect_filled(egui::Rect::from_min_size(Pos2::new(r.left() + 1.0, r.bottom() - 3.0), Vec2::new(cw - 2.0, 2.0)), 0.0, accent(dark));
        }
        let mut x = r.left() + tok::S3;
        if let Some(d) = c.dot {
            painter.circle_filled(Pos2::new(x + 3.0, r.top() + 15.0), 3.5, d);
            x += 11.0;
        }
        painter.text(Pos2::new(x, r.top() + 15.0), Align2::LEFT_CENTER, c.caption, egui::FontId::proportional(tok::CAPTION + 1.0), v.weak_text_color());
        // a very large figure shrinks to stay inside its cell
        let mut size = tok::SUBTITLE + 1.0;
        let mut g = painter.layout_no_wrap(c.value.clone(), egui::FontId::proportional(size), v.strong_text_color());
        while size > 12.0 && g.size().x > cw - 2.0 * tok::S3 {
            size -= 1.0;
            g = painter.layout_no_wrap(c.value.clone(), egui::FontId::proportional(size), v.strong_text_color());
        }
        let bw = g.size().x;
        painter.galley(Pos2::new(r.left() + tok::S3, r.top() + 24.0), g, v.strong_text_color());
        if bw + 8.0 < cw - 2.0 * tok::S3 {
            let sub = painter.layout_no_wrap(c.sub.clone(), egui::FontId::proportional(tok::CAPTION), v.weak_text_color());
            if bw + 8.0 + sub.size().x <= cw - tok::S3 {
                painter.galley(Pos2::new(r.left() + tok::S3 + bw + 8.0, r.top() + 35.0 - sub.size().y / 2.0), sub, v.weak_text_color());
            }
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if c.sub.is_empty() { c.caption.to_string() } else { format!("{}：{} {}", c.caption, c.value, c.sub) });
    }
    pressed
}

/// Coloured pill for a 進項 class.
pub fn cat_chip(ui: &mut Ui, c: Cat, moved: bool) -> Response {
    let dark = is_dark(ui);
    let col = cat_color(c, dark);
    // a pale fill and the label; no icon, since the colour and the word already say it
    let text = format!("{}{}", c.label(), if moved { "＊" } else { "" });
    egui::Frame::new()
        .fill(col.gamma_multiply(if dark { 0.16 } else { 0.09 }))
        .corner_radius(3)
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

/// The page's title with its scope in small grey text beside it.
pub fn page_title(ui: &mut Ui, title: &str, scope: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(tok::TITLE).strong());
        if !scope.is_empty() {
            ui.add(egui::Label::new(RichText::new(scope).size(tok::CAPTION).weak()).truncate());
        }
    });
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
                .corner_radius(tok::RADIUS_POPUP)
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
