//! 統編查詢 and 判斷規則 pages.
use super::*;
use crate::style::tok;

impl App {
    pub(super) fn bizdb_tab(&mut self, ui: &mut Ui) {
        let scope = match (&self.db, &self.db_rx) {
            (_, Some(_)) => format!("讀取中… {} 筆", fmt_money(self.db_progress as i64)),
            (Some(d), None) => format!("{} 筆公司與行號　來源：{}", fmt_money(d.len() as i64), d.source),
            (None, None) => String::new(),
        };
        self.header(ui, "統編查詢", &scope);
        let mut import = false;
        if self.db.is_none() && self.db_rx.is_none() {
            // nothing to search yet: say what it is for and how to get it, with the one button
            style::empty_state(ui, ic::BUILDINGS, "還沒有統編資料庫", "匯入一次財政部的稅籍登記檔，之後離線就能用統編或名稱查公司，進項判斷也會參考賣方的營業項目。");
            ui.vertical_centered(|ui| {
                ui.add_space(tok::S2);
                import = style::primary(ui, &format!("{} 匯入稅籍登記 CSV / ZIP", ic::DATABASE)).clicked();
            });
        }
        if self.db.is_some() {
            ui.add(egui::TextEdit::singleline(&mut self.db_query).id_salt("db_query").hint_text(format!("{} 統編或名稱", ic::MAGNIFYING_GLASS)).desired_width(320.0));
        }
        egui::CollapsingHeader::new(RichText::new("資料來源與更新").size(tok::CAPTION)).id_salt("db_source").show(ui, |ui| {
            ui.label(
                RichText::new("財政部財政資訊中心的「全國營業(稅籍)登記資料集」，政府資料開放平臺可以免費下載 CSV 或 ZIP。在能上網的電腦下載後帶過來匯入一次，之後完全離線查詢；想更新時再匯入新檔。")
                    .size(tok::CAPTION)
                    .weak(),
            );
            if ui.add_enabled(self.db_rx.is_none(), egui::Button::new(format!("{} 匯入稅籍登記 CSV / ZIP", ic::DATABASE))).clicked() {
                import = true;
            }
            let shown = if bizdb_path().exists() { bizdb_path() } else { bundled_bizdb().unwrap_or_else(bizdb_path) };
            ui.label(RichText::new(format!("資料庫檔：{}", shown.display())).size(tok::CAPTION).weak());
        });
        if import {
            let mut d = rfd::FileDialog::new().add_filter("稅籍登記資料", &["csv", "zip"]);
            if let Some(dir) = &self.cfg.last_dir {
                d = d.set_directory(dir);
            }
            if let Some(p) = d.pick_file() {
                self.import_path(&p);
            }
        }
        let Some(db) = self.db.clone() else { return };
        let q = self.db_query.trim().to_string();
        // a name search unpacks every block (a tenth of a second or so), so it waits until typing pauses
        if self.db_typed.0 != q {
            self.db_typed = (q.clone(), Instant::now());
        }
        let settled = self.db_typed.1.elapsed().as_secs_f32() > 0.3 || q.bytes().all(|b| b.is_ascii_digit());
        if self.db_hits.0 != q && !settled {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(320));
        }
        if self.db_hits.0 != q && settled {
            // search once per new query, not every frame
            let hits = db.search(&q, 200).into_iter().map(|e| (e.id.clone(), e.name.to_string(), e.industries.iter().map(|(c, n)| format!("{c} {n}")).collect::<Vec<_>>().join("、"))).collect();
            self.db_hits = (q.clone(), hits);
        }
        if !q.is_empty() {
            let n = self.db_hits.1.len();
            ui.label(RichText::new(format!("{n} 筆{}", if n >= 200 { "（只列前 200 筆）" } else { "" })).weak());
        }
        let hits = &self.db_hits.1;
        TableBuilder::new(ui)
            .id_salt("db_table")
            .striped(true)
            .resizable(true)
            .column(Column::auto().at_least(90.0))
            .column(Column::initial(300.0).clip(true))
            .column(Column::remainder().clip(true))
            .header(26.0, |mut h| {
                for t in ["統編", "名稱", "營業項目"] {
                    h.col(|ui| {
                        ui.strong(t);
                    });
                }
            })
            .body(|body| {
                body.rows(24.0, hits.len(), |mut row| {
                    let (id, name, inds) = &hits[row.index()];
                    row.col(|ui| {
                        ui.monospace(id);
                    });
                    row.col(|ui| {
                        ui.label(name);
                    });
                    row.col(|ui| {
                        ui.label(inds);
                    });
                });
            });
    }

    /// Judges a one-item invoice with the saved rules and this client's remembered names.
    pub(super) fn try_rules(&self, item: &str, seller: &str) -> (Cat, String) {
        let subject = self.subject();
        let v = crate::model::Invoice {
            number: "試算".into(),
            status: "開立已確認".into(),
            buyer_id: subject.clone(),
            seller_name: seller.to_string(),
            taxable: 100,
            sales_total: 100,
            tax: 5,
            total: 105,
            tax_type: "應稅".into(),
            lines: vec![crate::model::Line { seq: "1".into(), name: item.to_string(), qty: 1.0, price: 105.0, amount: 105.0, ..Default::default() }],
            ..Default::default()
        };
        let j = classify::judge_with(&v, &subject, self.db.as_deref(), &self.rules, Some(&self.memory));
        (j.cat, j.reason)
    }

    pub(super) fn rules_tab(&mut self, ui: &mut Ui) {
        self.header(ui, "判斷規則", "");
        let mut apply = false;
        let mut reset = false;
        ui.horizontal(|ui| {
            if style::primary(ui, &format!("{} 套用並存檔", ic::FLOPPY_DISK)).clicked() {
                apply = true;
            }
            if ui.button(format!("{} 恢復預設規則", ic::ARROW_COUNTER_CLOCKWISE)).clicked() {
                reset = true;
            }
            if self.rule_text != RuleText::from(&self.rules) || self.rules_conflict != self.rules.mark_conflict_to_manual {
                ui.label(RichText::new(format!("{} 有修改還沒存，按「套用並存檔」才會生效", ic::WARNING)).color(ui.visuals().warn_fg_color));
            } else {
                ui.label(RichText::new(format!("存在 {}", rules_path().display())).size(12.0).weak());
            }
        });
        // try a name: the result comes from the same judging code the 進項 page uses, with the saved rules
        ui.add_space(tok::S1);
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.rule_try.0).id_salt("rule_try_item").hint_text(format!("{} 試一個品名", ic::FLASK)).desired_width(220.0));
            ui.add(egui::TextEdit::singleline(&mut self.rule_try.1).id_salt("rule_try_seller").hint_text("賣方名稱（可不填）").desired_width(200.0));
            let item = self.rule_try.0.trim();
            if !item.is_empty() {
                let (cat, why) = self.try_rules(item, self.rule_try.1.trim());
                let dark = style::is_dark(ui);
                ui.label(RichText::new(format!("→ {}", cat.label())).strong().color(style::cat_color(cat, dark)));
                ui.add(egui::Label::new(RichText::new(why).weak()).truncate());
            }
        });
        ui.label(RichText::new("由上往下比對，每個品項都看：有一項不可扣，整張就不可扣；否則有一項人工判斷，整張就人工判斷。每行一條：關鍵字 | 原因 | 建議科目。").size(tok::CAPTION).weak());
        ui.add_space(tok::S1);
        ui.horizontal(|ui| {
            ui.label(RichText::new("1").weak());
            ui.vertical(|ui| self.learned_section(ui));
        });
        egui::ScrollArea::vertical().id_salt("rules_scroll").show(ui, |ui| {
            let t = &mut self.rule_text;
            let dark = style::is_dark(ui);
            // the step number, the result in its colour, and the editor
            let area = |ui: &mut Ui, step: &str, title: &str, cat: Option<Cat>, s: &mut String, rows: usize| {
                let n = s.lines().filter(|l| !l.trim().is_empty()).count();
                let words = s.split_whitespace().count();
                let count = if title.contains("空格分開") { format!("{words} 個字") } else { format!("{n} 條") };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(step).weak());
                    ui.vertical(|ui| {
                        let mut head = egui::text::LayoutJob::default();
                        let f = egui::TextFormat { font_id: egui::FontId::proportional(tok::BODY), color: ui.visuals().text_color(), ..Default::default() };
                        head.append(title, 0.0, f.clone());
                        if let Some(c) = cat {
                            head.append(&format!("  → {}", c.label()), 0.0, egui::TextFormat { color: style::cat_color(c, dark), ..f.clone() });
                        }
                        head.append(&format!("　{count}"), 0.0, egui::TextFormat { color: ui.visuals().weak_text_color(), ..f });
                        egui::CollapsingHeader::new(head).id_salt(title).show(ui, |ui| {
                            ui.add(egui::TextEdit::multiline(s).desired_rows(rows).desired_width(f32::INFINITY).code_editor());
                        });
                    });
                });
            };
            area(ui, "2", "品名有這些字", Some(Cat::No), &mut t.item_no, 12);
            area(ui, "3", "品名有這些字", Some(Cat::Manual), &mut t.item_manual, 6);
            area(ui, "4", "品名有這些字", Some(Cat::Yes), &mut t.item_yes, 12);
            area(ui, "", "品名太模糊的字（空格分開，對到就改查賣方行業）", None, &mut t.vague, 2);
            area(ui, "5", "賣方行業或名稱有這些字", Some(Cat::No), &mut t.seller_no, 8);
            area(ui, "6", "賣方行業或名稱有這些字", Some(Cat::Manual), &mut t.seller_manual, 6);
            area(ui, "7", "賣方行業或名稱有這些字", Some(Cat::Yes), &mut t.seller_yes, 8);
            ui.horizontal(|ui| {
                ui.label(RichText::new("8").weak());
                ui.label("都沒對到");
                ui.label(RichText::new(format!("→ {}", Cat::Manual.label())).color(style::cat_color(Cat::Manual, dark)));
            });
            ui.add_space(tok::S2);
            ui.label(RichText::new("性質和其他").size(tok::CAPTION).weak());
            area(ui, "", "算成本的品名字（空格分開，其餘算費用）", None, &mut t.cost, 2);
            ui.horizontal(|ui| {
                ui.label("單一品項未稅金額達");
                ui.add(egui::TextEdit::singleline(&mut t.threshold).desired_width(80.0));
                ui.label("元，標成可能是固定資產（勞務、租金等服務不算）");
            });
            ui.checkbox(&mut self.rules_conflict, "平台已註記「得抵扣」但規則判不可扣時，改列人工判斷（取消勾選就直接列不可扣）");
        });
        if reset {
            self.rules = Rules::default();
            self.rule_text = RuleText::from(&self.rules);
            self.rules_conflict = self.rules.mark_conflict_to_manual;
            if let Err(e) = self.rules.save() {
                self.warn(format!("判斷規則存不進去：{e}"));
            }
            self.recompute();
            self.toast("已恢復預設規則");
        }
        if apply {
            let t = &self.rule_text;
            let words = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
            self.rules = Rules {
                item_no: rules::from_text(&t.item_no),
                item_manual: rules::from_text(&t.item_manual),
                item_yes: rules::from_text(&t.item_yes),
                vague: words(&t.vague),
                seller_no: rules::from_text(&t.seller_no),
                seller_manual: rules::from_text(&t.seller_manual),
                seller_yes: rules::from_text(&t.seller_yes),
                cost: words(&t.cost),
                asset_threshold: t.threshold.trim().parse().unwrap_or(80_000),
                mark_conflict_to_manual: self.rules_conflict,
            };
            match self.rules.save() {
                Ok(()) => self.toast("規則已套用並存檔"),
                Err(e) => self.warn(format!("規則已套用，但存檔失敗：{e}")),
            }
            self.recompute();
        }
    }
}
