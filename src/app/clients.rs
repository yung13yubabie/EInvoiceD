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
    pub(super) confirm_manual: bool,
    pub(super) all_year: String,
    pub(super) all_months: String,
    /// the client picked in the list; its page shows in the preview
    pub(super) sel: usize,
    /// row being dragged in the list
    pub(super) drag: Option<usize>,
    /// asked before export: some clients have no #代號
    pub(super) missing_ask: bool,
    /// scroll the paper to the picked client on the next frame
    pub(super) scroll_paper: bool,
    /// clients ticked for deleting several at once
    pub(super) ticked: std::collections::BTreeSet<usize>,
    /// the last move or delete, so 復原 can reverse that one step; any other change to the list
    /// (typing on the paper, 加入封面, 全部套用) clears it
    pub(super) undo: Option<super::covers::CoverUndo>,
}

impl App {
    /// When the uploaded data names a client the list doesn't have, add it from the data.
    pub(super) fn note_client_from_data(&mut self) {
        let id = self.subject();
        if !crate::tin::is_8_digits(&id) || self.clients.get(&id).is_some() {
            return;
        }
        let mut name = cover::name_in_data(&id, self.sales_ds.as_ref().map(|l| &l.ds), self.purchase_ds.as_ref().map(|l| &l.ds));
        if name.is_empty()
            && let Some(e) = self.db.as_ref().and_then(|d| d.get(&id))
        {
            name = e.name.to_string();
        }
        if self.clients.ensure(&id, &name) {
            match self.clients.save() {
                Ok(()) => self.toast(format!("客戶設定新增 {id} {name}，簡稱和代號可以在「客戶設定」改")),
                Err(e) => self.warn(format!("客戶設定存不進去：{e}")),
            }
        }
    }

    /// The cover entry for what is loaded now, with the final 進項 classes.
    /// [`Self::current_cover`], kept until the data or the 主體 changes (it adds up every invoice).
    pub(super) fn current_cover_cached(&mut self) -> Option<CoverEntry> {
        let key = format!("{}|{}", self.data_gen, self.subject());
        if self.cover_now.as_ref().is_none_or(|(k, _)| *k != key) {
            let e = self.current_cover();
            self.cover_now = Some((key, e));
        }
        self.cover_now.as_ref().and_then(|(_, e)| e.clone())
    }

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
        self.header(ui, "客戶設定", "簡稱、#代號和備註用在封面；匯入新客戶時自動加入");
        ui.add_space(6.0);
        let mut start_edit: Option<(Option<usize>, Client)> = None;
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.ui_clients.search).id_salt("c_search").hint_text(format!("{} 統編、簡稱、代號、名稱", ic::MAGNIFYING_GLASS)).desired_width(240.0));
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
        let Some((idx, mut c)) = self.ui_clients.edit.take() else {
            return;
        };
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
                } else if let Some(n) = &db_name
                    && c.name.trim().is_empty()
                    && ui.small_button(format!("用統編資料庫的名稱：{n}")).clicked()
                {
                    c.name = n.clone();
                    if c.short.trim().is_empty() {
                        c.short = cover::suggest_short(n);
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
}
