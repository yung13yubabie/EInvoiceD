//! The window frame: navigation, page header, shortcuts table, export dialog, keys and file drops.
use super::*;
use crate::style::tok;

impl App {
    /// Shortcuts and habits that are easy to miss.
    pub(super) fn keys_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_keys;
        egui::Window::new(format!("{} 快捷鍵和小技巧", ic::KEYBOARD))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(ctx.content_rect().center_top() + egui::vec2(0.0, 80.0))
            .show(ctx, |ui| {
                egui::Grid::new("keys").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                    for (k, v) in [
                        ("Ctrl + O", "匯入發票檔（也可以把 xlsx 直接拖進視窗）"),
                        ("Ctrl + E", "匯出 Excel：銷項一個檔，進項三個檔"),
                        ("Ctrl + 1 / 2 / 3", "切到進項判斷 / 銷項 / 檢核"),
                        ("Ctrl + F", "進項、銷項：跳到搜尋框"),
                        ("↑ ↓", "進項判斷：換上一張、下一張"),
                        ("空白鍵", "進項判斷：勾選或取消勾選目前這張"),
                        ("Shift + ↑ ↓", "進項判斷：一路往上或往下連續勾選"),
                        ("1 / 2 / 3", "進項判斷：改成可扣 / 不可扣 / 人工判斷；有勾選時整批移動，沒有勾就移目前這張"),
                        ("Esc", "進項判斷：先關明細，再按一次取消勾選，再按一次清掉搜尋"),
                        ("Ctrl + 滾輪、Ctrl + / -", "放大縮小畫面（設定裡也可以調）"),
                        ("F1", "打開或關掉這張表"),
                    ] {
                        ui.label(RichText::new(k).monospace().strong());
                        ui.label(v);
                        ui.end_row();
                    }
                });
                ui.separator();
                for t in [
                    "點表格標題的 ⌄ 可以篩選和排序，跟 Excel 一樣。",
                    "進項判斷可以勾很多張，一次移到另一類。",
                    "點一張發票，右邊可以看明細、改成本或費用、恢復規則判斷、記住品名。",
                    "移到可扣或不可扣時會記住品名，判斷規則頁最上面可以查改。",
                    "封面清單左邊可以拖曳換順序，右邊黃色格子可以直接打字。",
                ] {
                    ui.label(format!("• {t}"));
                }
            });
        self.show_keys = open;
    }

    /// After an export: the files written and a button to open the folder.
    pub(super) fn export_done_dialog(&mut self, ctx: &egui::Context) {
        let out = self.purchase_ds.as_ref().map(|l| l.judges.iter().filter(|j| !j.included).count()).unwrap_or(0);
        let Some((dir, paths, _)) = &self.exported else {
            return;
        };
        let mut close = false;
        let mut open = false;
        let modal = egui::Modal::new(egui::Id::NULL.with("export_done")).show(ctx, |ui| {
            ui.set_width(480.0);
            ui.label(RichText::new(format!("{} 匯出好了：{} 個檔", ic::CHECK_CIRCLE, paths.len())).size(17.0).strong());
            ui.label(RichText::new(dir.display().to_string()).size(12.0).weak());
            ui.add_space(6.0);
            for p in paths {
                ui.label(format!("{} {}", ic::FILE_XLS, p.file_name().unwrap_or_default().to_string_lossy()));
            }
            if out > 0 {
                ui.add_space(4.0);
                ui.label(RichText::new(format!("{} 另有 {out} 張進項不是主體的或不是開立已確認，沒有分類，放在每個進項檔的「未列入」頁。", ic::INFO)).size(12.0).weak());
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if style::primary(ui, &format!("{} 開啟資料夾", ic::FOLDER_OPEN)).clicked() {
                    open = true;
                }
                if ui.button("關閉").clicked() {
                    close = true;
                }
            });
        });
        if open {
            if let Err(e) = open_folder(dir) {
                self.warn(format!("打不開資料夾：{e}"));
            }
            close = true;
        }
        if close || modal.should_close() {
            self.exported = None;
        }
    }

    // ---------- layout ----------

    /// Left navigation, grouped by when he uses it: this period's work, what goes out, data and rules.
    pub(super) fn nav(&mut self, ui: &mut Ui) {
        ui.add_space(tok::S2);
        // the counts say what still needs him: 人工判斷 left, checks not yet looked at
        let n_issue: usize = self.sales_ds.iter().chain(self.purchase_ds.iter()).map(|l| l.fps.iter().filter(|f| !self.checked.has(f)).count()).sum();
        let n_manual = self.finals.iter().zip(self.purchase_ds.iter().flat_map(|l| l.judges.iter())).filter(|(f, j)| j.included && f.cat == Cat::Manual).count();
        let group = |ui: &mut Ui, t: &str| {
            ui.add_space(tok::S2);
            ui.horizontal(|ui| {
                ui.add_space(tok::S3);
                ui.label(RichText::new(t).size(tok::CAPTION).weak());
            });
        };
        let groups: [(&str, Vec<(Tab, &str, &str, Option<(bool, String)>)>); 3] = [
            (
                "這一期",
                vec![
                    (Tab::Purchase, ic::ARROW_CIRCLE_DOWN, "進項判斷", (n_manual > 0).then(|| (true, format!("人工 {n_manual}")))),
                    (Tab::Sales, ic::ARROW_CIRCLE_UP, "銷項彙總", None),
                    (Tab::Checks, ic::LIST_CHECKS, "檢核", (n_issue > 0).then(|| (true, n_issue.to_string()))),
                ],
            ),
            ("交出去的", vec![(Tab::Covers, ic::FILE_TEXT, "封面清單", (!self.covers.list.is_empty()).then(|| (false, format!("{} 家", self.covers.list.len()))))]),
            ("資料與規則", vec![(Tab::Clients, ic::ADDRESS_BOOK, "客戶設定", None), (Tab::BizDb, ic::BUILDINGS, "統編查詢", None), (Tab::Rules, ic::SLIDERS_HORIZONTAL, "判斷規則", None)]),
        ];
        for (g, items) in groups {
            group(ui, g);
            for (t, icon, label, badge) in items {
                ui.horizontal(|ui| {
                    ui.add_space(tok::S1);
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width() - tok::S1);
                        if style::nav_item(ui, self.tab == t, icon, label, badge).clicked() {
                            self.tab = t;
                        }
                    });
                });
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(tok::S2);
            ui.horizontal(|ui| {
                ui.add_space(tok::S1);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width() - tok::S1);
                    if style::nav_item(ui, self.show_settings, ic::GEAR_SIX, "設定", None).clicked() {
                        self.show_settings = !self.show_settings;
                    }
                });
            });
        });
    }

    /// The period the loaded invoices fall in (most of them), as the cover writes it.
    fn period_text(&self) -> Option<String> {
        let mut count: std::collections::BTreeMap<(i32, u32), usize> = Default::default();
        for l in self.sales_ds.iter().chain(self.purchase_ds.iter()) {
            for v in &l.ds.invoices {
                if let Some(p) = period_of(&v.date) {
                    *count.entry(p).or_default() += 1;
                }
            }
        }
        let n = count.len();
        let (p, _) = count.into_iter().max_by_key(|(_, c)| *c)?;
        let t = format!("{} 年 {}–{} 月", p.0, p.1, p.1 + 1);
        Some(if n > 1 { format!("{t}（另有 {} 期）", n - 1) } else { t })
    }

    /// Top bar: what is being worked on (主體, 期別, files) and the actions for the whole window.
    pub(super) fn topbar(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, ui.visuals().widgets.noninteractive.bg_stroke);
        let dark = style::is_dark(ui);
        ui.horizontal_centered(|ui| {
            ui.add_space(tok::S4);
            ui.label(RichText::new(ic::RECEIPT).size(18.0).color(style::accent(dark)));
            ui.label(RichText::new(APP_NAME).strong());
            let sep = |ui: &mut Ui| {
                ui.add_space(tok::S2);
                ui.label(RichText::new("│").weak());
                ui.add_space(tok::S2);
            };
            sep(ui);
            // 主體: shown all the time, since every figure is about it; a press opens the box to change it
            let s = self.subject();
            let name = self.db.as_ref().and_then(|d| d.get(&s)).map(|e| e.name.to_string()).unwrap_or_default();
            let bad = !s.is_empty() && !crate::tin::checksum_ok(&s);
            ui.label(RichText::new("主體").weak());
            let shown = if s.is_empty() {
                "還沒設定".to_string()
            } else if name.is_empty() {
                s.clone()
            } else if ui.available_width() < 1000.0 {
                // a long company name would push the buttons off a narrow window; the full name is in the tooltip
                format!("{s} {}", colfilter::short(&name, 8))
            } else {
                format!("{s} {name}")
            };
            let btn = ui.add(egui::Button::new(RichText::new(format!("{shown} {}", ic::CARET_DOWN))).frame(false)).on_hover_text(format!("{s} {name}\n主體統編：匯入時會自動帶入，也可以在這裡改"));
            if bad {
                ui.label(RichText::new(format!("{} 檢查碼不對", ic::WARNING)).size(tok::CAPTION).color(ui.visuals().warn_fg_color));
            }
            egui::Popup::from_toggle_button_response(&btn).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.set_min_width(240.0);
                ui.label(RichText::new("主體統編").size(tok::CAPTION).weak());
                let r = ui.add(egui::TextEdit::singleline(&mut self.cfg.subject).id_salt("subject_edit").desired_width(220.0).hint_text("8 碼統編"));
                if r.changed() {
                    self.cfg.save();
                    if crate::tin::is_8_digits(self.cfg.subject.trim()) {
                        self.resplit_mixed();
                    }
                    self.recompute();
                }
            });
            // what the right-hand buttons (匯入, 匯出, ⋯) need
            let right_w = 300.0;
            if let Some(p) = self.period_text().filter(|_| ui.available_width() > 150.0 + right_w) {
                sep(ui);
                ui.label(RichText::new("期別").weak());
                ui.label(p).on_hover_text("依發票日期帶出；封面上的年度、月份可以在封面清單改");
            }
            let counts: Vec<String> = [(&self.purchase_ds, "進項"), (&self.sales_ds, "銷項")].iter().filter_map(|(l, k)| l.as_ref().map(|l| format!("{k} {} 張", l.ds.invoices.len()))).collect();
            // the counts are also on each page; in a narrow window they give way to the buttons
            let text = format!("{} {}", ic::FILE_XLS, counts.join("　"));
            let w = ui.painter().layout_no_wrap(text.clone(), egui::FontId::proportional(tok::BODY), egui::Color32::WHITE).size().x;
            if !counts.is_empty() && ui.available_width() > w + 2.0 * tok::S4 + right_w {
                sep(ui);
                ui.label(RichText::new(text).weak());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(tok::S4);
                self.more_menu(ui);
                let loaded = self.sales_ds.is_some() || self.purchase_ds.is_some();
                let exp = ui.add_enabled(loaded, egui::Button::new(format!("{} 匯出 {}", ic::EXPORT, ic::CARET_DOWN))).on_hover_text("Ctrl+E");
                egui::Popup::menu(&exp).show(|ui| {
                    if ui.button(format!("{} Excel：銷項彙總、進項可扣／不可扣／人工判斷…", ic::FILE_XLS)).clicked() {
                        self.export();
                    }
                    if ui.checkbox(&mut self.cfg.also_combined, "另外匯出一個合併檔（三類在同一個檔）").changed() {
                        self.cfg.save();
                    }
                    ui.separator();
                    if ui.button(format!("{} 封面清單的 Word…", ic::FILE_DOC)).clicked() {
                        self.tab = Tab::Covers;
                    }
                });
                if style::primary(ui, &format!("{} 匯入發票檔", ic::FILE_ARROW_DOWN)).on_hover_text("Ctrl+O　也可以把 xlsx 直接拖進視窗").clicked() {
                    self.pick_files();
                }
            });
        });
    }

    /// The ⋯ menu: things used now and then, and clearing (asked once).
    fn more_menu(&mut self, ui: &mut Ui) {
        let r = style::named(ui.add(egui::Button::new(RichText::new(ic::DOTS_THREE).size(18.0)).frame(false)), "更多");
        egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            if ui.button(format!("{} 設定", ic::GEAR_SIX)).clicked() {
                self.show_settings = true;
                ui.close();
            }
            if ui.button(format!("{} 快捷鍵（F1）", ic::KEYBOARD)).clicked() {
                self.show_keys = true;
                ui.close();
            }
            ui.separator();
            let loaded = self.sales_ds.is_some() || self.purchase_ds.is_some();
            // clearing asks once: the first press turns into 「確定清除」 for a few seconds
            let asking = self.confirm_clear.is_some_and(|t| t.elapsed().as_secs_f32() < 5.0);
            if loaded && asking {
                if ui
                    .button(RichText::new(format!("{} 確定清除匯入的發票", ic::TRASH)).color(ui.visuals().error_fg_color))
                    .on_hover_text("要再匯入一次才會回來；手動調整、記住的品名、檢核確認、封面清單都會保留")
                    .clicked()
                {
                    self.clear_data();
                    ui.close();
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            } else if ui.add_enabled(loaded, egui::Button::new(format!("{} 清除匯入的發票…", ic::TRASH))).clicked() {
                self.confirm_clear = Some(Instant::now());
            }
        });
    }

    pub(super) fn clear_data(&mut self) {
        self.sales_ds = None;
        self.purchase_ds = None;
        self.mixed_raw = None;
        self.s_selected = None;
        self.finals.clear();
        self.selected = None;
        self.ticked.clear();
        self.check_ticked.clear();
        self.check_open = None;
        self.confirm_clear = None;
        self.views_dirty();
        self.toast("已清除匯入的發票");
    }

    /// Bottom line: offline and database state on the left, the page's own figures on the right.
    pub(super) fn statusbar(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        ui.painter().hline(r.x_range(), r.top() + 0.5, ui.visuals().widgets.noninteractive.bg_stroke);
        let cap = |t: String| RichText::new(t).size(tok::CAPTION);
        ui.horizontal_centered(|ui| {
            ui.add_space(tok::S3);
            let db_text = match (&self.db, &self.db_rx) {
                (_, Some(_)) if self.db_progress > 0 => format!("統編資料庫讀取中… {} 筆", fmt_money(self.db_progress as i64)),
                (_, Some(_)) => "統編資料庫讀取中…".to_string(),
                (Some(d), None) => format!("統編資料庫 {} 筆", fmt_money(d.len() as i64)),
                (None, None) => "還沒匯入統編資料庫".to_string(),
            };
            ui.label(cap(format!("{} 離線", ic::WIFI_SLASH)).weak()).on_hover_text("這個程式不連網路，資料只在這台電腦");
            ui.label(cap(db_text).weak());
            if let Some(p) = &self.import_job {
                ui.add_space(tok::S3);
                ui.spinner();
                ui.label(cap(p.label()));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(tok::S3);
                ui.label(cap(self.status_right.clone()));
            });
        });
    }

    /// Settings that change now and then; kept out of the work area.
    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_settings;
        egui::Window::new(format!("{} 設定", ic::GEAR_SIX))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(ctx.content_rect().center_top() + egui::vec2(0.0, 80.0))
            .show(ctx, |ui| {
                egui::Grid::new("settings").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                    ui.label("外觀");
                    ui.horizontal(|ui| {
                        if ui.selectable_label(!self.cfg.dark, "淺色").clicked() && self.cfg.dark {
                            self.cfg.dark = false;
                            style::apply(ctx, false);
                            style::set_motion(ctx, !self.cfg.reduce_motion);
                            self.cfg.save();
                        }
                        if ui.selectable_label(self.cfg.dark, "深色").clicked() && !self.cfg.dark {
                            self.cfg.dark = true;
                            style::apply(ctx, true);
                            style::set_motion(ctx, !self.cfg.reduce_motion);
                            self.cfg.save();
                        }
                    });
                    ui.end_row();
                    ui.label("畫面大小");
                    ui.horizontal(|ui| {
                        let z = ctx.zoom_factor();
                        if ui.button("－").on_hover_text("縮小（Ctrl -）").clicked() {
                            ctx.set_zoom_factor((((z - 0.1) * 10.0).round() / 10.0).max(0.7));
                        }
                        if ui.button(format!("{:.0}%", z * 100.0)).on_hover_text("回到 100%").clicked() {
                            ctx.set_zoom_factor(1.0);
                        }
                        if ui.button("＋").on_hover_text("放大（Ctrl +）").clicked() {
                            ctx.set_zoom_factor((((z + 0.1) * 10.0).round() / 10.0).min(2.0));
                        }
                    });
                    ui.end_row();
                    ui.label("動畫");
                    if ui.checkbox(&mut self.cfg.reduce_motion, "少動畫（關掉淡入、亮一下這類效果）").changed() {
                        style::set_motion(ctx, !self.cfg.reduce_motion);
                        self.cfg.save();
                    }
                    ui.end_row();
                    ui.label("進項判斷");
                    ui.vertical(|ui| {
                        ui.checkbox(&mut self.auto_next, "移動後自動跳到下一張");
                        if ui.checkbox(&mut self.cfg.learn, "移到可扣或不可扣時記住品名（記在這家客戶底下，下次直接套用）").changed() {
                            self.cfg.save();
                        }
                    });
                    ui.end_row();
                    ui.label("匯出");
                    if ui.checkbox(&mut self.cfg.also_combined, "另外匯出一個合併檔（三類在同一個檔）").changed() {
                        self.cfg.save();
                    }
                    ui.end_row();
                    ui.label("資料夾");
                    ui.add(egui::Label::new(RichText::new(config::data_dir().display().to_string()).size(tok::CAPTION).weak()).truncate());
                    ui.end_row();
                    ui.label("版本");
                    ui.label(RichText::new(env!("CARGO_PKG_VERSION")).weak());
                    ui.end_row();
                });
            });
        self.show_settings = open;
    }

    /// The page's title and what it covers; the actions for the whole window are in the top bar.
    pub(super) fn header(&mut self, ui: &mut Ui, title: &str, scope: &str) {
        ui.add_space(tok::S1);
        style::page_title(ui, title, scope);
        ui.add_space(tok::S2);
    }

    pub(super) fn handle_input(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            self.import_files(dropped);
        }
        // Ctrl+1..3: this period's three pages
        let page =
            ctx.input_mut(|i| [(Key::Num1, Tab::Purchase), (Key::Num2, Tab::Sales), (Key::Num3, Tab::Checks)].into_iter().find(|(k, _)| i.consume_key(egui::Modifiers::COMMAND, *k)).map(|(_, t)| t));
        if let Some(t) = page {
            self.tab = t;
        }
        let (open, exp, help) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::COMMAND, Key::O), i.consume_key(egui::Modifiers::COMMAND, Key::E), i.consume_key(egui::Modifiers::NONE, Key::F1)));
        if help {
            self.show_keys = !self.show_keys;
        }
        if open {
            self.pick_files();
        }
        if exp {
            self.export();
        }
    }

    pub(super) fn drop_overlay(&self, ctx: &egui::Context) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if !hovering {
            return;
        }
        let screen = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("eid-drop")));
        let dark = ctx.global_style().visuals.dark_mode;
        let acc = style::accent(dark);
        painter.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(if dark { 140 } else { 70 }));
        let r = egui::Rect::from_center_size(screen.center(), egui::vec2(420.0, 150.0));
        painter.rect(r, 14.0, ctx.global_style().visuals.window_fill, egui::Stroke::new(2.0, acc), egui::StrokeKind::Inside);
        painter.text(r.center() - egui::vec2(0.0, 22.0), egui::Align2::CENTER_CENTER, ic::FILE_ARROW_DOWN, egui::FontId::proportional(34.0), acc);
        painter.text(r.center() + egui::vec2(0.0, 24.0), egui::Align2::CENTER_CENTER, "放開以匯入發票檔或統編資料", egui::FontId::proportional(17.0), ctx.global_style().visuals.text_color());
    }
}
