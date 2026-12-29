//! 封面清單: the clients on the left (drag to reorder, a line after every three = one Word
//! page), and on the right the Word page as it will print, with 簡稱, #代號, 年度, 月份,
//! 空白迄號 and 備註 typed straight onto it. Edits save at once; 簡稱, 代號 and the client's
//! 備註 go back to 客戶設定.

use super::*;
use crate::cover::{self, Client, CoverEntry};
use eframe::egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2};

const PAPER: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFE);
const INK: Color32 = Color32::from_rgb(0x1A, 0x1A, 0x1A);
const RULE: Color32 = Color32::from_rgb(0x55, 0x55, 0x55);
const FIELD: Color32 = Color32::from_rgb(0xFF, 0xF6, 0xD8); // where he can type
const MISSING: Color32 = Color32::from_rgb(0xC0, 0x3A, 0x2B);

/// What one edit on the paper changed.
#[derive(Default)]
struct Edits {
    cover: bool,
    client: bool,
    /// only a default filled into an empty box: saved, but 復原 stays
    filled: bool,
}

impl App {
    /// The client record for a 統編, made on first edit; 簡稱 prefilled from the full name.
    fn client_mut(&mut self, id: &str) -> &mut Client {
        let i = match self.clients.list.iter().position(|c| c.id == id) {
            Some(i) => i,
            None => {
                self.clients.list.push(Client { id: id.to_string(), ..Default::default() });
                self.clients.list.len() - 1
            }
        };
        &mut self.clients.list[i]
    }

    /// 簡稱 left empty but the full name is known: fill it from the name once.
    fn prefill_shorts(&mut self) {
        let mut changed = false;
        for c in &mut self.clients.list {
            if c.short.trim().is_empty() && !c.name.trim().is_empty() {
                c.short = cover::suggest_short(&c.name);
                changed = true;
            }
        }
        if changed && let Err(e) = self.clients.save() {
            self.warn(format!("客戶設定存不進去：{e}"));
        }
    }

    fn missing_codes(&self) -> Vec<(usize, String)> {
        self.covers
            .list
            .iter()
            .enumerate()
            .filter(|(_, e)| self.clients.get(&e.id).is_none_or(|c| c.code.trim().is_empty()))
            .map(|(i, e)| (i, self.clients.get(&e.id).filter(|c| !c.short.is_empty()).map(|c| c.short.clone()).unwrap_or_else(|| e.id.clone())))
            .collect()
    }

    pub(super) fn covers_tab(&mut self, ui: &mut Ui) {
        self.header(ui, "封面清單", "一頁三家，依清單順序");
        self.prefill_shorts();
        self.current_strip(ui);
        let n = self.covers.list.len();
        if n == 0 {
            style::empty_state(ui, ic::FILE_TEXT, "清單還是空的", "匯入一家的發票檔後按「加入封面」，再換下一家。\n全部加完，在這裡檢查每一家的簡稱、代號和空白迄號，再匯出 Word。");
            return;
        }
        self.ui_covers.sel = self.ui_covers.sel.min(n - 1);
        self.covers_toolbar(ui);
        ui.add_space(6.0);
        let h = ui.available_height();
        // wide enough for a name beside the row buttons even at 150%; the paper takes the rest
        let list_w = (ui.available_width() * 0.34).clamp(270.0, 340.0).min(ui.available_width() - 320.0).max(200.0);
        egui_extras::StripBuilder::new(ui).size(egui_extras::Size::exact(list_w)).size(egui_extras::Size::remainder().at_least(320.0)).horizontal(|mut strip| {
            strip.cell(|ui| {
                ui.set_min_height(h);
                self.covers_list(ui);
            });
            strip.cell(|ui| {
                egui::ScrollArea::both().id_salt("paper_scroll").auto_shrink([false, false]).show(ui, |ui| self.paper_page(ui));
            });
        });
        self.missing_dialog(ui.ctx());
    }

    /// The client loaded now, in one line, with 加入封面.
    fn current_strip(&mut self, ui: &mut Ui) {
        let Some(e) = self.current_cover_cached() else {
            ui.label(RichText::new(format!("{} 匯入一家的發票檔（進銷項可以放在同一個檔）後，這裡會算出封面要的數字。", ic::INFO)).weak());
            ui.add_space(4.0);
            return;
        };
        let warn = ui.visuals().warn_fg_color;
        let client = self.clients.get(&e.id).cloned();
        let exists = self.covers.list.iter().any(|x| x.id == e.id && x.period == e.period);
        let mut go = false;
        let mut to_manual = false;
        egui::Frame::new().fill(ui.visuals().faint_bg_color).corner_radius(8.0).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if exists { format!("{} 更新這家", ic::ARROWS_CLOCKWISE) } else { format!("{} 加入封面", ic::PLUS) };
                    if e.in_manual > 0 && self.ui_covers.confirm_manual {
                        if ui.button("先去分人工判斷").clicked() {
                            to_manual = true;
                        }
                        if ui.button(RichText::new("人工先不算，仍然加入").color(warn)).clicked() {
                            go = true;
                        }
                    } else if style::primary(ui, &label).clicked() {
                        if e.in_manual > 0 {
                            self.ui_covers.confirm_manual = true;
                        } else {
                            go = true;
                        }
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center).with_main_wrap(true), |ui| {
                        let who = client.as_ref().filter(|c| !c.short.is_empty()).map(|c| c.short.clone()).unwrap_or_else(|| e.id.clone());
                        ui.label(RichText::new(format!("目前這家　{who}")).strong());
                        ui.label(RichText::new(format!("{}　{}", e.id, period_label(e.period))).weak());
                        ui.separator();
                        if e.has_sales {
                            if e.sales.zero_count + e.sales.exempt_count > 0 {
                                ui.label(format!("銷項應稅含稅 {}", fmt_money(e.sales.total)));
                                if e.sales.zero_count > 0 {
                                    ui.label(format!("零稅率 {}", fmt_money(e.sales.zero)));
                                }
                                if e.sales.exempt_count > 0 {
                                    ui.label(format!("免稅 {}", fmt_money(e.sales.exempt)));
                                }
                            } else {
                                ui.label(format!("銷項含稅 {}", fmt_money(e.sales.total)));
                            }
                        }
                        if e.has_purchase {
                            ui.label(format!("可扣 {} 張", e.in_yes.count));
                            ui.label(format!("不可扣 {} 張", e.in_no.count));
                            if e.in_manual > 0 {
                                ui.label(RichText::new(format!("{} 人工判斷 {} 張還沒分", ic::WARNING, e.in_manual)).color(warn));
                            }
                        }
                    });
                })
            });
        });
        if to_manual {
            self.ui_covers.confirm_manual = false;
            self.pcf.set_only("判斷", [Cat::Manual.label().to_string()]);
            self.tab = Tab::Purchase;
        }
        if go && self.import_job.is_some() {
            self.warn("還在讀檔，讀完再加入封面");
        } else if go {
            self.ui_covers.confirm_manual = false;
            let mut e = e.clone();
            e.added = jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H:%M").to_string();
            let id = e.id.clone();
            let replaced = self.covers.upsert(e);
            self.ui_covers.undo = None;
            self.ui_covers.sel = self.covers.list.iter().position(|x| x.id == id).unwrap_or(0);
            match self.covers.save() {
                Ok(()) => self.toast(if replaced { "已用現在的數字更新這家".to_string() } else { "已加入封面清單，可以匯入下一家".to_string() }),
                Err(err) => self.warn(format!("封面清單存不進去：{err}")),
            }
        }
        ui.add_space(6.0);
    }

    fn covers_toolbar(&mut self, ui: &mut Ui) {
        let n = self.covers.list.len();
        let missing = self.missing_codes().len();
        let mut apply_all = false;
        let mut list_act: Option<ListAct> = None;
        // in a narrow window the Word button gets a line of its own, so nothing sits on top of 套用
        let narrow = ui.available_width() < 900.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{n} 家　Word {} 頁", n.div_ceil(3))).size(15.0).strong());
            if missing > 0 {
                ui.label(RichText::new(format!("{} {missing} 家缺代號", ic::WARNING)).color(MISSING));
            }
            ui.separator();
            ui.label(RichText::new("全部套用").weak());
            ui.add(egui::TextEdit::singleline(&mut self.ui_covers.all_year).desired_width(56.0).hint_text("115"));
            ui.label("年");
            ui.add(egui::TextEdit::singleline(&mut self.ui_covers.all_months).desired_width(64.0).hint_text("9-10"));
            ui.label("月份");
            let ok = !self.ui_covers.all_year.trim().is_empty() || !self.ui_covers.all_months.trim().is_empty();
            if ui.add_enabled(ok, egui::Button::new("套用")).clicked() {
                apply_all = true;
            }
            let nt = self.ui_covers.ticked.len();
            if nt > 0 {
                ui.separator();
                if ui.button(RichText::new(format!("{} 刪除勾選的 {nt} 家", ic::TRASH)).color(ui.visuals().error_fg_color)).on_hover_text("刪了可以按「復原」拿回來，在下一次修改之前都可以").clicked()
                {
                    list_act = Some(ListAct::Delete(self.ui_covers.ticked.iter().copied().collect()));
                }
                if ui.button("取消勾選").clicked() {
                    self.ui_covers.ticked.clear();
                }
            }
            if let Some(label) = self.ui_covers.undo.as_ref().map(|u| u.label().to_string())
                && style::named(ui.button(format!("{} 復原", ic::ARROW_COUNTER_CLOCKWISE)).on_hover_text(format!("把「{label}」改回去（Ctrl+Z）；在下一次修改之前都可以")), "復原上一步").clicked()
            {
                list_act = Some(ListAct::Undo);
            }
            // on the right when there is room, else on the next line instead of over 套用
            let word = |ui: &mut Ui| {
                if style::primary(ui, &format!("{} 匯出 Word（一頁三家）", ic::FILE_DOC)).clicked() {
                    if missing > 0 {
                        self.ui_covers.missing_ask = true;
                    } else {
                        self.export_word();
                    }
                }
            };
            if !narrow {
                ui.with_layout(Layout::right_to_left(Align::Center), word);
            }
        });
        if narrow {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if style::primary(ui, &format!("{} 匯出 Word（一頁三家）", ic::FILE_DOC)).clicked() {
                        if missing > 0 {
                            self.ui_covers.missing_ask = true;
                        } else {
                            self.export_word();
                        }
                    }
                })
            });
        }
        if let Some(x) = list_act {
            self.list_act(x);
        }
        if apply_all {
            let (y, m) = (self.ui_covers.all_year.trim().to_string(), self.ui_covers.all_months.trim().to_string());
            for e in &mut self.covers.list {
                if !y.is_empty() {
                    e.label_year = y.clone();
                }
                if !m.is_empty() {
                    e.label_months = m.clone();
                }
            }
            self.save_covers();
            self.toast("已套用到每一家");
        }
    }

    /// Saves after a change that is not a move or delete: 復原 no longer applies, so it goes.
    fn save_covers(&mut self) {
        self.ui_covers.undo = None;
        self.store_covers();
    }

    fn store_covers(&mut self) {
        if let Err(e) = self.covers.save() {
            self.warn(format!("封面清單存不進去：{e}"));
        }
    }

    /// The clients in Word order. Every row has ↑ ↓ and 刪除 (dimmed until the row is hovered or
    /// picked), a right-click menu, and can be dragged; Alt+↑↓ and Delete work from the keyboard.
    /// A line marks each page of three.
    fn covers_list(&mut self, ui: &mut Ui) {
        let n = self.covers.list.len();
        let dark = style::is_dark(ui);
        let acc = style::accent(dark);
        let weak = ui.visuals().weak_text_color();
        let warn = ui.visuals().warn_fg_color;
        let mut rects: Vec<Rect> = Vec::with_capacity(n);
        let mut clicked = None;
        let mut act: Option<ListAct> = None;
        let mut tick_change: Option<(usize, bool)> = None;
        let pointer = ui.ctx().pointer_interact_pos();
        let released = ui.input(|i| i.pointer.any_released());
        ui.label(RichText::new("拖曳、↑ ↓ 或右鍵可以換順序，這就是 Word 的順序").size(12.0).weak());
        let row_w = ui.available_width() - 14.0; // room for the scroll bar; every row and line is this wide
        let scroll = egui::ScrollArea::vertical().id_salt("covers_rows").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for i in 0..n {
                if i % 3 == 0 {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(row_w, 18.0), Sense::hover());
                    let g = ui.painter().layout_no_wrap(format!("第 {} 頁", i / 3 + 1), egui::FontId::proportional(12.0), weak);
                    let tw = g.size().x;
                    ui.painter().galley(Pos2::new(r.left(), r.center().y - g.size().y / 2.0), g, weak);
                    ui.painter().hline((r.left() + tw + 6.0)..=r.right(), r.center().y, Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color));
                }
                let e = &self.covers.list[i];
                let c = self.clients.get(&e.id);
                let short = c.map(|c| c.short.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| e.id.clone());
                let code = c.map(|c| c.code.trim().to_string()).unwrap_or_default();
                let blank_open = e.blank.iter().any(|b| b.to.trim().is_empty());
                let (y, m) = crate::docx::period_text(e);
                let mut sub = format!("{}　{y}年{m}月", e.id);
                if blank_open {
                    sub.push_str("　空白迄號沒填");
                }
                let selected = self.ui_covers.sel == i;
                let dragging = self.ui_covers.drag == Some(i);
                let ticked = self.ui_covers.ticked.contains(&i);
                // the row's own click/drag sense is registered before its buttons (UiBuilder::sense),
                // so the buttons inside sit on top and get their clicks
                let row = ui.scope_builder(egui::UiBuilder::new().id_salt(("cover_row", i)).sense(Sense::click_and_drag()), |ui| {
                    let hot = selected || ui.response().contains_pointer();
                    let fill = if selected {
                        acc.gamma_multiply(0.14)
                    } else if hot {
                        ui.visuals().faint_bg_color
                    } else {
                        Color32::TRANSPARENT
                    };
                    egui::Frame::new().fill(fill).corner_radius(6.0).inner_margin(egui::Margin::symmetric(6, 5)).stroke(if dragging { Stroke::new(1.0, acc) } else { Stroke::NONE }).show(ui, |ui| {
                        ui.set_width(row_w - 12.0);
                        ui.set_max_width(row_w - 12.0);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let mut t = ticked;
                            if ui.checkbox(&mut t, "").on_hover_text("勾選，可以一次刪除好幾家").changed() {
                                tick_change = Some((i, t));
                            }
                            ui.label(RichText::new(ic::DOTS_SIX_VERTICAL).size(14.0).color(weak)).on_hover_text("按住拖曳換位置");
                            ui.label(RichText::new(format!("{:>2}", i + 1)).size(14.0).color(weak).monospace());
                            // ↑ ↓ 刪除 only on the picked or hovered row; the rest keep the right-click menu and the keys
                            let show = selected || hot;
                            // a small button is its icon plus padding on both sides, at least 26 wide
                            let b = (14.0 + 2.0 * ui.spacing().button_padding.x).max(26.0);
                            let buttons = if show { 3.0 * b + 3.0 * 4.0 } else { 0.0 };
                            let text_w = (ui.available_width() - buttons - 4.0).max(50.0);
                            ui.allocate_ui_with_layout(Vec2::new(text_w, 0.0), Layout::top_down(Align::Min), |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.set_width(text_w);
                                let tag = if code.is_empty() { "  缺代號".to_string() } else { format!("  #{code}") };
                                let mut job = egui::text::LayoutJob::default();
                                job.append(&short, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(14.0), color: ui.visuals().strong_text_color(), ..Default::default() });
                                job.append(&tag, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(12.0), color: if code.is_empty() { MISSING } else { weak }, ..Default::default() });
                                job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
                                ui.add(egui::Label::new(job).truncate().selectable(false)).on_hover_text(format!("{short}{tag}"));
                                ui.add(egui::Label::new(RichText::new(&sub).size(12.0).color(if blank_open { warn } else { weak })).truncate().selectable(false));
                            });
                            if show {
                                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    let tint = RichText::new;
                                    if style::named(
                                        ui.add(egui::Button::new(tint(ic::TRASH)).small().min_size(Vec2::new(26.0, 22.0))).on_hover_text("從清單刪除（在下一次修改之前可以復原，Delete 鍵）"),
                                        "從清單刪除（可以復原，Delete 鍵）",
                                    )
                                    .clicked()
                                    {
                                        act = Some(ListAct::Delete(vec![i]));
                                    }
                                    if style::named(
                                        ui.add_enabled(i + 1 < n, egui::Button::new(tint(ic::ARROW_DOWN)).small().min_size(Vec2::new(26.0, 22.0))).on_hover_text("往後（Alt+↓）"),
                                        "往後（Alt+↓）",
                                    )
                                    .clicked()
                                    {
                                        act = Some(ListAct::Move(i, i + 1));
                                    }
                                    if style::named(
                                        ui.add_enabled(i > 0, egui::Button::new(tint(ic::ARROW_UP)).small().min_size(Vec2::new(26.0, 22.0))).on_hover_text("往前（Alt+↑）"),
                                        "往前（Alt+↑）",
                                    )
                                    .clicked()
                                    {
                                        act = Some(ListAct::Move(i, i - 1));
                                    }
                                });
                            }
                        });
                    });
                });
                let r = row.response;
                r.context_menu(|ui| {
                    if ui.add_enabled(i > 0, egui::Button::new(format!("{} 移到最前", ic::ARROW_LINE_UP))).clicked() {
                        act = Some(ListAct::Move(i, 0));
                        ui.close();
                    }
                    if ui.add_enabled(i > 0, egui::Button::new(format!("{} 往前", ic::ARROW_UP))).clicked() {
                        act = Some(ListAct::Move(i, i - 1));
                        ui.close();
                    }
                    if ui.add_enabled(i + 1 < n, egui::Button::new(format!("{} 往後", ic::ARROW_DOWN))).clicked() {
                        act = Some(ListAct::Move(i, i + 1));
                        ui.close();
                    }
                    if ui.add_enabled(i + 1 < n, egui::Button::new(format!("{} 移到最後", ic::ARROW_LINE_DOWN))).clicked() {
                        act = Some(ListAct::Move(i, n - 1));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(RichText::new(format!("{} 刪除", ic::TRASH)).color(ui.visuals().error_fg_color)).clicked() {
                        act = Some(ListAct::Delete(vec![i]));
                        ui.close();
                    }
                });
                if r.clicked() {
                    clicked = Some(i);
                }
                if r.drag_started() {
                    self.ui_covers.drag = Some(i);
                    clicked = Some(i);
                }
                if r.hovered() && self.ui_covers.drag.is_none() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
                rects.push(r.rect);
            }
            // while dragging, show where the row will land
            if let (Some(from), Some(p)) = (self.ui_covers.drag, pointer) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                let to = drop_index(&rects, p.y);
                if to != from && to != from + 1 {
                    let y = if to < rects.len() { rects[to].top() - 2.0 } else { rects.last().map(|r| r.bottom() + 2.0).unwrap_or(0.0) };
                    let x = rects.first().map(|r| r.x_range()).unwrap_or(ui.max_rect().x_range());
                    ui.painter().hline(x, y, Stroke::new(2.5, acc));
                }
                // near the top or bottom edge the list scrolls by itself, so a row can go a long way
                let clip = ui.clip_rect();
                let edge = 36.0;
                if p.y < clip.top() + edge {
                    ui.scroll_with_delta(Vec2::new(0.0, (clip.top() + edge - p.y).min(edge) * 0.5));
                    ui.ctx().request_repaint();
                } else if p.y > clip.bottom() - edge {
                    ui.scroll_with_delta(Vec2::new(0.0, -(p.y - (clip.bottom() - edge)).min(edge) * 0.5));
                    ui.ctx().request_repaint();
                }
                if released {
                    let to = drop_index(&rects, p.y);
                    self.ui_covers.drag = None;
                    if to != from && to != from + 1 {
                        act = Some(ListAct::Move(from, if to > from { to - 1 } else { to }));
                    }
                }
            } else if released {
                self.ui_covers.drag = None;
            }
        });
        let _ = scroll;
        if let Some((i, t)) = tick_change {
            if t {
                self.ui_covers.ticked.insert(i);
            } else {
                self.ui_covers.ticked.remove(&i);
            }
        }
        if let Some(i) = clicked {
            if self.ui_covers.sel != i {
                self.ui_covers.scroll_paper = true;
            }
            self.ui_covers.sel = i;
        }
        // keyboard, only while nothing is being typed: Alt+↑↓ moves the picked client, Delete removes
        // the ticked ones (or the picked one), Ctrl+Z puts the last move or delete back
        let typing = ui.ctx().memory(|m| m.focused().is_some());
        if !typing && act.is_none() && n > 0 {
            let (up, down, del, undo) = ui.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp),
                    i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Delete),
                    i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z),
                )
            });
            let s = self.ui_covers.sel.min(n - 1);
            if up && s > 0 {
                act = Some(ListAct::Move(s, s - 1));
            } else if down && s + 1 < n {
                act = Some(ListAct::Move(s, s + 1));
            } else if del {
                let list: Vec<usize> = if self.ui_covers.ticked.is_empty() { vec![s] } else { self.ui_covers.ticked.iter().copied().collect() };
                act = Some(ListAct::Delete(list));
            } else if undo {
                act = Some(ListAct::Undo);
            }
        }
        if let Some(a) = act {
            self.list_act(a);
        }
    }

    /// Moves, deletes or undoes in the list; every change is saved at once and can be undone once.
    pub(super) fn list_act(&mut self, a: ListAct) {
        let n = self.covers.list.len();
        match a {
            ListAct::Move(from, to) if from < n && to < n && from != to => {
                let e = self.covers.list.remove(from);
                self.covers.list.insert(to, e);
                self.ui_covers.undo = Some(CoverUndo::Moved { label: format!("「{}」的移動", self.cover_name(to)), from, to });
                self.ui_covers.sel = to;
                self.ui_covers.ticked.clear();
                self.ui_covers.scroll_paper = true;
                self.store_covers();
            }
            ListAct::Delete(mut list) => {
                list.retain(|&i| i < n);
                list.sort_unstable();
                list.dedup();
                if list.is_empty() {
                    return;
                }
                let names: Vec<String> = list.iter().map(|&i| self.cover_name(i)).collect();
                let label = if list.len() == 1 { format!("刪除「{}」", names[0]) } else { format!("刪除 {} 家", list.len()) };
                let mut gone: Vec<(usize, CoverEntry)> = Vec::new();
                for &i in list.iter().rev() {
                    gone.push((i, self.covers.list.remove(i)));
                }
                gone.reverse();
                self.ui_covers.undo = Some(CoverUndo::Deleted { label: label.clone(), items: gone });
                self.ui_covers.ticked.clear();
                self.ui_covers.sel = list[0].min(self.covers.list.len().saturating_sub(1));
                self.store_covers();
                self.toast(format!("已{label}，在下一次修改之前按「復原」可以拿回來"));
            }
            ListAct::Undo => {
                // reverses only that one step; everything else in the list stays as it is now
                let label = match self.ui_covers.undo.take() {
                    Some(CoverUndo::Moved { label, from, to }) if to < n && from < n => {
                        let e = self.covers.list.remove(to);
                        self.covers.list.insert(from, e);
                        self.ui_covers.sel = from;
                        label
                    }
                    Some(CoverUndo::Deleted { label, items }) => {
                        let first = items.first().map(|x| x.0).unwrap_or(0);
                        for (i, e) in items {
                            let at = i.min(self.covers.list.len());
                            self.covers.list.insert(at, e);
                        }
                        self.ui_covers.sel = first.min(self.covers.list.len().saturating_sub(1));
                        label
                    }
                    _ => return,
                };
                self.ui_covers.ticked.clear();
                self.ui_covers.scroll_paper = true;
                self.store_covers();
                self.toast(format!("已復原：{label}"));
            }
            ListAct::Move(..) => {}
        }
    }

    fn cover_name(&self, i: usize) -> String {
        let id = &self.covers.list[i].id;
        self.clients.get(id).map(|c| c.short.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| id.clone())
    }

    /// The Word page holding the picked client, drawn like paper; the yellow fields can be typed in.
    fn paper_page(&mut self, ui: &mut Ui) {
        let page = self.ui_covers.sel / 3;
        let n = self.covers.list.len();
        // the page fits the space left, with its edge visible all round
        let width = (ui.available_width() - 2.0 * 26.0 - 28.0).clamp(400.0, 760.0);
        // a narrow page shrinks its text with it, so every word stays inside its box
        let k = (width / 740.0).min(1.0);
        ui.label(RichText::new(format!("第 {} 頁，共 {} 頁　黃色的格子可以直接打字，改完自動存", page + 1, n.div_ceil(3))).size(12.0).weak());
        ui.add_space(4.0);
        let mut edits = Edits::default();
        let mut pick = None;
        ui.add_space(2.0);
        ui.scope(|ui| {
            ui.spacing_mut().indent = 0.0;
            // a shrunken page keeps its proportions: the gaps shrink with the text
            ui.spacing_mut().item_spacing *= k.max(0.5);
            ui.spacing_mut().interact_size.y *= k.max(0.6);
            ui.style_mut().visuals = egui::Visuals::light(); // only this page, not the whole window
            ui.style_mut().visuals.override_text_color = Some(INK);
            egui::Frame::new()
                .fill(PAPER)
                .stroke(Stroke::new(1.0, Color32::from_gray(200)))
                .shadow(egui::epaint::Shadow { offset: [0, 3], blur: 12, spread: 0, color: Color32::from_black_alpha(40) })
                .inner_margin(egui::Margin::symmetric(26, 18))
                .outer_margin(egui::Margin { left: 6, right: 10, top: 2, bottom: 12 })
                .show(ui, |ui| {
                    ui.set_width(width);
                    for i in page * 3..(page * 3 + 3).min(n) {
                        if i > page * 3 {
                            dashed(ui, width);
                        }
                        if self.paper_block(ui, i, width, k, &mut edits) {
                            pick = Some(i);
                        }
                    }
                });
        });
        if let Some(i) = pick {
            self.ui_covers.sel = i;
        }
        if edits.cover {
            self.save_covers();
        } else if edits.filled {
            self.store_covers();
        }
        if edits.client
            && let Err(e) = self.clients.save()
        {
            self.warn(format!("客戶設定存不進去：{e}"));
        }
    }

    fn paper_block(&mut self, ui: &mut Ui, i: usize, width: f32, k: f32, edits: &mut Edits) -> bool {
        let selected = self.ui_covers.sel == i;
        let id = self.covers.list[i].id.clone();
        let (dy, dm) = crate::docx::period_text(&CoverEntry { label_year: String::new(), label_months: String::new(), ..self.covers.list[i].clone() });
        let start = ui.cursor().min;
        // 年度 / 月份 title
        ui.horizontal(|ui| {
            let used = (3.0 * 46.0 + 260.0) * k;
            ui.add_space(((width - used) / 2.0).max(0.0));
            let e = &mut self.covers.list[i];
            // the year and months print, so an empty box gets the value it will print, but only once
            // the box is not being typed in: clearing it to type a new value is left alone
            let ry = field(ui, &mut e.label_year, &dy, 46.0 * k, 15.0 * k, "年度");
            edits.cover |= ry.changed();
            ui.label(RichText::new("年").size(15.0 * k).strong());
            let rm = field(ui, &mut e.label_months, &dm, 62.0 * k, 15.0 * k, "月份期間");
            edits.cover |= rm.changed();
            for (r, v, d) in [(&ry, &mut e.label_year, &dy), (&rm, &mut e.label_months, &dm)] {
                if v.trim().is_empty() && !r.has_focus() && !d.is_empty() {
                    *v = d.clone();
                    edits.filled = true;
                }
            }
            ui.label(RichText::new("月份統一發票證明單").size(15.0 * k).strong());
        });
        // 簡稱 #代號
        ui.horizontal(|ui| {
            let suggest = self.clients.get(&id).map(|c| cover::suggest_short(&c.name)).filter(|s| !s.is_empty()).unwrap_or_else(|| "簡稱".into());
            let c = self.client_mut(&id);
            let size = fit_size(&c.short, width * 0.62, 19.0 * k, 10.0 * k);
            edits.client |= field(ui, &mut c.short, &suggest, width * 0.62, size, "客戶簡稱").changed();
            ui.label(RichText::new("#").size(17.0 * k).strong());
            let missing = c.code.trim().is_empty();
            edits.client |= field(ui, &mut c.code, "代號", 86.0 * k, 17.0 * k, "客戶代號").changed();
            if missing {
                ui.label(RichText::new(format!("{} 缺代號", ic::WARNING)).size(12.0 * k).color(MISSING));
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("統一編號：").size(13.5 * k));
            ui.label(RichText::new(&id).size(13.5 * k).strong());
        });
        ui.add_space(4.0);
        // the two tables side by side
        // each table gets a fixed place on the page, whatever the other one holds, so every
        // client's 張數 table starts at the same x
        {
            let e = &self.covers.list[i];
            let row_h = 21.0 * k;
            let range_rows = 1 + e.used.len().max(1) + e.blank.len().max(1);
            let amount_rows = 4
                + (e.has_sales && e.sales.zero_count > 0) as usize
                + (e.has_sales && e.sales.exempt_count > 0) as usize
                + (e.has_purchase && e.in_yes.zero_count + e.in_no.zero_count > 0) as usize
                + (e.has_purchase && e.in_yes.exempt_count + e.in_no.exempt_count > 0) as usize;
            // the 零稅率 / 免稅 rows are a little lower, so the page keeps its shape
            let amount_h = if amount_rows > 4 { 16.0 * k * amount_rows as f32 } else { row_h * 4.0 };
            let h = (row_h * range_rows.max(4) as f32).max(amount_h);
            let (area, _) = ui.allocate_exact_size(Vec2::new(width, h), Sense::hover());
            let left = Rect::from_min_size(area.min, Vec2::new(width * 0.43, h));
            let right = Rect::from_min_size(Pos2::new(area.left() + width * 0.46, area.top()), Vec2::new(width * 0.54, h));
            ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| self.range_table(ui, i, width * 0.43, k, edits));
            ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| amount_table(ui, &self.covers.list[i], width * 0.54, k));
        }
        ui.add_space(6.0);
        // stamp boxes
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 46.0 * k), Sense::hover());
        let p = ui.painter();
        p.rect_stroke(rect, 0.0, Stroke::new(1.6, INK), egui::StrokeKind::Inside);
        let head_h = 18.0 * k;
        p.hline(rect.x_range(), rect.top() + head_h, Stroke::new(1.0, INK));
        for (q, t) in ["分", "算", "客自", "登銷", "登進"].iter().enumerate() {
            let x0 = rect.left() + rect.width() * q as f32 / 5.0;
            if q > 0 {
                p.vline(x0, rect.y_range(), Stroke::new(1.0, INK));
            }
            p.text(Pos2::new(x0 + rect.width() / 10.0, rect.top() + head_h / 2.0), egui::Align2::CENTER_CENTER, t, egui::FontId::proportional(13.0 * k), INK);
        }
        ui.add_space(4.0);
        // 備註: the client's (every period) and this period's
        ui.horizontal(|ui| {
            ui.label(RichText::new("備註：").size(13.5 * k).strong());
            let c = self.client_mut(&id);
            edits.client |= field(ui, &mut c.note, "客戶備註，每期都印（例如 自繳）", width * 0.38, 12.5 * k, "客戶備註").changed();
            ui.label(RichText::new("；").size(13.5 * k));
            let e = &mut self.covers.list[i];
            edits.cover |= field(ui, &mut e.note, "這期的備註", width * 0.40, 12.5 * k, "這期的備註").changed();
        });
        let rect = Rect::from_min_max(start, Pos2::new(start.x + width, ui.cursor().min.y));
        if selected {
            ui.painter().vline(rect.left() - 12.0, rect.y_range(), Stroke::new(3.0, style::accent(false)));
            if self.ui_covers.scroll_paper {
                self.ui_covers.scroll_paper = false;
                ui.scroll_to_rect(rect, Some(Align::TOP));
            }
        }
        // a click anywhere on the block picks it; checked without a widget so the text boxes keep their clicks
        ui.rect_contains_pointer(rect) && ui.input(|inp| inp.pointer.primary_clicked())
    }

    /// 電子發票｜字軌｜起號｜迄號, with each blank range's 迄號 typed in place.
    fn range_table(&mut self, ui: &mut Ui, i: usize, width: f32, k: f32, edits: &mut Edits) {
        let cols = [0.22, 0.14, 0.32, 0.32];
        let row_h = 21.0 * k;
        let e = &mut self.covers.list[i];
        let used: Vec<(String, String, String)> = e.used.iter().map(|r| (r.track.clone(), r.from.clone(), r.to.clone())).collect();
        let n_rows = 1 + used.len().max(1) + e.blank.len().max(1);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, row_h * n_rows as f32), Sense::hover());
        let xs: Vec<f32> = cols
            .iter()
            .scan(rect.left(), |x, w| {
                let a = *x;
                *x += w * width;
                Some(a)
            })
            .collect();
        grid_lines(ui, rect, &xs, row_h, n_rows);
        let p = ui.painter().clone();
        let font = egui::FontId::proportional(12.5 * k);
        let cell = |r: usize, c: usize| Rect::from_min_size(Pos2::new(xs[c], rect.top() + r as f32 * row_h), Vec2::new(cols[c] * width, row_h));
        for (c, t) in ["電子發票", "字軌", "起號", "迄號"].iter().enumerate() {
            p.text(cell(0, c).center(), egui::Align2::CENTER_CENTER, t, egui::FontId::proportional(12.5 * k), INK);
        }
        let mut r = 1;
        if used.is_empty() {
            p.text(cell(r, 0).center(), egui::Align2::CENTER_CENTER, "使用", font.clone(), INK);
            r += 1;
        }
        for (t, f, to) in &used {
            for (c, s) in ["使用", t.as_str(), f.as_str(), to.as_str()].iter().enumerate() {
                p.text(cell(r, c).center(), egui::Align2::CENTER_CENTER, *s, font.clone(), INK);
            }
            r += 1;
        }
        if e.blank.is_empty() {
            p.text(cell(r, 0).center(), egui::Align2::CENTER_CENTER, "空白", font.clone(), INK);
        }
        for b in e.blank.iter_mut() {
            for (c, s) in ["空白", b.track.as_str(), b.from.as_str()].iter().enumerate() {
                p.text(cell(r, c).center(), egui::Align2::CENTER_CENTER, *s, font.clone(), INK);
            }
            let bad = {
                let t = b.to.trim();
                !t.is_empty() && (t.len() != 8 || !t.chars().all(|x| x.is_ascii_digit()) || t < b.from.as_str())
            };
            let area = cell(r, 3).shrink2(Vec2::new(2.0, 2.0));
            let resp = ui
                .scope(|ui| {
                    ui.spacing_mut().interact_size.y = area.height();
                    ui.put(
                        area,
                        egui::TextEdit::singleline(&mut b.to)
                            .hint_text(RichText::new("迄號").size(11.5 * k).color(Color32::from_gray(107)))
                            .background_color(if bad { Color32::from_rgb(0xFF, 0xDD, 0xD8) } else { FIELD })
                            .align(egui::Align2::CENTER_CENTER)
                            .font(egui::FontId::proportional(11.5 * k))
                            .margin(egui::Margin::ZERO)
                            .desired_width(area.width()),
                    )
                })
                .inner;
            let bi = r;
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, format!("空白迄號 {}", bi + 1)));
            if resp.changed() {
                edits.cover = true;
            }
            if bad {
                resp.on_hover_text("迄號要 8 碼數字，而且不能小於起號");
            }
            r += 1;
        }
    }
}

/// 張數｜未稅｜稅額｜含稅 for 銷項, 進項可扣, 進項不可扣, plus 零稅率 and 免稅 rows when there are
/// any, the same rows as the Word file. The rows share the box, as they do there.
fn amount_table(ui: &mut Ui, e: &CoverEntry, width: f32, k: f32) {
    let cols = [0.22, 0.12, 0.23, 0.19, 0.24];
    let sums = |s: &crate::cover::Sums| Some([s.count.to_string(), fmt_money(s.untaxed), fmt_money(s.tax), fmt_money(s.total)]);
    let part = |n: usize, v: i64| Some([n.to_string(), fmt_money(v), "—".to_string(), fmt_money(v)]);
    let split = e.sales.zero_count + e.sales.exempt_count > 0;
    let mut rows: Vec<(&str, Option<[String; 4]>)> = vec![(if split { "銷項應稅" } else { "銷項" }, if e.has_sales { sums(&e.sales) } else { None })];
    if e.has_sales && e.sales.zero_count > 0 {
        rows.push(("銷項零稅率", part(e.sales.zero_count, e.sales.zero)));
    }
    if e.has_sales && e.sales.exempt_count > 0 {
        rows.push(("銷項免稅", part(e.sales.exempt_count, e.sales.exempt)));
    }
    rows.push(("進項可扣", if e.has_purchase { sums(&e.in_yes) } else { None }));
    rows.push(("進項不可扣", if e.has_purchase { sums(&e.in_no) } else { None }));
    let (pzn, pen) = (e.in_yes.zero_count + e.in_no.zero_count, e.in_yes.exempt_count + e.in_no.exempt_count);
    if e.has_purchase && pzn > 0 {
        rows.push(("進項零稅率", part(pzn, e.in_yes.zero + e.in_no.zero)));
    }
    if e.has_purchase && pen > 0 {
        rows.push(("進項免稅", part(pen, e.in_yes.exempt + e.in_no.exempt)));
    }
    let n = rows.len() + 1;
    let row_h = if n > 4 { 16.0 * k } else { 21.0 * k };
    let fs = if n > 4 { 11.0 * k } else { 12.5 * k };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, row_h * n as f32), Sense::hover());
    let xs: Vec<f32> = cols
        .iter()
        .scan(rect.left(), |x, w| {
            let a = *x;
            *x += w * width;
            Some(a)
        })
        .collect();
    grid_lines(ui, rect, &xs, row_h, n);
    let p = ui.painter();
    let cell = |r: usize, c: usize| Rect::from_min_size(Pos2::new(xs[c], rect.top() + r as f32 * row_h), Vec2::new(cols[c] * width, row_h));
    for (c, t) in ["", "張數", "未稅", "稅額", "含稅"].iter().enumerate() {
        p.text(cell(0, c).center(), egui::Align2::CENTER_CENTER, t, egui::FontId::proportional(fs), INK);
    }
    for (q, (lab, vals)) in rows.iter().enumerate() {
        let r = q + 1;
        let lc = cell(r, 0);
        let mut ls = fs;
        while ls > 7.0 && lab.chars().count() as f32 * ls > lc.width() - 6.0 {
            ls -= 0.5;
        }
        p.text(lc.center(), egui::Align2::CENTER_CENTER, *lab, egui::FontId::proportional(ls), INK);
        let Some(vals) = vals else { continue };
        for (c, v) in vals.iter().enumerate() {
            let cr = cell(r, c + 1);
            // shrink long amounts so they stay inside the box, as in the Word file
            let mut size = fs;
            let avail = cr.width() - 6.0;
            while size > 7.0 && v.chars().count() as f32 * size * 0.55 > avail {
                size -= 0.5;
            }
            p.text(Pos2::new(cr.right() - 3.0, cr.center().y), egui::Align2::RIGHT_CENTER, v, egui::FontId::proportional(size), INK);
        }
    }
}

fn grid_lines(ui: &Ui, rect: Rect, xs: &[f32], row_h: f32, rows: usize) {
    let p = ui.painter();
    let s = Stroke::new(1.0, RULE);
    p.rect_stroke(rect, 0.0, s, egui::StrokeKind::Inside);
    for r in 1..rows {
        p.hline(rect.x_range(), rect.top() + r as f32 * row_h, s);
    }
    for &x in &xs[1..] {
        p.vline(x, rect.y_range(), s);
    }
}

fn dashed(ui: &mut Ui, width: f32) {
    ui.add_space(8.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    let mut x = rect.left();
    while x < rect.right() {
        ui.painter().hline(x..=(x + 6.0).min(rect.right()), rect.center().y, Stroke::new(1.0, Color32::from_gray(120)));
        x += 11.0;
    }
    ui.add_space(8.0);
}

/// A text box on the paper: yellow while it can be typed in, paler once it holds text. Its
/// height follows the type size, and the text sits centred on the line of the words beside it.
fn field(ui: &mut Ui, s: &mut String, hint: &str, width: f32, size: f32, name: &str) -> egui::Response {
    let empty = s.trim().is_empty();
    let h = (size * 1.45).round();
    let r = ui
        .scope(|ui| {
            ui.spacing_mut().interact_size.y = h;
            ui.add_sized(
                Vec2::new(width, h),
                egui::TextEdit::singleline(s)
                    .hint_text(RichText::new(hint).size(size).color(Color32::from_gray(107)))
                    .font(egui::FontId::proportional(size))
                    .align(egui::Align2::LEFT_CENTER)
                    .background_color(if empty { FIELD } else { Color32::from_rgba_unmultiplied(0xFF, 0xF6, 0xD8, 90) })
                    .margin(egui::Margin::symmetric(3, 0)),
            )
        })
        .inner;
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
    r
}

/// Type size that keeps `s` inside `width`, as the Word file does (CJK one em, others half).
fn fit_size(s: &str, width: f32, start: f32, min: f32) -> f32 {
    let em: f32 = s.chars().map(|c| if c.is_ascii() { 0.55 } else { 1.0 }).sum();
    if em <= 0.0 {
        return start;
    }
    ((width - 10.0) / em).clamp(min, start)
}

/// Where a dragged row lands: before the first row whose middle is below the pointer.
fn drop_index(rects: &[Rect], y: f32) -> usize {
    rects.iter().position(|r| y < r.center().y).unwrap_or(rects.len())
}

impl App {
    /// Before the Word export: name the clients without #代號 and offer to fill them first.
    fn missing_dialog(&mut self, ctx: &egui::Context) {
        if !self.ui_covers.missing_ask {
            return;
        }
        let missing = self.missing_codes();
        if missing.is_empty() {
            self.ui_covers.missing_ask = false;
            return;
        }
        let mut act: Option<bool> = None;
        let modal = egui::Modal::new(egui::Id::NULL.with("missing_codes")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(RichText::new(format!("{} {} 家還沒有代號", ic::WARNING, missing.len())).size(17.0).strong());
            let names: Vec<String> = missing.iter().take(12).map(|(_, n)| n.clone()).collect();
            let more = if missing.len() > 12 { format!(" 等 {} 家", missing.len()) } else { String::new() };
            ui.label(format!("{}{more}", names.join("、")));
            ui.label(RichText::new("沒有代號的，Word 標題只會印簡稱。").size(12.0).weak());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if style::primary(ui, "先去補代號").clicked() {
                    act = Some(false);
                }
                if ui.button("照樣匯出").clicked() {
                    act = Some(true);
                }
            });
        });
        if modal.should_close() && act.is_none() {
            self.ui_covers.missing_ask = false;
        }
        match act {
            Some(true) => {
                self.ui_covers.missing_ask = false;
                self.export_word();
            }
            Some(false) => {
                self.ui_covers.missing_ask = false;
                self.ui_covers.sel = missing[0].0;
                self.ui_covers.scroll_paper = true;
            }
            None => {}
        }
    }
}

/// One change to the 封面清單 order.
pub(super) enum ListAct {
    /// from, to (positions after the move)
    Move(usize, usize),
    Delete(Vec<usize>),
    Undo,
}

/// The one step 復原 can reverse.
pub(super) enum CoverUndo {
    Moved { label: String, from: usize, to: usize },
    Deleted { label: String, items: Vec<(usize, CoverEntry)> },
}

impl CoverUndo {
    pub(super) fn label(&self) -> &str {
        match self {
            CoverUndo::Moved { label, .. } | CoverUndo::Deleted { label, .. } => label,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::drop_index;
    use eframe::egui::{Pos2, Rect};

    #[test]
    fn drop_positions() {
        let rects: Vec<Rect> = (0..4).map(|i| Rect::from_min_max(Pos2::new(0.0, i as f32 * 10.0), Pos2::new(10.0, i as f32 * 10.0 + 10.0))).collect();
        assert_eq!(drop_index(&rects, -5.0), 0);
        assert_eq!(drop_index(&rects, 4.0), 0);
        assert_eq!(drop_index(&rects, 6.0), 1);
        assert_eq!(drop_index(&rects, 26.0), 3);
        assert_eq!(drop_index(&rects, 99.0), 4);
    }
}
