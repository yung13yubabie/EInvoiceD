//! 銷項彙總 page and its invoice detail pane.
use super::*;
use crate::style::tok;

/// 計入 column: not counted, B2C or 一般.
fn sales_kind(c: &sales::SalesCalc) -> &'static str {
    if !c.included {
        "不計入"
    } else if c.b2c {
        "B2C"
    } else {
        "一般"
    }
}

/// The 銷項 page's list and figures for the current filters, kept until a filter or the data changes.
#[derive(Default)]
pub(super) struct SalesView {
    key: String,
    /// the list, filtered and sorted
    pub(super) idx: Vec<usize>,
    /// counted invoices without the part picked on the strip
    pub(super) sum: taxview::Sum,
    pub(super) periods: std::collections::BTreeMap<(i32, u32), sales::PeriodTotals>,
    pub(super) filtering: bool,
}

impl App {
    /// Rebuilds the list, the strip and the 期別 table only when the data or a filter changed.
    pub(super) fn refresh_sales_view(&mut self) {
        let Some(l) = &self.sales_ds else {
            self.s_view = Default::default();
            return;
        };
        let Some(rep) = &l.sales else { return };
        let q = self.s_search.trim().to_string();
        let key = format!("{}|{}|{q}|{:?}", self.data_gen, self.scf.key(), self.s_part);
        if key == self.s_view.key {
            return;
        }
        let cf = &self.scf;
        let part = self.s_part;
        let mut v = SalesView { key, ..Default::default() };
        // every filter but the part picked on the strip: the strip and the table above follow these,
        // so a press on 零稅率 doesn't empty the other cells
        for i in 0..l.ds.invoices.len() {
            let (inv, c) = (&l.ds.invoices[i], &rep.calcs[i]);
            let base = cf.keeps("計入", sales_kind(c))
                && cf.keeps("日期", inv.date.get(..10).unwrap_or(&inv.date))
                && cf.keeps("買方名稱", &inv.buyer_name)
                && cf.keeps("課稅別", if c.included { taxview::kind_label(c) } else { "—" })
                && cf.keeps_any("品名", inv.lines.iter().map(|x| x.name.as_str()))
                && (!cf.active("備註") || cf.keeps("備註", &colfilter::reason_kind(&c.reason)))
                && (q.is_empty() || inv.number.contains(&q) || inv.buyer_id.contains(&q) || inv.buyer_name.contains(&q) || inv.lines.iter().any(|x| x.name.contains(&q)));
            if !base {
                continue;
            }
            if c.included {
                v.sum.add(c);
                let t = v.periods.entry(period_of(&inv.date).unwrap_or((0, 0))).or_default();
                if c.b2c {
                    t.b2c.add(c)
                } else {
                    t.b2b.add(c)
                }
                t.all.add(c);
            }
            if part.is_none_or(|p| c.included && p.has(c)) {
                v.idx.push(i);
            }
        }
        v.filtering = cf.filtering() || !q.is_empty() || part.is_some();
        if let Some((col, desc)) = cf.sort {
            v.idx.sort_by_cached_key(|&i| {
                let (inv, c) = (&l.ds.invoices[i], &rep.calcs[i]);
                match col {
                    "應稅未稅" => (c.untaxed, String::new()),
                    "稅額" => (c.tax, String::new()),
                    "零稅/免稅" => (c.zero_rated + c.exempt, String::new()),
                    "合計" => (c.grand(), String::new()),
                    "課稅別" => (0, taxview::kind_label(c).to_string()),
                    "品名" => (0, inv.lines.first().map(|x| x.name.clone()).unwrap_or_default()),
                    "日期" => (0, inv.date.clone()),
                    "買方統編" => (0, inv.buyer_id.clone()),
                    "買方名稱" => (0, inv.buyer_name.clone()),
                    "計入" => (0, sales_kind(c).to_string()),
                    "備註" => (0, c.reason.clone()),
                    _ => (0, inv.number.clone()),
                }
            });
            if desc {
                v.idx.reverse();
            }
        }
        self.s_view = v;
    }

    pub(super) fn sales_scope(&self) -> String {
        let Some(l) = &self.sales_ds else { return String::new() };
        let Some(rep) = &l.sales else { return l.ds.file_name.clone() };
        format!("{}　共 {} 張，計入 {} 張，不計入 {} 張（作廢 {} 張）", l.ds.file_name, l.ds.invoices.len(), l.ds.invoices.len() - rep.excluded, rep.excluded, rep.voided)
    }

    pub(super) fn sales_tab(&mut self, ui: &mut Ui) {
        self.header(ui, "銷項彙總", &self.sales_scope());
        let Some(l) = &self.sales_ds else {
            style::empty_state(ui, ic::FILE_ARROW_DOWN, "還沒有銷項資料", "按「匯入發票檔」，或把平台下載的銷項 xlsx 拖進視窗。\n檔案只在這台電腦讀取，不會上網。");
            // the way forward sits right under the message, not only in the corner
            ui.vertical_centered(|ui| {
                ui.add_space(10.0);
                if style::primary(ui, &format!("{} 匯入發票檔", ic::FILE_ARROW_DOWN)).clicked() {
                    self.pick_files();
                }
            });
            return;
        };
        // the figures come from the last recompute; without them there is nothing to draw yet
        if l.sales.is_none() {
            return;
        }
        let dark = style::is_dark(ui);
        self.refresh_sales_view();
        let Some(l) = self.sales_ds.as_ref() else { return };
        let Some(rep) = l.sales.as_ref() else { return };
        let v = &self.s_view;
        let (idx, filtering) = (v.idx.clone(), v.filtering);
        let sum = v.sum.clone();
        let included_all = l.ds.invoices.len() - rep.excluded;
        // the strip: 計入 in all, then each 課稅別 part; a press shows only that part
        let cells = [
            style::StripCell { caption: "全部（計入）", dot: None, value: format!("{} 張", sum.count), sub: "應稅、零稅率、免稅".into() },
            style::StripCell { caption: "應稅", dot: None, value: format!("{} 張", sum.t.taxable_count), sub: format!("含稅 {}", fmt_money(sum.t.total)) },
            style::StripCell { caption: "零稅率", dot: None, value: format!("{} 張", sum.t.zero_count), sub: fmt_money(sum.t.zero_rated) },
            style::StripCell { caption: "免稅", dot: None, value: format!("{} 張", sum.t.exempt_count), sub: fmt_money(sum.t.exempt) },
        ];
        let parts = [taxview::Part::Taxable, taxview::Part::Zero, taxview::Part::Exempt];
        let sel = match self.s_part {
            None => Some(0),
            Some(p) => parts.iter().position(|x| *x == p).map(|k| k + 1),
        };
        let mut part_press = None;
        if let Some(k) = style::strip(ui, "sales_strip", &cells, sel) {
            part_press = Some(if k == 0 { None } else { Some(parts[k - 1]) });
        }
        ui.add_space(tok::S2);
        let mut clear_all = false;
        if filtering {
            let q = self.s_search.trim();
            let mut what = self.scf.summary();
            if !q.is_empty() {
                what = if what.is_empty() { format!("搜尋：{q}") } else { format!("{what}　搜尋：{q}") };
            }
            if let Some(p) = self.s_part {
                what = if what.is_empty() { format!("只看{}", p.label()) } else { format!("{what}　只看{}", p.label()) };
            }
            let counted = idx.iter().filter(|&&i| rep.calcs[i].included).count();
            if filter_banner(ui, &format!("篩選中：上面的數字是列出的 {counted} 張（計入的共 {included_all} 張）"), &what) {
                clear_all = true;
            }
        }
        // the 期別 table: the figures that go on the cover
        let mut rows: Vec<(String, &str, &Totals, bool)> = Vec::new();
        let mut grand = sales::PeriodTotals::default();
        for t in v.periods.values() {
            for (a, b) in [(&mut grand.b2b, &t.b2b), (&mut grand.b2c, &t.b2c), (&mut grand.all, &t.all)] {
                a.merge(b);
            }
        }
        for (p, t) in &v.periods {
            let lab = if p.0 == 0 { "日期不明".into() } else { period_label(*p) };
            rows.push((lab.clone(), "一般統編", &t.b2b, false));
            rows.push((lab.clone(), "B2C", &t.b2c, false));
            rows.push((lab, "小計", &t.all, true));
        }
        if v.periods.len() > 1 {
            rows.push((String::new(), "全部合計", &grand.all, true));
        }
        let b2c_help = "B2C（買方統編全是 0）的應稅部分是含稅：÷1.05 算未稅、÷1.05×0.05 算稅額，各自四捨五入。\n買方統編空白或不是 8 碼的照檔案金額，列在檢核。\n只計「開立已確認」；免稅、零稅率整張另計，不拆稅。\n混合課稅的發票同時算在應稅和零稅率／免稅的張數裡。";
        // a narrow window scrolls the table sideways instead of cutting it off
        egui::ScrollArea::horizontal().id_salt("sales_sum_scroll").show(ui, |ui| {
            egui::Frame::new().fill(ui.visuals().window_fill).stroke(ui.visuals().widgets.noninteractive.bg_stroke).corner_radius(tok::RADIUS).inner_margin(egui::Margin::symmetric(12, 6)).show(
                ui,
                |ui| {
                    // each figure column as wide as its widest figure (a 10-digit amount must not run into the next)
                    let figs = |t: &sales::Totals| [t.count as i64, t.untaxed, t.tax, t.total, t.zero_rated, t.exempt, t.grand()];
                    let mut colw = [64.0f32; 7];
                    for (_, _, t, bold) in &rows {
                        for (k, x) in figs(t).into_iter().enumerate() {
                            let rt = if *bold { RichText::new(fmt_money(x)).strong() } else { RichText::new(fmt_money(x)) };
                            let g = egui::WidgetText::from(rt).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body);
                            colw[k] = colw[k].max(g.size().x + 4.0);
                        }
                    }
                    egui::Grid::new("sales_sum").num_columns(9).min_col_width(64.0).spacing([16.0, 4.0]).show(ui, |ui| {
                        ui.label(RichText::new("期別").size(tok::CAPTION).weak());
                        ui.label(RichText::new(format!("{} B2C 怎麼算", ic::INFO)).size(tok::CAPTION).color(style::accent(dark))).on_hover_text(b2c_help);
                        for (k, h) in ["張數", "應稅未稅", "稅額", "應稅含稅", "零稅率", "免稅", "全部合計"].into_iter().enumerate() {
                            num_cell_w(ui, RichText::new(h).size(tok::CAPTION).weak(), colw[k]);
                        }
                        ui.end_row();
                        for (per, lab, t, bold) in &rows {
                            let txt = |s: String| {
                                if *bold { RichText::new(s).strong() } else { RichText::new(s) }
                            };
                            ui.label(RichText::new(per.as_str()).weak());
                            ui.label(txt(lab.to_string()));
                            for (k, x) in figs(t).into_iter().enumerate() {
                                num_cell_w(ui, txt(fmt_money(x)), colw[k]);
                            }
                            ui.end_row();
                        }
                    });
                },
            )
        });
        ui.add_space(tok::S2);
        ui.horizontal(|ui| {
            let now = self.scf.only_one("計入").map(str::to_string);
            if ui.selectable_label(!self.scf.active("計入"), "全部").clicked() {
                self.scf.clear_col("計入");
            }
            for lab in ["一般", "B2C", "不計入"] {
                if ui.selectable_label(now.as_deref() == Some(lab), lab).clicked() {
                    self.scf.set_only("計入", [lab.to_string()]);
                }
            }
            ui.add_space(tok::S2);
            let r = ui.add(egui::TextEdit::singleline(&mut self.s_search).id_salt("s_search").hint_text(format!("{} 號碼、統編、名稱、品名", ic::MAGNIFYING_GLASS)).desired_width(300.0));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "搜尋銷項"));
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F)) {
                r.request_focus();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("列出 {} 張", idx.len())).size(tok::CAPTION).weak());
            });
        });
        ui.add_space(tok::S1);
        if let Some(p) = part_press {
            self.s_part = p;
        }
        if clear_all {
            self.scf.clear();
            self.s_search.clear();
            self.s_part = None;
        }
        let Some(l) = self.sales_ds.as_ref() else { return };
        let Some(rep) = l.sales.as_ref() else { return };
        let kind_of = |i: usize| -> &'static str { sales_kind(&rep.calcs[i]) };
        self.status_right = {
            let mut t = taxview::Sum::default();
            for &i in &idx {
                if rep.calcs[i].included {
                    t.add(&rep.calcs[i]);
                }
            }
            let lead = if filtering { format!("列出 {} / {} 張", idx.len(), l.ds.invoices.len()) } else { format!("{} 張，計入 {} 張", l.ds.invoices.len(), included_all) };
            format!("{lead}　全部合計 {}", fmt_money(t.t.grand()))
        };
        let n_all = l.ds.invoices.len();
        // keys while nothing is being typed: ↑↓ move through the list, Esc closes the detail pane
        if !idx.is_empty() && ui.ctx().memory(|m| m.focused().is_none()) {
            let (down, up, esc) = ui.input(|i| (i.key_pressed(Key::ArrowDown), i.key_pressed(Key::ArrowUp), i.key_pressed(Key::Escape)));
            let pos = self.s_selected.and_then(|s| idx.iter().position(|&i| i == s));
            if down || up {
                let next = match pos {
                    None => 0,
                    Some(p) if down => (p + 1).min(idx.len() - 1),
                    Some(p) => p.saturating_sub(1),
                };
                self.s_selected = Some(idx[next]);
                self.s_scroll = true;
            }
            if esc {
                self.s_selected = None;
            }
        }
        let selected = self.s_selected;
        let mut scroll_to = None;
        if let (Some(s), true) = (selected, self.s_scroll) {
            scroll_to = idx.iter().position(|&i| i == s);
            self.s_scroll = false;
        }
        let mut click = None;
        let scf = &mut self.scf;
        let warn = ui.visuals().warn_fg_color;
        // a narrow window (or the detail pane) scrolls the list sideways instead of hiding columns
        egui::ScrollArea::horizontal().id_salt("sales_hscroll").show(ui, |ui| {
            let mut tb = TableBuilder::new(ui)
                .id_salt("sales_table_v9")
                .striped(true)
                .resizable(true)
                .sense(egui::Sense::click())
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::auto().at_least(100.0))
                .column(Column::auto().at_least(90.0))
                .column(Column::auto().at_least(90.0))
                .column(Column::initial(200.0).clip(true))
                .column(Column::initial(160.0).clip(true))
                .column(Column::auto().at_least(70.0))
                .column(Column::auto().at_least(70.0))
                .columns(Column::auto().at_least(90.0), 4)
                .column(Column::remainder().clip(true));
            if let Some(r) = scroll_to {
                tb = tb.scroll_to_row(r, Some(Align::Center));
            }
            tb.header(28.0, |mut h| {
                let vals_item = || colfilter::item_names(l.ds.invoices.iter());
                let vals_tax = || colfilter::count((0..n_all).map(|i| if rep.calcs[i].included { taxview::kind_label(&rep.calcs[i]) } else { "—" }.to_string()));
                let vals_date = || colfilter::count_sorted((0..n_all).map(|i| l.ds.invoices[i].date.get(..10).unwrap_or(&l.ds.invoices[i].date).to_string()));
                let vals_name = || colfilter::count((0..n_all).map(|i| l.ds.invoices[i].buyer_name.clone()));
                let vals_kind = || colfilter::count((0..n_all).map(|i| kind_of(i).to_string()));
                let vals_note = || colfilter::count((0..n_all).map(|i| colfilter::reason_kind(&rep.calcs[i].reason)));
                let cols: [(&'static str, Option<&dyn Fn() -> Vec<(String, usize)>>); 12] = [
                    ("發票號碼", None),
                    ("日期", Some(&vals_date)),
                    ("買方統編", None),
                    ("買方名稱", Some(&vals_name)),
                    ("品名", Some(&vals_item)),
                    ("計入", Some(&vals_kind)),
                    ("課稅別", Some(&vals_tax)),
                    ("應稅未稅", None),
                    ("稅額", None),
                    ("零稅/免稅", None),
                    ("合計", None),
                    ("備註", Some(&vals_note)),
                ];
                for (c, v) in cols {
                    h.col(|ui| scf.header(ui, c, v));
                }
            })
            .body(|body| {
                body.rows(24.0, idx.len(), |mut row| {
                    let i = idx[row.index()];
                    let (v, c) = (&l.ds.invoices[i], &rep.calcs[i]);
                    row.set_selected(selected == Some(i));
                    row.col(|ui| {
                        ui.monospace(&v.number);
                    });
                    row.col(|ui| {
                        ui.label(v.date.get(..10).unwrap_or(&v.date));
                    });
                    row.col(|ui| {
                        ui.monospace(&v.buyer_id);
                    });
                    row.col(|ui| {
                        ui.label(&v.buyer_name);
                    });
                    row.col(|ui| {
                        let first = v.lines.first().map(|x| x.name.as_str()).unwrap_or("");
                        let t = if v.lines.len() > 1 { format!("{first}　等 {} 項", v.lines.len()) } else { first.to_string() };
                        ui.add(egui::Label::new(t).truncate().selectable(false));
                    });
                    row.col(|ui| {
                        if c.included {
                            ui.label(if c.b2c { "B2C" } else { "一般" });
                        } else {
                            ui.label(RichText::new(format!("{} 不計入", ic::PROHIBIT)).color(warn));
                        }
                    });
                    row.col(|ui| {
                        if c.included {
                            ui.label(taxview::kind_label(c));
                        }
                    });
                    for (k, x) in [c.untaxed, c.tax, c.zero_rated + c.exempt, c.grand()].into_iter().enumerate() {
                        row.col(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                // 零稅/免稅 stays blank when there is none, so the few that have it stand out
                                if c.included && !(k == 2 && x == 0) {
                                    ui.label(fmt_money(x));
                                }
                            });
                        });
                    }
                    row.col(|ui| {
                        ui.label(RichText::new(&c.reason).weak());
                    });
                    if row.response().clicked() {
                        click = Some(i);
                    }
                });
            });
        });
        if let Some(i) = click {
            self.s_selected = if self.s_selected == Some(i) { None } else { Some(i) };
        }
    }

    /// The 銷項 invoice picked in the list: how it was counted, then the file's figures and every
    /// item; items that match the 品名 filter or the search are marked.
    pub(super) fn sales_detail(&mut self, ui: &mut Ui, i: usize) {
        let Some(l) = &self.sales_ds else { return };
        let Some(rep) = l.sales.as_ref() else { return };
        let (Some(v), Some(c)) = (l.ds.invoices.get(i), rep.calcs.get(i)) else {
            return;
        };
        let mut close = false;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&v.number).size(17.0).strong().monospace());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = style::named(ui.button(ic::X).on_hover_text("關閉（Esc）"), "關閉明細").clicked();
            });
        });
        ui.label(RichText::new("↑↓ 換張，Esc 關閉").size(12.0).weak());
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt("sdetail").show(ui, |ui| {
            egui::Frame::group(ui.style()).corner_radius(8.0).show(ui, |ui| {
                if c.included {
                    let who = if c.b2c {
                        "B2C"
                    } else if c.odd_buyer {
                        "買方統編空白或不是 8 碼"
                    } else {
                        "一般統編"
                    };
                    ui.label(RichText::new(format!("計入　{who}　課稅別 {}", taxview::kind_label(c))).strong());
                    egui::Grid::new("s_calc").num_columns(2).spacing([14.0, 2.0]).show(ui, |ui| {
                        for (k, x) in [("應稅未稅", c.untaxed), ("稅額", c.tax), ("應稅含稅", c.total), ("零稅率", c.zero_rated), ("免稅", c.exempt), ("全部合計", c.grand())] {
                            if (k == "零稅率" || k == "免稅") && x == 0 {
                                continue;
                            }
                            ui.label(RichText::new(k).weak());
                            num_cell_w(ui, RichText::new(fmt_money(x)), 90.0);
                            ui.end_row();
                        }
                    });
                } else {
                    ui.label(RichText::new(format!("{} 不計入", ic::PROHIBIT)).color(ui.visuals().warn_fg_color).strong());
                }
                if !c.reason.is_empty() {
                    ui.label(RichText::new(&c.reason).weak());
                }
            });
            ui.add_space(6.0);
            let q = self.s_search.trim().to_string();
            let cf = &self.scf;
            let mark = |name: &str| (cf.active("品名") && cf.keeps("品名", name)) || (!q.is_empty() && name.contains(&q));
            invoice_detail(ui, v, Kind::Sales, "sdet", &mark);
        });
        if close {
            self.s_selected = None;
        }
    }
}
