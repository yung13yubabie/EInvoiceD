//! 進項判斷 page, its detail pane and the 成本／費用 table.
use super::*;
use crate::style::tok;

/// The 進項 page's lists and figures for the current filters, kept until a filter or the data changes.
#[derive(Default)]
pub(super) struct PurchaseView {
    key: String,
    pub(super) included: Vec<usize>,
    /// the list, filtered and sorted
    pub(super) idx: Vec<usize>,
    pub(super) in_list: HashSet<usize>,
    /// 全部 and each class: (張數, 稅額), without the 判斷 filter
    pub(super) tiles: [(usize, i64); 4],
    /// the 課稅別 card and 金額統計 line, without the part picked on the card
    pub(super) whole: taxview::Sum,
    pub(super) by_nature: [i64; 3],
    /// the 成本／費用 table, without the 性質 and 判斷 filters
    pub(super) base_nature: Vec<usize>,
    pub(super) filtering: bool,
}

impl App {
    pub(super) fn purchase_tab(&mut self, ui: &mut Ui) {
        self.header(ui, "進項判斷", &self.purchase_scope());
        if self.purchase_ds.is_none() {
            style::empty_state(ui, ic::FILE_ARROW_DOWN, "還沒有進項資料", "按「匯入發票檔」，或把平台下載的進項 xlsx 拖進視窗。\n檔案只在這台電腦讀取，不會上網。");
            // the way forward sits right under the message, not only in the corner
            ui.vertical_centered(|ui| {
                ui.add_space(10.0);
                if style::primary(ui, &format!("{} 匯入發票檔", ic::FILE_ARROW_DOWN)).clicked() {
                    self.pick_files();
                }
            });
            return;
        }
        self.legacy_banner(ui);
        // judgments and finals always cover every invoice after a recompute; until then there is nothing to draw
        let n = self.purchase_ds.as_ref().map_or(0, |l| l.ds.invoices.len());
        if self.purchase_ds.as_ref().is_some_and(|l| l.judges.len() != n) || self.finals.len() != n {
            return;
        }
        let dark = style::is_dark(ui);
        self.refresh_purchase_view();
        let v = &self.p_view;
        let (included, idx, filtering) = (v.included.clone(), v.idx.clone(), v.filtering);
        let l = self.purchase_ds.as_ref().unwrap();
        if self.db.is_none() && self.db_rx.is_none() {
            ui.label(RichText::new(format!("{} 還沒匯入統編資料庫：品名模糊時只能看賣方名稱，人工判斷會比較多。", ic::INFO)).color(ui.visuals().warn_fg_color));
        }
        // the figures follow the filters; each group of figures leaves out the filter it sets itself
        // (the strip leaves out 判斷, the 課稅別 card the part picked on it, the 成本／費用 table 性質 and
        // 判斷), so pressing one never empties the others
        let mut new_filter = None;
        let cells: Vec<style::StripCell> =
            std::iter::once(style::StripCell { caption: "全部", dot: None, value: format!("{} 張", v.tiles[0].0), sub: format!("稅額 {}", fmt_money(v.tiles[0].1)) })
                .chain(Cat::ALL.iter().enumerate().map(|(k, c)| style::StripCell {
                    caption: c.label(),
                    dot: Some(style::cat_color(*c, dark)),
                    value: format!("{} 張", v.tiles[k + 1].0),
                    sub: format!("稅額 {}", fmt_money(v.tiles[k + 1].1)),
                }))
                .collect();
        let sel = match self.pcf.only_one("判斷") {
            None if !self.pcf.active("判斷") => Some(0),
            Some(lab) => Cat::ALL.iter().position(|c| c.label() == lab).map(|k| k + 1),
            None => None,
        };
        if let Some(k) = style::strip(ui, "purchase_strip", &cells, sel) {
            new_filter = Some(if k == 0 { None } else { Some(Cat::ALL[k - 1]) });
        }
        // 金額: one line always (應稅未稅 by 成本 / 費用 / 固定資產, and 零稅率 / 免稅 when there are
        // any); opened, one of two tables: 課稅別 or 成本／費用 by class.
        ui.add_space(6.0);
        let mut part_press = None;
        let mut nature_press = None;
        let whole = v.whole.clone();
        let by_nature = v.by_nature;
        let mut view = self.cfg.money_view;
        ui.horizontal_wrapped(|ui| {
            let open = view != 0;
            let caret = if open { ic::CARET_DOWN } else { ic::CARET_RIGHT };
            if style::named(
                ui.add(egui::Button::new(RichText::new(format!("{caret} 金額統計")).strong().size(13.0)).frame(false)).on_hover_text(if open {
                    "收起來"
                } else {
                    "看課稅別、成本和費用的表"
                }),
                "金額統計",
            )
            .clicked()
            {
                view = if open { 0 } else { 1 };
            }
            // a name and its figure wrap to the next line together
            let pair = |ui: &mut Ui, k: &str, x: i64| {
                let t = format!("{k} {}", fmt_money(x));
                let w = ui.painter().layout_no_wrap(t, egui::FontId::proportional(13.0), egui::Color32::WHITE).size().x + 3.0 * ui.spacing().item_spacing.x;
                if ui.available_width() < w {
                    ui.end_row();
                }
                ui.add(egui::Label::new(RichText::new(k).size(13.0).weak()).wrap_mode(egui::TextWrapMode::Extend));
                ui.add(egui::Label::new(RichText::new(fmt_money(x)).size(13.0)).wrap_mode(egui::TextWrapMode::Extend));
                ui.add_space(tok::S2);
            };
            pair(ui, "應稅未稅", whole.t.untaxed);
            for (k, n) in Nature::ALL.iter().enumerate() {
                pair(ui, n.label(), by_nature[k]);
            }
            if whole.t.zero_count > 0 {
                pair(ui, "零稅率", whole.t.zero_rated);
            }
            if whole.t.exempt_count > 0 {
                pair(ui, "免稅", whole.t.exempt);
            }
            pair(ui, "全部合計", whole.t.grand());
            if open {
                ui.separator();
                for (vv, lab) in [(1, "課稅別"), (2, "成本／費用")] {
                    if ui.selectable_label(view == vv, lab).clicked() {
                        view = vv;
                    }
                }
            }
        });
        if view != self.cfg.money_view {
            self.cfg.money_view = view;
            self.cfg.save();
        }
        if view != 0 {
            if view == 1 {
                part_press = taxview::card(ui, "purchase_card", &whole, self.p_part, filtering);
            } else {
                nature_press = nature_table(ui, &self.p_view.base_nature, &l.amts, &self.finals, &self.pcf, dark);
            }
        }
        // what the list shows, when filtered, and the way back
        let mut clear_all = false;
        if filtering {
            let q = self.p_search.trim();
            let mut what = self.pcf.summary();
            for (on, t) in [
                (!q.is_empty(), format!("搜尋：{q}")),
                (self.p_moved_only, "只看手動改過".to_string()),
                (self.p_manual_line, "只看有人工品項".to_string()),
                (self.p_part.is_some(), format!("只看{}", self.p_part.map(|p| p.label()).unwrap_or(""))),
            ] {
                if on {
                    what = if what.is_empty() { t } else { format!("{what}　{t}") };
                }
            }
            if filter_banner(ui, &format!("篩選中：上面的數字是列出的 {} 張（共 {} 張）", idx.len(), included.len()), &what) {
                clear_all = true;
            }
        }
        ui.add_space(tok::S1);
        // one row: the search and two quick filters; while invoices are ticked the same row becomes
        // the batch bar, so the table under it never moves
        let n_ticked = self.ticked.iter().filter(|i| self.p_view.in_list.contains(i)).count();
        let mut bulk: Option<Cat> = None;
        let mut bulk_nature: Option<Nature> = None;
        let mut undo_nature = false;
        let bar = ui.available_rect_before_wrap();
        let bar = egui::Rect::from_min_size(bar.min, egui::vec2(bar.width(), tok::CONTROL + 4.0));
        ui.allocate_rect(bar, egui::Sense::hover());
        if n_ticked > 0 {
            ui.painter().rect_filled(bar, tok::RADIUS, style::accent(dark).gamma_multiply(if dark { 0.20 } else { 0.10 }));
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar.shrink2(egui::vec2(if n_ticked > 0 { tok::S3 } else { 0.0 }, 0.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            if n_ticked > 0 {
                ui.label(RichText::new(format!("已勾 {n_ticked} 張")).strong());
                ui.add_space(tok::S2);
                ui.label(RichText::new("移到").weak());
                for (c, k) in [(Cat::Yes, "1"), (Cat::No, "2"), (Cat::Manual, "3")] {
                    let t = RichText::new(format!("{}  {k}", c.label())).color(style::cat_color(c, dark));
                    if ui.button(t).on_hover_text(format!("按 {k} 也可以")).clicked() {
                        bulk = Some(c);
                    }
                }
                ui.add_space(tok::S2);
                ui.label(RichText::new("性質改成").weak());
                for nt in Nature::ALL {
                    if ui.button(nt.label()).on_hover_text("只改性質，可扣、不可扣、人工判斷不變").clicked() {
                        bulk_nature = Some(nt);
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(format!("{} 取消勾選", ic::X)).on_hover_text("Esc").clicked() {
                        self.ticked.clear();
                    }
                    if ui.button("全選").on_hover_text("勾選目前列出的全部發票").clicked() {
                        self.ticked.extend(idx.iter().copied());
                    }
                });
            } else {
                let r = ui.add(egui::TextEdit::singleline(&mut self.p_search).id_salt("p_search").hint_text(format!("{} 號碼、賣方、品名、備註", ic::MAGNIFYING_GLASS)).desired_width(300.0));
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "搜尋進項"));
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F)) {
                    r.request_focus();
                }
                ui.checkbox(&mut self.p_moved_only, "只看手動改過");
                ui.checkbox(&mut self.p_manual_line, "只看有人工品項");
                if let Some((label, _)) = &self.nature_undo
                    && ui.button(format!("{} 復原", ic::ARROW_COUNTER_CLOCKWISE)).on_hover_text(format!("把剛才的「{label}」整批改回去")).clicked()
                {
                    undo_nature = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(format!("列出 {} 張", idx.len())).size(tok::CAPTION).weak());
                });
            }
        });
        ui.add_space(tok::S1);
        match new_filter {
            Some(None) => self.pcf.clear_col("判斷"),
            Some(Some(c)) => self.pcf.set_only("判斷", [c.label().to_string()]),
            None => {}
        }
        if let Some(p) = part_press {
            self.p_part = p;
        }
        if let Some((n, c)) = nature_press {
            match n {
                Some(n) => self.pcf.set_only("性質", [n.label().to_string()]),
                None => self.pcf.clear_col("性質"),
            }
            match c {
                Some(c) => self.pcf.set_only("判斷", [c.label().to_string()]),
                None => self.pcf.clear_col("判斷"),
            }
        }
        if clear_all {
            self.clear_purchase_filters();
        }
        // the status bar: what is listed, or what is ticked
        let l = self.purchase_ds.as_ref().unwrap();
        self.status_right = if n_ticked > 0 {
            let (s, t) = self.ticked.iter().filter(|i| self.p_view.in_list.contains(i)).fold((0, 0), |a, &i| (a.0 + l.ds.invoices[i].sales_total, a.1 + l.ds.invoices[i].tax));
            format!("已勾 {n_ticked} 張　銷售額 {}　稅額 {}", fmt_money(s), fmt_money(t))
        } else {
            let (s, t) = idx.iter().fold((0, 0), |a, &i| (a.0 + l.ds.invoices[i].sales_total, a.1 + l.ds.invoices[i].tax));
            let lead = if filtering { format!("列出 {} / {} 張", idx.len(), included.len()) } else { format!("{} 張", idx.len()) };
            format!("{lead}　銷售額 {}　稅額 {}", fmt_money(s), fmt_money(t))
        };
        self.last_idx.clone_from(&idx);
        if idx.is_empty() && !included.is_empty() {
            // filters or the search left nothing: say so and offer the way back
            let mut clear = false;
            ui.vertical_centered(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("沒有符合的發票").size(16.0).strong());
                ui.label(RichText::new("換個搜尋字，或把篩選清掉。").weak());
                ui.add_space(6.0);
                clear = ui.button(format!("{} 清除篩選和搜尋", ic::X)).clicked();
            });
            if clear {
                self.clear_purchase_filters();
            }
            return;
        }
        let l = self.purchase_ds.as_ref().unwrap();
        let mut click: Option<usize> = None;
        let mut tick_change: Vec<(usize, bool)> = Vec::new();
        let finals = &self.finals;
        let selected = self.selected;
        let ticked = &self.ticked;
        let mut scroll_to = None;
        if let (Some(s), true) = (selected, self.scroll_to_selected) {
            scroll_to = idx.iter().position(|&i| i == s);
            self.scroll_to_selected = false;
        }
        let narrow = selected.is_some() || ui.available_width() < 1100.0;
        egui::ScrollArea::horizontal().id_salt("purchase_hscroll").show(ui, |ui| {
            let mut tb = TableBuilder::new(ui)
                .id_salt("purchase_table_v8")
                .striped(true)
                .resizable(true)
                .sense(egui::Sense::click())
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::exact(26.0))
                .column(Column::auto().at_least(100.0))
                // 判斷 sits next to the number, so it stays in view with the detail pane open
                .column(Column::auto().at_least(96.0))
                .column(Column::auto().at_least(84.0))
                .column(Column::initial(if narrow { 120.0 } else { 170.0 }).at_least(80.0).clip(true))
                .column(Column::initial(if narrow { 120.0 } else { 170.0 }).at_least(80.0).clip(true))
                .columns(Column::auto().at_least(80.0), 2)
                .column(Column::auto().at_least(64.0))
                .column(Column::remainder().clip(true));
            if let Some(r) = scroll_to {
                tb = tb.scroll_to_row(r, Some(Align::Center));
            }
            let pcf = &mut self.pcf;
            let inc = &included;
            tb.header(tok::HEAD_ROW, |mut h| {
                h.col(|_| {});
                let vals_date = || colfilter::count_sorted(inc.iter().map(|&i| l.ds.invoices[i].date.get(..10).unwrap_or(&l.ds.invoices[i].date).to_string()));
                let vals_seller = || colfilter::count(inc.iter().map(|&i| l.ds.invoices[i].seller_name.clone()));
                let vals_cat = || colfilter::count(inc.iter().map(|&i| finals[i].cat.label().to_string()));
                let vals_nat = || colfilter::count(inc.iter().map(|&i| finals[i].nature.label().to_string()));
                let vals_note = || colfilter::count(inc.iter().map(|&i| colfilter::reason_kind(&l.judges[i].reason)));
                let vals_item = || colfilter::item_names(inc.iter().map(|&i| &l.ds.invoices[i]));
                let cols: [(&'static str, Option<&dyn Fn() -> Vec<(String, usize)>>); 9] = [
                    ("發票號碼", None),
                    ("判斷", Some(&vals_cat)),
                    ("日期", Some(&vals_date)),
                    ("賣方", Some(&vals_seller)),
                    ("品名", Some(&vals_item)),
                    ("銷售額", None),
                    ("稅額", None),
                    ("性質", Some(&vals_nat)),
                    ("備註", Some(&vals_note)),
                ];
                for (c, v) in cols {
                    h.col(|ui| pcf.header(ui, c, v));
                }
            })
            .body(|body| {
                body.rows(tok::ROW, idx.len(), |mut row| {
                    let i = idx[row.index()];
                    let v = &l.ds.invoices[i];
                    let j = &l.judges[i];
                    let f = &finals[i];
                    row.set_selected(selected == Some(i));
                    row.col(|ui| {
                        let mut t = ticked.contains(&i);
                        if ui.checkbox(&mut t, "").changed() {
                            tick_change.push((i, t));
                        }
                    });
                    row.col(|ui| {
                        ui.monospace(&v.number);
                    });
                    row.col(|ui| {
                        style::cat_chip(ui, f.cat, f.moved);
                    });
                    row.col(|ui| {
                        ui.label(v.date.get(..10).unwrap_or(&v.date));
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(&v.seller_name).truncate()).on_hover_text(format!("{} {}", v.seller_id, v.seller_name));
                    });
                    row.col(|ui| {
                        // the item that decided the invoice, when there is one; else the first real item
                        let first = j.deciding.first().and_then(|&k| v.lines.get(k)).or_else(|| v.lines.iter().find(|x| x.amount > 0.0)).or(v.lines.first()).map(|x| x.name.as_str()).unwrap_or("");
                        if v.lines.len() > 1 {
                            ui.add(egui::Label::new(format!("{first}　等 {} 項", v.lines.len())).truncate()).on_hover_text(v.lines.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join("\n"));
                        } else {
                            ui.add(egui::Label::new(first).truncate()).on_hover_text(first);
                        }
                    });
                    for x in [v.sales_total, v.tax] {
                        row.col(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(fmt_money(x)));
                        });
                    }
                    row.col(|ui| {
                        ui.label(f.nature.label());
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(RichText::new(&j.reason).weak()).truncate()).on_hover_text(&j.reason);
                    });
                    if row.response().clicked() {
                        click = Some(i);
                    }
                });
            });
        });
        for (i, t) in tick_change {
            if t {
                self.ticked.insert(i);
            } else {
                self.ticked.remove(&i);
            }
        }
        if let Some(i) = click {
            self.selected = if self.selected == Some(i) { None } else { Some(i) };
        }
        if let Some(nt) = bulk_nature {
            let ids: Vec<usize> = self.ticked.iter().copied().filter(|i| idx.contains(i)).collect();
            self.set_nature_batch(&ids, nt);
        }
        if undo_nature {
            self.undo_nature_batch();
        }
        if let Some(c) = bulk {
            let ids: Vec<usize> = self.ticked.iter().copied().filter(|i| idx.contains(i)).collect();
            self.bulk_move(&ids, c);
            self.ticked.clear();
        }
        // keyboard: ↑↓ walk the list, Space ticks, Shift+↑↓ ticks a run,
        // 1/2/3 move the ticked invoices (or the current one when none is ticked)
        // a box that had focus last frame gives it up on Esc; that Esc is not for the list
        let focused = ui.ctx().memory(|m| m.focused().is_some());
        let was = std::mem::replace(&mut self.p_focus_prev, focused);
        let typing = focused || was;
        if !typing && !idx.is_empty() {
            let (up, down, esc, space, shift, k1, k2, k3) = ui.input(|i| {
                (
                    i.key_pressed(Key::ArrowUp),
                    i.key_pressed(Key::ArrowDown),
                    i.key_pressed(Key::Escape),
                    i.key_pressed(Key::Space),
                    i.modifiers.shift,
                    i.key_pressed(Key::Num1),
                    i.key_pressed(Key::Num2),
                    i.key_pressed(Key::Num3),
                )
            });
            let pos = self.selected.and_then(|s| idx.iter().position(|&i| i == s));
            if down || up {
                let next = match pos {
                    None => 0,
                    Some(p) if down => (p + 1).min(idx.len() - 1),
                    Some(p) => p.saturating_sub(1),
                };
                if shift {
                    if let Some(p) = pos {
                        self.ticked.insert(idx[p]);
                    }
                    self.ticked.insert(idx[next]);
                }
                self.selected = Some(idx[next]);
                self.scroll_to_selected = true;
            }
            if space
                && let Some(s) = self.selected
                && !self.ticked.remove(&s)
            {
                self.ticked.insert(s);
            }
            // Esc steps back one thing at a time: the detail pane, then the ticks, then the search
            if esc {
                if self.selected.is_some() {
                    self.selected = None;
                } else if !self.ticked.is_empty() {
                    self.ticked.clear();
                } else if !self.p_search.is_empty() {
                    self.p_search.clear();
                }
            }
            let ticked_here: Vec<usize> = idx.iter().copied().filter(|i| self.ticked.contains(i)).collect();
            for (k, c) in [(k1, Cat::Yes), (k2, Cat::No), (k3, Cat::Manual)] {
                if !k {
                    continue;
                }
                if !ticked_here.is_empty() {
                    // the toast says how many moved
                    self.bulk_move(&ticked_here, c);
                    self.ticked.clear();
                } else if let Some(s) = self.selected {
                    self.move_and_next(s, Some(c), None);
                }
            }
        }
    }

    /// The page's scope line: file, how many invoices are the 主體's, how many are left out.
    pub(super) fn purchase_scope(&self) -> String {
        let Some(l) = &self.purchase_ds else { return String::new() };
        let n = l.judges.iter().filter(|j| j.included).count();
        let out = l.judges.len() - n;
        format!("{}　主體 {} 的進項 {n} 張{}", l.ds.file_name, self.subject(), if out > 0 { format!("，另有 {out} 張不是主體的或不是開立已確認，不列入") } else { String::new() })
    }

    /// Rebuilds the filtered lists and figures only when the data or a filter changed; one pass over
    /// the invoices fills all four views (strip, 課稅別 card, 成本／費用 table, list).
    pub(super) fn refresh_purchase_view(&mut self) {
        let Some(l) = &self.purchase_ds else {
            self.p_view = Default::default();
            return;
        };
        let q = self.p_search.trim().to_string();
        let key = format!("{}|{}|{q}|{}|{}|{:?}", self.data_gen, self.pcf.key(), self.p_moved_only, self.p_manual_line, self.p_part);
        if key == self.p_view.key && self.p_view.idx.len() <= l.ds.invoices.len() {
            return;
        }
        let cf = &self.pcf;
        let words: Vec<&str> = q.split_whitespace().collect();
        let mut v = PurchaseView { key, ..Default::default() };
        for i in 0..l.judges.len() {
            let (inv, f, j) = (&l.ds.invoices[i], &self.finals[i], &l.judges[i]);
            if !j.included {
                continue;
            }
            v.included.push(i);
            let cat_ok = cf.keeps("判斷", f.cat.label());
            let nat_ok = cf.keeps("性質", f.nature.label());
            let part_ok = self.p_part.is_none_or(|p| p.has(&l.amts[i]));
            // the search: the number, the seller or an item name holds the text, or every word is in a reason
            let found = q.is_empty()
                || inv.number.contains(&q)
                || inv.seller_name.contains(&q)
                || inv.seller_id.contains(&q)
                || inv.lines.iter().any(|x| x.name.contains(&q))
                || words.iter().all(|w| j.reason.contains(w) || j.lines.iter().any(|x| x.reason.contains(w)) || j.account.contains(w));
            let rest = found
                && cf.keeps("賣方", &inv.seller_name)
                && cf.keeps("日期", inv.date.get(..10).unwrap_or(&inv.date))
                && cf.keeps_any("品名", inv.lines.iter().map(|x| x.name.as_str()))
                && (!cf.active("備註") || cf.keeps("備註", &colfilter::reason_kind(&j.reason)))
                && cf.keeps("課稅別", taxview::kind_label(&l.amts[i]))
                && (!self.p_moved_only || f.moved)
                && (!self.p_manual_line || j.lines.iter().any(|x| x.cat == Some(Cat::Manual)));
            if rest && nat_ok && part_ok {
                v.tiles[0].0 += 1;
                v.tiles[0].1 += inv.tax;
                let k = Cat::ALL.iter().position(|c| *c == f.cat).unwrap_or(0) + 1;
                v.tiles[k].0 += 1;
                v.tiles[k].1 += inv.tax;
            }
            if rest && cat_ok && nat_ok {
                v.whole.add(&l.amts[i]);
                v.by_nature[Nature::ALL.iter().position(|&n| n == f.nature).unwrap_or(0)] += l.amts[i].untaxed;
            }
            if rest && part_ok {
                v.base_nature.push(i);
            }
            if rest && cat_ok && nat_ok && part_ok {
                v.idx.push(i);
            }
        }
        v.filtering = cf.filtering() || !q.is_empty() || self.p_moved_only || self.p_manual_line || self.p_part.is_some();
        if let Some((col, desc)) = cf.sort {
            let key = |i: usize| -> (i64, String) {
                let (inv, f) = (&l.ds.invoices[i], &self.finals[i]);
                match col {
                    "銷售額" => (inv.sales_total, String::new()),
                    "稅額" => (inv.tax, String::new()),
                    "判斷" => (f.cat as i64, String::new()),
                    "性質" => (0, f.nature.label().to_string()),
                    "賣方" => (0, inv.seller_name.clone()),
                    "品名" => (0, inv.lines.first().map(|x| x.name.clone()).unwrap_or_default()),
                    "備註" => (0, l.judges[i].reason.clone()),
                    "日期" => (0, inv.date.clone()),
                    _ => (0, inv.number.clone()),
                }
            };
            v.idx.sort_by_cached_key(|&i| key(i));
            if desc {
                v.idx.reverse();
            }
        }
        v.in_list = v.idx.iter().copied().collect();
        self.p_view = v;
    }

    pub(super) fn clear_purchase_filters(&mut self) {
        self.pcf.clear();
        self.p_part = None;
        self.p_search.clear();
        self.p_moved_only = false;
        self.p_manual_line = false;
    }

    pub(super) fn purchase_detail(&mut self, ui: &mut Ui, i: usize) {
        let dark = style::is_dark(ui);
        let Some(l) = &self.purchase_ds else { return };
        let Some(f) = self.finals.get(i).cloned() else {
            return;
        };
        let v = &l.ds.invoices[i];
        let j = &l.judges[i];
        let subject = self.subject();
        let mut set_cat = None;
        let mut set_nat = None;
        let mut reset = false;
        let mut remember = false;
        let mut close = false;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&v.number).size(17.0).strong().monospace());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button(ic::X).on_hover_text("關閉（Esc）").clicked() {
                    close = true;
                }
            });
        });
        egui::ScrollArea::vertical().id_salt("pdetail_scroll").show(ui, |ui| {
            ui.label(RichText::new(format!("{}　{}", v.date, v.seller_name)).weak());
            ui.label(RichText::new(format!("賣方統編 {}", v.seller_id)).weak());
            if let Some(e) = self.db.as_ref().and_then(|d| d.get(&v.seller_id)) {
                let inds: Vec<String> = e.industries.iter().map(|(c, n)| format!("{c} {n}")).collect();
                ui.label(RichText::new(format!("{} 營業項目：{}", ic::BUILDINGS, if inds.is_empty() { "（無）".into() } else { inds.join("、") })).weak());
            }
            if !v.buyer_mark.is_empty() {
                ui.label(RichText::new(format!("{} 平台註記：{}", ic::TAG, v.buyer_mark)).italics());
            }
            ui.add_space(4.0);
            egui::Grid::new("pdetail_amt").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
                for (k, x) in [("銷售額", v.sales_total), ("稅額", v.tax), ("總計", v.total)] {
                    ui.label(RichText::new(k).weak());
                    ui.label(RichText::new(fmt_money(x)).strong());
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            ui.label(RichText::new("規則判斷").size(12.0).weak());
            ui.horizontal_wrapped(|ui| {
                style::cat_chip(ui, j.cat, false);
                ui.label(&j.reason);
            });
            // a remembered name wins over the rules; say so when the rules would now say otherwise
            for x in &v.lines {
                let Some(m) = self.memory.lookup(x.name.trim(), &subject) else { continue };
                if let Some((c, kw)) = crate::classify::item_rule(&x.name, &self.rules).filter(|(c, _)| Some(*c) != m.cat) {
                    ui.label(
                        RichText::new(format!(
                            "「{}」照你記住的算{}；規則現在會判成{}（品名有「{kw}」），判斷規則頁可以改",
                            colfilter::short(&x.name, 18),
                            m.cat.map(Cat::label).unwrap_or(""),
                            c.label()
                        ))
                        .size(12.0)
                        .color(ui.visuals().warn_fg_color),
                    );
                }
            }
            ui.add_space(8.0);
            ui.label(RichText::new("移到（鍵盤 1 / 2 / 3）").size(12.0).weak());
            ui.horizontal(|ui| {
                for c in Cat::ALL {
                    let t = RichText::new(c.label()).color(style::cat_color(c, dark)).strong();
                    if ui.add(egui::Button::selectable(f.cat == c, t)).clicked() {
                        set_cat = Some(c);
                    }
                }
            });
            ui.label(RichText::new("性質").size(12.0).weak());
            ui.horizontal(|ui| {
                for n in Nature::ALL {
                    if ui.selectable_label(f.nature == n, n.label()).clicked() {
                        set_nat = Some(n);
                    }
                }
            });
            ui.horizontal(|ui| {
                if f.moved && ui.button(format!("{} 恢復規則判斷", ic::ARROW_COUNTER_CLOCKWISE)).clicked() {
                    reset = true;
                }
                if f.cat != Cat::Manual && ui.button(format!("{} 記住品名…", ic::BRAIN)).on_hover_text(format!("把這張的品名記成「{}」，只用在這家客戶", f.cat.label())).clicked()
                {
                    remember = true;
                }
            });
            if !j.account.is_empty() {
                ui.label(RichText::new(format!("建議科目：{}", j.account)).weak());
            }
            ui.add_space(8.0);
            ui.separator();
            // only an invoice with several items needs the deciding ones pointed out
            let deciding: &[usize] = if v.lines.len() > 1 { &j.deciding } else { &[] };
            ui.label(
                RichText::new(if deciding.is_empty() {
                    format!("明細 {} 項", v.lines.len())
                } else {
                    format!("明細 {} 項，決定結果的 {} 項排在最前面", v.lines.len(), deciding.len())
                })
                .size(12.0)
                .weak(),
            );
            // the items that decided the result first, then the rest in the file's order
            let order: Vec<usize> = deciding.iter().copied().chain((0..v.lines.len()).filter(|k| !deciding.contains(k))).collect();
            for k in order {
                let (x, lj) = (&v.lines[k], &j.lines[k]);
                let decides = deciding.contains(&k);
                let edge = if decides { egui::Stroke::new(1.5, style::cat_color(j.cat, dark)) } else { egui::Stroke::NONE };
                egui::Frame::new().fill(ui.visuals().faint_bg_color).stroke(edge).corner_radius(6.0).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(format!("{}.", x.seq)).weak());
                        ui.label(RichText::new(&x.name).strong());
                        if decides {
                            ui.label(RichText::new(format!("決定這張是{}", j.cat.label())).size(11.5).color(style::cat_color(j.cat, dark)));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{} × {} = {}", trim_num(x.qty), trim_num(x.price), trim_num(x.amount))).weak());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| match lj.cat {
                            Some(c) => {
                                style::cat_chip(ui, c, false);
                            }
                            None => {
                                ui.label(RichText::new("不判斷").weak());
                            }
                        });
                    });
                    ui.label(RichText::new(&lj.reason).size(12.0).weak());
                });
                ui.add_space(2.0);
            }
        });
        if close {
            self.selected = None;
        }
        if reset {
            self.reset_override(i);
        }
        if remember {
            self.offer_remember(i, f.cat, true);
        }
        if set_cat.is_some() || set_nat.is_some() {
            self.move_and_next(i, set_cat, set_nat);
        }
    }
}

/// 進項 應稅未稅 by 性質 (rows) and 判斷 (columns), with counts; any cell can be pressed to filter
/// the list to it. The 合計 row equals the 課稅別 card's 應稅未稅. 零稅率 and 免稅 get a column of
/// their own when there are any.
fn nature_table(ui: &mut Ui, included: &[usize], amts: &[sales::SalesCalc], finals: &[FinalRow], cf: &colfilter::ColFilters, dark: bool) -> Option<(Option<Nature>, Option<Cat>)> {
    let mut press = None;
    let mut cell = [[(0usize, 0i64); 4]; 4]; // [nature or 合計][cat or 合計]
    let mut other = [(0usize, 0i64); 4]; // 零稅率 + 免稅 per nature
    for &i in included {
        let a = &amts[i];
        let n = Nature::ALL.iter().position(|&x| x == finals[i].nature).unwrap_or(0);
        let c = Cat::ALL.iter().position(|&x| x == finals[i].cat).unwrap_or(0);
        let taxable = taxview::Part::Taxable.has(a) as usize;
        for (r, k) in [(n, c), (n, 3), (3, c), (3, 3)] {
            cell[r][k].0 += taxable;
            cell[r][k].1 += a.untaxed;
        }
        if a.zero_rated != 0 || a.exempt != 0 {
            for r in [n, 3] {
                other[r].0 += 1;
                other[r].1 += a.zero_rated + a.exempt;
            }
        }
    }
    let show_other = other[3].0 > 0;
    let weak = ui.visuals().weak_text_color();
    let now_n = cf.only_one("性質").map(str::to_string);
    let now_c = cf.only_one("判斷").map(str::to_string);
    egui::Frame::group(ui.style()).corner_radius(10.0).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.label(RichText::new("成本、費用、固定資產的應稅未稅").strong());
        ui.label(RichText::new("未稅＝應稅銷售額，不含稅額；零稅率、免稅另列。按一格只看那些發票。").size(12.0).color(weak));
        ui.add_space(2.0);
        egui::Grid::new("nature_table").num_columns(if show_other { 6 } else { 5 }).spacing([12.0, 2.0]).show(ui, |ui| {
            ui.label("");
            for c in Cat::ALL {
                num_cell(ui, RichText::new(c.label()).size(12.0).color(style::cat_color(c, dark)));
            }
            num_cell(ui, RichText::new("合計").size(12.0).color(weak));
            if show_other {
                num_cell(ui, RichText::new("零稅率＋免稅").size(12.0).color(weak));
            }
            ui.end_row();
            for r in 0..4 {
                let nature = Nature::ALL.get(r).copied();
                let name = nature.map(|n| n.label()).unwrap_or("合計");
                ui.label(if nature.is_some() { RichText::new(name) } else { RichText::new(name).strong() });
                for k in 0..4 {
                    let cat = Cat::ALL.get(k).copied();
                    let (n, v) = cell[r][k];
                    let on = now_n.as_deref() == nature.map(|x| x.label()) && now_c.as_deref() == cat.map(|x| x.label()) && (nature.is_some() || cat.is_some());
                    // an empty cell is a quiet dash, so the figures that exist stand out
                    let t = if n == 0 && v == 0 {
                        RichText::new("—").color(weak)
                    } else {
                        let text = format!("{}　{} 張", fmt_money(v), n);
                        if nature.is_none() || cat.is_none() { RichText::new(text).strong() } else { RichText::new(text) }
                    };
                    let label = format!("{}{}", name, cat.map(|c| c.label()).unwrap_or("合計"));
                    let resp = ui.allocate_ui_with_layout(egui::vec2(128.0, 20.0), Layout::right_to_left(Align::Center), |ui| ui.selectable_label(on, t)).inner;
                    if style::named(resp.on_hover_text(format!("只看{}", label)), &format!("只看{label}")).clicked() {
                        press = Some(if on { (None, None) } else { (nature, cat) });
                    }
                }
                if show_other {
                    let (n, v) = other[r];
                    num_cell(ui, RichText::new(if n > 0 { format!("{}　{} 張", fmt_money(v), n) } else { "—".into() }).color(weak));
                }
                ui.end_row();
            }
        });
    });
    press
}
