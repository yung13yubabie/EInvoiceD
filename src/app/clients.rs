//! 客戶設定 and 封面清單 screens.

use super::*;
use crate::cover::{self, Client, CoverEntry};

#[derive(Default)]
pub struct ClientsUi {
    search: String,
    /// index in the list being edited, and the edit copy (saved on 儲存)
    edit: Option<(Option<usize>, Client)>, // (index or new, the edit copy)
    confirm_delete: bool,
}

#[derive(Default)]
pub struct CoversUi {
    confirm_manual: bool,
    confirm_delete: Option<usize>,
    all_year: String,
    all_months: String,
}


impl App {
    /// When the uploaded data names a client the list doesn't have, add it from the data.
    pub(super) fn note_client_from_data(&mut self) {
        let id = self.subject();
        if !crate::tin::is_8_digits(&id) || self.clients.get(&id).is_some() {
            return;
        }
        let mut name = cover::name_in_data(&id, self.sales_ds.as_ref().map(|l| &l.ds), self.purchase_ds.as_ref().map(|l| &l.ds));
        if name.is_empty() {
            if let Some(e) = self.db.as_ref().and_then(|d| d.get(&id)) {
                name = e.name.to_string();
            }
        }
        if self.clients.ensure(&id, &name) {
            match self.clients.save() {
                Ok(()) => self.toast(format!("客戶設定新增 {id} {name}，簡稱和代號可以在「客戶設定」改")),
                Err(e) => self.warn(format!("客戶設定存不進去：{e}")),
            }
        }
    }

    /// The cover entry for what is loaded now, with the final 進項 classes.
    pub(super) fn current_cover(&self) -> Option<CoverEntry> {
        let id = self.subject();
        if id.is_empty() {
            return None;
        }
        let sales = self.sales_ds.as_ref().and_then(|l| l.sales.as_ref().map(|r| (&l.ds, r)));
        let cats: Vec<Option<Cat>> = match &self.purchase_ds {
            Some(l) => l.judges.iter().zip(&self.finals).map(|(j, f)| j.included.then_some(f.cat)).collect(),
            None => Vec::new(),
        };
        let purchase = self.purchase_ds.as_ref().map(|l| (&l.ds, cats.as_slice()));
        cover::build_entry(&id, sales, purchase)
    }

    pub(super) fn clients_tab(&mut self, ui: &mut Ui) {
        self.header(ui, ic::ADDRESS_BOOK, "客戶設定");
        ui.label(RichText::new("封面上的簡稱、#代號和備註（例如 自繳、403直扣法）在這裡設定。匯入發票時，資料裡有的客戶會自動加進來，沒有的按「新增客戶」。").weak());
        ui.add_space(6.0);
        let mut start_edit: Option<(Option<usize>, Client)> = None;
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.ui_clients.search).hint_text(format!("{} 統編、簡稱、代號、名稱", ic::MAGNIFYING_GLASS)).desired_width(240.0));
            if style::primary(ui, &format!("{} 新增客戶", ic::PLUS)).clicked() {
                let id = self.subject();
                let id = if crate::tin::is_8_digits(&id) && self.clients.get(&id).is_none() { id } else { String::new() };
                start_edit = Some((None, Client { id, ..Default::default() }));
            }
            ui.label(RichText::new(format!("共 {} 家", self.clients.list.len())).weak());
        });
        let q = self.ui_clients.search.trim().to_string();
        let rows: Vec<usize> = (0..self.clients.list.len())
            .filter(|&i| {
                let c = &self.clients.list[i];
                q.is_empty() || c.id.contains(&q) || c.short.contains(&q) || c.code.contains(&q) || c.name.contains(&q) || c.note.contains(&q)
            })
            .collect();
        let editing = self.ui_clients.edit.as_ref().and_then(|e| e.0);
        let h = if self.ui_clients.edit.is_some() { (ui.available_height() * 0.5).max(150.0) } else { ui.available_height() };
        let list = &self.clients.list;
        let mut click = None;
        egui::ScrollArea::horizontal().id_salt("clients_h").show(ui, |ui| {
            TableBuilder::new(ui)
                .id_salt("clients_table")
                .striped(true)
                .resizable(true)
                .sense(egui::Sense::click())
                .max_scroll_height(h)
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::auto().at_least(90.0))
                .column(Column::initial(120.0).at_least(70.0).clip(true))
                .column(Column::auto().at_least(70.0))
                .column(Column::initial(220.0).at_least(90.0).clip(true))
                .column(Column::remainder().at_least(160.0).clip(true))
                .header(26.0, |mut hd| {
                    for t in ["統編", "簡稱", "代號", "名稱", "備註（例如 自繳、403直扣法）"] {
                        hd.col(|ui| {
                            ui.strong(t);
                        });
                    }
                })
                .body(|body| {
                    body.rows(26.0, rows.len(), |mut row| {
                        let i = rows[row.index()];
                        let c = &list[i];
                        row.set_selected(editing == Some(i));
                        row.col(|ui| {
                            ui.monospace(&c.id);
                        });
                        row.col(|ui| {
                            ui.label(&c.short);
                        });
                        row.col(|ui| {
                            ui.label(&c.code);
                        });
                        row.col(|ui| {
                            ui.label(&c.name);
                        });
                        row.col(|ui| {
                            ui.label(RichText::new(&c.note).weak());
                        });
                        if row.response().clicked() {
                            click = Some(i);
                        }
                    });
                });
        });
        if let Some(i) = click {
            start_edit = Some((Some(i), self.clients.list[i].clone()));
        }
        if let Some((i, c)) = start_edit {
            self.ui_clients.edit = Some((i, c));
            self.ui_clients.confirm_delete = false;
        }
        let Some((idx, mut c)) = self.ui_clients.edit.take() else { return };
        ui.separator();
        ui.label(RichText::new(if idx.is_some() { "編輯客戶" } else { "新增客戶" }).size(16.0).strong());
        let db_name = self.db.as_ref().and_then(|d| d.get(c.id.trim())).map(|e| e.name.to_string());
        egui::Grid::new("client_form").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("統編");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut c.id).desired_width(120.0).hint_text("8 碼"));
                let id = c.id.trim();
                if !id.is_empty() && !crate::tin::checksum_ok(id) {
                    ui.label(RichText::new(format!("{} 檢查碼不對", ic::WARNING)).color(ui.visuals().warn_fg_color));
                } else if let Some(n) = &db_name {
                    if c.name.trim().is_empty() && ui.small_button(format!("用統編資料庫的名稱：{n}")).clicked() {
                        c.name = n.clone();
                        if c.short.trim().is_empty() {
                            c.short = cover::suggest_short(n);
                        }
                    }
                }
            });
            ui.end_row();
            ui.label("簡稱");
            ui.add(egui::TextEdit::singleline(&mut c.short).desired_width(240.0));
            ui.end_row();
            ui.label("代號");
            ui.add(egui::TextEdit::singleline(&mut c.code).desired_width(120.0).hint_text("例如 1234"));
            ui.end_row();
            ui.label("名稱");
            ui.add(egui::TextEdit::singleline(&mut c.name).desired_width(320.0));
            ui.end_row();
            ui.label("備註");
            ui.add(egui::TextEdit::multiline(&mut c.note).desired_width(360.0).desired_rows(2).hint_text("例如 自繳、403直扣法，會印在每一期封面的備註"));
            ui.end_row();
        });
        let mut keep = true;
        ui.horizontal(|ui| {
            let id = c.id.trim().to_string();
            let dup = self.clients.list.iter().enumerate().any(|(k, x)| x.id == id && Some(k) != idx);
            let ok = crate::tin::is_8_digits(&id) && !dup;
            if ui.add_enabled(ok, egui::Button::new(format!("{} 儲存", ic::FLOPPY_DISK))).clicked() {
                c.id = id.clone();
                match idx {
                    Some(i) => self.clients.list[i] = c.clone(),
                    None => self.clients.list.push(c.clone()),
                }
                match self.clients.save() {
                    Ok(()) => self.toast(format!("已存 {} {}", c.id, c.short)),
                    Err(e) => self.warn(format!("存不進去：{e}")),
                }
                keep = false;
            }
            if dup {
                ui.label(RichText::new("這個統編已經在清單裡").color(ui.visuals().warn_fg_color));
            } else if !crate::tin::is_8_digits(&id) {
                ui.label(RichText::new("統編要 8 碼數字").weak());
            }
            if ui.button("取消").clicked() {
                keep = false;
            }
            if let Some(i) = idx {
                if !self.ui_clients.confirm_delete {
                    if ui.button(format!("{} 刪除", ic::TRASH)).clicked() {
                        self.ui_clients.confirm_delete = true;
                    }
                } else if ui.button(RichText::new(format!("{} 確定刪除這家", ic::TRASH)).color(ui.visuals().error_fg_color)).clicked() {
                    self.clients.list.remove(i);
                    if let Err(e) = self.clients.save() {
                        self.warn(format!("存不進去：{e}"));
                    }
                    keep = false;
                }
            }
        });
        if keep {
            self.ui_clients.edit = Some((idx, c));
        }
    }

    /// Writes the cover list to one .docx, three clients to a page.
    pub(super) fn export_word(&mut self) {
        let (y, m) = self.covers.list.first().map(crate::docx::period_text).unwrap_or_default();
        let mut d = rfd::FileDialog::new().add_filter("Word", &["docx"]).set_file_name(format!("{y}年{m}月份統一發票證明單.docx")).set_title("匯出統一發票證明單");
        if let Some(dir) = &self.cfg.last_dir {
            d = d.set_directory(dir);
        }
        let Some(mut p) = d.save_file() else { return };
        if p.extension().is_none_or(|e| e != "docx") {
            p.set_extension("docx");
        }
        match crate::docx::write_covers(&p, &self.covers.list, &self.clients) {
            Ok(w) => {
                let pages = self.covers.list.len().div_ceil(3);
                self.toast(format!("已匯出 {}：{} 家、{} 頁", p.file_name().unwrap_or_default().to_string_lossy(), self.covers.list.len(), pages));
                for x in w {
                    self.warn(x);
                }
            }
            Err(e) => self.warn(e),
        }
    }

    pub(super) fn covers_tab(&mut self, ui: &mut Ui) {
        self.header(ui, ic::FILE_TEXT, "封面清單");
        let warn = ui.visuals().warn_fg_color;
        // the client that is loaded now
        match self.current_cover() {
            None => {
                ui.label(RichText::new("匯入一家的發票檔（進銷項可以放在同一個檔）後，這裡會算出封面要的數字，按「加入封面」放進清單。").weak());
            }
            Some(e) => {
                let client = self.clients.get(&e.id).cloned();
                egui::Frame::group(ui.style()).corner_radius(8.0).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let who = match &client {
                            Some(c) if !c.short.is_empty() => format!("{} {}{}", c.short, if c.code.is_empty() { String::new() } else { format!("#{}　", c.code) }, e.id),
                            _ => e.id.clone(),
                        };
                        ui.label(RichText::new(format!("目前這家：{who}　{}", period_label(e.period))).size(16.0).strong());
                        if client.is_none() {
                            ui.label(RichText::new(format!("{} 還沒在客戶設定", ic::WARNING)).color(warn));
                            if ui.small_button("去設定").clicked() {
                                self.note_client_from_data();
                                self.tab = Tab::Clients;
                            }
                        }
                    });
                    egui::Grid::new("cover_now").num_columns(4).spacing([18.0, 4.0]).show(ui, |ui| {
                        if e.has_sales {
                            ui.label(RichText::new("銷項").weak());
                            ui.label(format!("未稅 {}", fmt_money(e.sales.untaxed)));
                            ui.label(format!("稅額 {}", fmt_money(e.sales.tax)));
                            ui.label(format!("含稅 {}", fmt_money(e.sales.total)));
                            ui.end_row();
                            ui.label(RichText::new("使用").weak());
                            ui.label(e.used.iter().map(|r| r.text()).collect::<Vec<_>>().join("、"));
                            ui.label(RichText::new("空白起").weak());
                            ui.label(e.blank.iter().map(|r| r.text()).collect::<Vec<_>>().join("、"));
                            ui.end_row();
                        }
                        if e.has_purchase {
                            ui.label(RichText::new("進項可扣").weak());
                            ui.label(format!("未稅 {}", fmt_money(e.in_yes.untaxed)));
                            ui.label(format!("稅額 {}", fmt_money(e.in_yes.tax)));
                            ui.label(format!("{} 張", e.in_yes.count));
                            ui.end_row();
                            ui.label(RichText::new("進項不可扣").weak());
                            ui.label(format!("未稅 {}", fmt_money(e.in_no.untaxed)));
                            ui.label(format!("稅額 {}", fmt_money(e.in_no.tax)));
                            ui.label(format!("{} 張", e.in_no.count));
                            ui.end_row();
                        }
                    });
                    if e.in_manual > 0 {
                        ui.label(RichText::new(format!("{} 還有 {} 張人工判斷沒分完，這幾張不會算進可扣或不可扣", ic::WARNING, e.in_manual)).color(warn));
                    }
                    let exists = self.covers.list.iter().any(|x| x.id == e.id && x.period == e.period);
                    ui.horizontal(|ui| {
                        let label = if exists { format!("{} 更新封面", ic::ARROWS_CLOCKWISE) } else { format!("{} 加入封面", ic::PLUS) };
                        let go = if e.in_manual > 0 && !self.ui_covers.confirm_manual {
                            if ui.button(label).clicked() {
                                self.ui_covers.confirm_manual = true;
                            }
                            false
                        } else if e.in_manual > 0 {
                            ui.button(RichText::new(format!("{} 人工判斷先不算，仍然加入", ic::PLUS)).color(warn)).clicked()
                        } else {
                            style::primary(ui, &label).clicked()
                        };
                        if self.ui_covers.confirm_manual && e.in_manual > 0 && ui.button("先去分人工判斷").clicked() {
                            self.ui_covers.confirm_manual = false;
                            self.pcf.set_only("判斷", [Cat::Manual.label().to_string()]);
                            self.tab = Tab::Purchase;
                        }
                        if go {
                            self.ui_covers.confirm_manual = false;
                            let mut e = e.clone();
                            e.added = jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H:%M").to_string();
                            let replaced = self.covers.upsert(e);
                            match self.covers.save() {
                                Ok(()) => self.toast(if replaced { "封面已更新，取代這家同一期的舊資料".to_string() } else { "已加入封面清單，可以上傳下一家".to_string() }),
                                Err(err) => self.warn(format!("封面清單存不進去：{err}")),
                            }
                        }
                        if exists {
                            ui.label(RichText::new("清單裡已經有這家同一期，再按會用現在的數字取代").weak());
                        }
                    });
                });
            }
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("封面清單 {} 家", self.covers.list.len())).size(16.0).strong());
            if !self.covers.list.is_empty() && style::primary(ui, &format!("{} 匯出 Word（一頁三家）", ic::FILE_DOC)).clicked() {
                self.export_word();
            }
        });
        if self.covers.list.is_empty() {
            return;
        }
        ui.label(RichText::new("空白迄號、年度、月份期間和這期的備註可以直接改，改完會自動存。順序用 ↑ ↓ 調整，就是 Word 的順序，一頁三家。").size(12.0).weak());
        let mut apply_all = false;
        ui.horizontal(|ui| {
            ui.label("全部套用：");
            ui.add(egui::TextEdit::singleline(&mut self.ui_covers.all_year).desired_width(44.0).hint_text("115"));
            ui.label("年");
            ui.add(egui::TextEdit::singleline(&mut self.ui_covers.all_months).desired_width(56.0).hint_text("9-10"));
            ui.label("月份");
            let ok = !self.ui_covers.all_year.trim().is_empty() || !self.ui_covers.all_months.trim().is_empty();
            if ui.add_enabled(ok, egui::Button::new("套用到每一家")).clicked() {
                apply_all = true;
            }
        });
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
            if let Err(e) = self.covers.save() {
                self.warn(format!("封面清單存不進去：{e}"));
            }
        }
        let mut changed = false;
        let mut action: Option<(usize, i32)> = None; // (row, -1 up / 1 down / 0 delete)
        let clients = &self.clients;
        let n = self.covers.list.len();
        let confirm = self.ui_covers.confirm_delete;
        let weak = ui.visuals().weak_text_color();
        egui::ScrollArea::vertical().id_salt("covers_list").show(ui, |ui| {
            for i in 0..n {
                let e = &mut self.covers.list[i];
                let c = clients.get(&e.id);
                egui::Frame::group(ui.style()).corner_radius(8.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let who = match c {
                            Some(c) if !c.short.is_empty() => format!("{} {}", c.short, if c.code.is_empty() { String::new() } else { format!("#{}", c.code) }),
                            _ => "（客戶設定沒有這家）".to_string(),
                        };
                        ui.label(RichText::new(format!("{}. {who}", i + 1)).strong());
                        ui.label(RichText::new(e.id.as_str()).color(weak));
                        let (dy, dm) = crate::docx::period_text(&CoverEntry { label_year: String::new(), label_months: String::new(), ..e.clone() });
                        let r1 = ui.add(egui::TextEdit::singleline(&mut e.label_year).desired_width(52.0).hint_text(dy));
                        ui.label("年");
                        let r2 = ui.add(egui::TextEdit::singleline(&mut e.label_months).desired_width(60.0).hint_text(dm));
                        ui.label("月份");
                        if r1.lost_focus() || r2.lost_focus() {
                            changed = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let del = if confirm == Some(i) { RichText::new("確定移除").color(ui.visuals().error_fg_color) } else { RichText::new(ic::TRASH) };
                            if ui.add(egui::Button::new(del).small()).on_hover_text("從清單移除").clicked() {
                                action = Some((i, 0));
                            }
                            if ui.add_enabled(i + 1 < n, egui::Button::new(ic::ARROW_DOWN).small()).on_hover_text("往後").clicked() {
                                action = Some((i, 1));
                            }
                            if ui.add_enabled(i > 0, egui::Button::new(ic::ARROW_UP).small()).on_hover_text("往前").clicked() {
                                action = Some((i, -1));
                            }
                        });
                    });
                    ui.horizontal_wrapped(|ui| {
                        if e.has_sales {
                            ui.label(format!("銷項 未稅 {}　稅額 {}　含稅 {}", fmt_money(e.sales.untaxed), fmt_money(e.sales.tax), fmt_money(e.sales.total)));
                        }
                        if e.has_purchase {
                            if e.has_sales {
                                ui.label(RichText::new("｜").color(weak));
                            }
                            ui.label(format!("進項可扣 {} / 稅 {}　不可扣 {} / 稅 {}", fmt_money(e.in_yes.untaxed), fmt_money(e.in_yes.tax), fmt_money(e.in_no.untaxed), fmt_money(e.in_no.tax)));
                            if e.in_manual > 0 {
                                ui.label(RichText::new(format!("{} 人工 {} 張沒算", ic::WARNING, e.in_manual)).color(warn));
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if !e.used.is_empty() {
                            ui.label(format!("使用 {}", e.used.iter().map(|r| r.text()).collect::<Vec<_>>().join("、")));
                        }
                        for b in e.blank.iter_mut() {
                            ui.label(format!("空白 {}{}～{}", b.track, b.from, b.track));
                            let r = ui.add(egui::TextEdit::singleline(&mut b.to).desired_width(84.0).hint_text("迄號 8 碼"));
                            if r.lost_focus() || (r.changed() && b.to.len() == 8) {
                                changed = true;
                            }
                            let t = b.to.trim();
                            if !t.is_empty() && (t.len() != 8 || !t.chars().all(|x| x.is_ascii_digit()) || t < b.from.as_str()) {
                                ui.label(RichText::new("迄號要 8 碼數字，而且不能小於起號").color(warn));
                            }
                        }
                        ui.label("備註");
                        let r = ui.add(egui::TextEdit::singleline(&mut e.note).desired_width(260.0));
                        if r.lost_focus() {
                            changed = true;
                        }
                    });
                });
                ui.add_space(4.0);
            }
        });
        if let Some((i, a)) = action {
            match a {
                -1 => self.covers.list.swap(i, i - 1),
                1 => self.covers.list.swap(i, i + 1),
                _ if self.ui_covers.confirm_delete == Some(i) => {
                    self.covers.list.remove(i);
                    self.ui_covers.confirm_delete = None;
                }
                _ => self.ui_covers.confirm_delete = Some(i),
            }
            if a != 0 || self.ui_covers.confirm_delete.is_none() {
                changed = true;
            }
        }
        if changed {
            if let Err(e) = self.covers.save() {
                self.warn(format!("封面清單存不進去：{e}"));
            }
        }
    }
}
