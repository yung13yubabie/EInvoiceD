//! 檢核 page.
use super::*;
use crate::style::tok;

impl App {
    pub(super) fn checks_tab(&mut self, ui: &mut Ui) {
        self.header(ui, "檢核", "看過沒問題的不再列出；同一張金額變了才會再出現");
        if self.sales_ds.is_none() && self.purchase_ds.is_none() {
            style::empty_state(ui, ic::LIST_CHECKS, "還沒有資料可以檢核", "匯入銷項或進項檔後，這裡會列出金額、稅額、明細和號碼的問題。");
            // the way forward sits right under the message, not only in the corner
            ui.vertical_centered(|ui| {
                ui.add_space(10.0);
                if style::primary(ui, &format!("{} 匯入發票檔", ic::FILE_ARROW_DOWN)).clicked() {
                    self.pick_files();
                }
            });
            return;
        }
        let dark = style::is_dark(ui);
        let ok_col = style::cat_color(Cat::Yes, dark);
        // every issue of both files as (file slot 0 = 銷項 / 1 = 進項, issue index)
        let sets: [Option<&Loaded>; 2] = [self.sales_ds.as_ref(), self.purchase_ds.as_ref()];
        for l in sets.iter().flatten() {
            if l.issues.is_empty() {
                ui.label(RichText::new(format!("{} {}　{}：金額、稅額、明細加總、號碼都沒有發現問題", ic::CHECK_CIRCLE, l.ds.kind.label(), l.ds.file_name)).color(ok_col));
            }
        }
        let every_len: usize = sets.iter().map(|l| l.map_or(0, |l| l.issues.len())).sum();
        if every_len == 0 {
            return;
        }
        let checked = &self.checked;
        let fp = |&(s, k): &(usize, usize)| sets[s].unwrap().fps[k].as_str();
        let done = |x: &(usize, usize)| checked.has(fp(x));
        let view = self.check_view;
        let key = format!("{}|{}|{view}", self.data_gen, self.ccf.key());
        let cached = self.c_view.0 == key;
        let issue = |&(s, k): &(usize, usize)| &sets[s].unwrap().issues[k];
        let inv = |s: usize, k: usize| issue(&(s, k)).idx.map(|i| &sets[s].unwrap().ds.invoices[i]);
        let other = |s: usize, k: usize| inv(s, k).map(|v| if s == 0 { format!("{} {}", v.buyer_id, v.buyer_name) } else { format!("{} {}", v.seller_id, v.seller_name) }).unwrap_or_default();
        let finals = &self.finals;
        let cat_of = |s: usize, k: usize| {
            if s == 1 { issue(&(s, k)).idx.and_then(|i| finals.get(i)).map(|f| f.cat) } else { None }
        };
        let file_lab = |s: usize| if s == 0 { "銷項" } else { "進項" }.to_string();
        let cat_lab = |s: usize, k: usize| cat_of(s, k).map(|c| c.label().to_string()).unwrap_or_default();
        let (rows, all, n_open, n_done) = if cached {
            (self.c_view.1.clone(), self.c_view.2.clone(), self.c_view.3, self.c_view.4)
        } else {
            let every: Vec<(usize, usize)> = sets.iter().enumerate().flat_map(|(s, l)| (0..l.map_or(0, |l| l.issues.len())).map(move |k| (s, k))).collect();
            let n_done = every.iter().filter(|x| done(x)).count();
            let n_open = every.len() - n_done;
            let all: Vec<(usize, usize)> = every.iter().copied().filter(|x| view == 2 || (view == 1) == done(x)).collect();
            let cf = &self.ccf;
            let mut rows: Vec<(usize, usize)> = all
                .iter()
                .copied()
                .filter(|&(s, k)| cf.keeps("檔案", &file_lab(s)) && cf.keeps("類別", issue(&(s, k)).kind) && cf.keeps("分類", &cat_lab(s, k)) && cf.keeps("對方", &other(s, k)))
                .collect();
            if let Some((col, desc)) = self.ccf.sort {
                rows.sort_by_cached_key(|&(s, k)| {
                    let v = inv(s, k);
                    match col {
                        "銷售額" => (v.map_or(0, |v| v.sales_total), String::new()),
                        "稅額" => (v.map_or(0, |v| v.tax), String::new()),
                        "總計" => (v.map_or(0, |v| v.total), String::new()),
                        "日期" => (0, v.map(|v| v.date.clone()).unwrap_or_default()),
                        "類別" => (0, issue(&(s, k)).kind.to_string()),
                        "分類" => (0, cat_lab(s, k)),
                        "對方" => (0, other(s, k)),
                        _ => (0, issue(&(s, k)).number.clone()),
                    }
                });
                if desc {
                    rows.reverse();
                }
            }
            (rows, all, n_open, n_done)
        };
        if !cached {
            self.c_view = (key, rows.clone(), all.clone(), n_open, n_done);
        }
        let mut view = view;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut view, 0, RichText::new(format!("還沒看 {n_open}")));
            ui.selectable_value(&mut view, 1, RichText::new(format!("看過沒問題 {n_done}")));
            ui.selectable_value(&mut view, 2, RichText::new(format!("全部 {every_len}")));
        });
        if view == 0 && n_open == 0 {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("{} 每一筆都看過了，沒有要處理的。要回頭看，點「看過沒問題」。", ic::CHECK_CIRCLE)).color(ok_col));
        }
        // what is ticked among the rows on screen
        let ticked: Vec<(usize, usize)> = rows.iter().copied().filter(|x| self.check_ticked.contains(x)).collect();
        let t_open: Vec<String> = ticked.iter().filter(|x| !done(x)).map(|x| fp(x).to_string()).collect();
        let t_done: Vec<String> = ticked.iter().filter(|x| done(x)).map(|x| fp(x).to_string()).collect();
        let t_inv: Vec<usize> = {
            let mut v: Vec<usize> = ticked.iter().filter(|&&(s, _)| s == 1).filter_map(|x| issue(x).idx).collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let mut confirm: Option<(Vec<String>, bool)> = None;
        let mut undo = false;
        let mut tick_all: Option<bool> = None;
        let mut bulk: Option<Cat> = None;
        // the actions show once something is ticked; before that, only the way to tick all
        ui.horizontal_wrapped(|ui| {
            if ticked.is_empty() {
                if ui.small_button("全選").on_hover_text("勾選列出的每一筆").clicked() {
                    tick_all = Some(true);
                }
                if let Some((label, _)) = &checked.undo
                    && ui.button(format!("{} 復原", ic::ARROW_COUNTER_CLOCKWISE)).on_hover_text(format!("把剛才的「{label}」改回去")).clicked()
                {
                    undo = true;
                }
                return;
            }
            ui.label(RichText::new(format!("已勾 {} 筆", ticked.len())).strong());
            if ui
                .add_enabled(!t_open.is_empty(), egui::Button::new(format!("{} 看過沒問題", ic::CHECK)))
                .on_hover_text("這幾筆不再算在要處理的問題裡，下次匯入同一張也不會再跳出；金額變了才會")
                .clicked()
            {
                confirm = Some((t_open.clone(), true));
            }
            if ui.add_enabled(!t_done.is_empty(), egui::Button::new("改回還沒看")).clicked() {
                confirm = Some((t_done.clone(), false));
            }
            if !t_inv.is_empty() {
                ui.separator();
                ui.label(format!("勾到的進項 {} 張移到", t_inv.len()));
                for c in Cat::ALL {
                    let t = RichText::new(c.label()).color(style::cat_color(c, dark));
                    if ui.button(t).on_hover_text("跟進項判斷頁的移動一樣").clicked() {
                        bulk = Some(c);
                    }
                }
            }
            ui.separator();
            if ui.button(format!("{} 取消勾選", ic::X)).clicked() {
                tick_all = Some(false);
            }
        });
        let fs = self.ccf.summary();
        ui.label(RichText::new(format!("列出 {} 筆{}　點一列看明細", rows.len(), if fs.is_empty() { String::new() } else { format!("（篩選：{fs}）") })).size(tok::CAPTION).weak());
        self.status_right = format!("還沒看 {n_open} 筆　看過沒問題 {n_done} 筆");
        let open = self.check_open;
        let mut click = None;
        let mut tick_change: Vec<((usize, usize), bool)> = Vec::new();
        let tset = &self.check_ticked;
        let ccf = &mut self.ccf;
        let weak = ui.visuals().weak_text_color();
        let table_h = if open.is_some() { (ui.available_height() * 0.45).max(160.0) } else { ui.available_height() };
        egui::ScrollArea::horizontal().id_salt("checks_hscroll").show(ui, |ui| {
            TableBuilder::new(ui)
                .id_salt("checks_table_v8")
                .striped(true)
                .resizable(true)
                .sense(egui::Sense::click())
                .max_scroll_height(table_h)
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::exact(26.0))
                .column(Column::auto().at_least(56.0))
                .column(Column::auto().at_least(100.0))
                .column(Column::auto().at_least(110.0))
                // 說明 right after the number, so the reason stays in view on a narrow screen
                .column(Column::initial(320.0).at_least(160.0).clip(true))
                .column(Column::auto().at_least(96.0))
                .column(Column::auto().at_least(84.0))
                .column(Column::initial(160.0).at_least(90.0).clip(true))
                .columns(Column::auto().at_least(80.0), 3)
                .header(28.0, |mut h| {
                    h.col(|_| {});
                    let vals_file = || colfilter::count(all.iter().map(|&(s, _)| file_lab(s)));
                    let vals_kind = || colfilter::count(all.iter().map(|x| issue(x).kind.to_string()));
                    let vals_cat = || colfilter::count(all.iter().map(|&(s, k)| cat_lab(s, k)));
                    let vals_other = || colfilter::count(all.iter().map(|&(s, k)| other(s, k)));
                    let cols: [(&'static str, Option<&dyn Fn() -> Vec<(String, usize)>>); 10] = [
                        ("檔案", Some(&vals_file)),
                        ("類別", Some(&vals_kind)),
                        ("發票號碼", None),
                        ("說明", None),
                        ("分類", Some(&vals_cat)),
                        ("日期", None),
                        ("對方", Some(&vals_other)),
                        ("銷售額", None),
                        ("稅額", None),
                        ("總計", None),
                    ];
                    for (c, v) in cols {
                        h.col(|ui| ccf.header(ui, c, v));
                    }
                })
                .body(|body| {
                    body.rows(26.0, rows.len(), |mut row| {
                        let x = rows[row.index()];
                        let (s, k) = x;
                        let is = issue(&x);
                        let v = inv(s, k);
                        let ok = done(&x);
                        row.set_selected(open == Some(x));
                        row.col(|ui| {
                            let mut t = tset.contains(&x);
                            if ui.checkbox(&mut t, "").changed() {
                                tick_change.push((x, t));
                            }
                        });
                        row.col(|ui| {
                            ui.label(file_lab(s));
                        });
                        row.col(|ui| {
                            if ok {
                                ui.label(RichText::new(format!("{} {}", ic::CHECK, is.kind)).color(weak)).on_hover_text("看過沒問題");
                            } else {
                                ui.label(RichText::new(format!("{} {}", ic::WARNING, is.kind)).color(ui.visuals().warn_fg_color));
                            }
                        });
                        row.col(|ui| {
                            ui.monospace(&is.number);
                        });
                        row.col(|ui| {
                            ui.add(egui::Label::new(&is.text).truncate()).on_hover_text(&is.text);
                        });
                        row.col(|ui| {
                            if let Some(c) = cat_of(s, k) {
                                style::cat_chip(ui, c, false);
                            }
                        });
                        row.col(|ui| {
                            // a gap has no invoice of its own: show the date of the one before it
                            let d = v.or_else(|| is.rel.first().map(|&i| &sets[s].unwrap().ds.invoices[i])).map(|v| v.date.get(..10).unwrap_or(&v.date)).unwrap_or("");
                            ui.label(d);
                        });
                        row.col(|ui| {
                            ui.add(egui::Label::new(other(s, k)).truncate());
                        });
                        for m in [v.map(|v| v.sales_total), v.map(|v| v.tax), v.map(|v| v.total)] {
                            row.col(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(m.map(fmt_money).unwrap_or_default()));
                            });
                        }
                        if row.response().clicked() {
                            click = Some(x);
                        }
                    });
                });
        });
        let rows_now = rows.clone();
        for (x, t) in tick_change {
            if t {
                self.check_ticked.insert(x);
            } else {
                self.check_ticked.remove(&x);
            }
        }
        match tick_all {
            Some(true) => self.check_ticked.extend(rows_now.iter().copied()),
            Some(false) => self.check_ticked.clear(),
            None => {}
        }
        view_change(&mut self.check_view, view, &mut self.check_ticked);
        if let Some((keys, on)) = confirm {
            self.confirm_checks(&keys, on);
            self.check_ticked.clear();
        }
        if undo {
            self.views_dirty();
            if let Some(label) = self.checked.undo() {
                self.save_checked();
                self.toast(format!("已復原：{label}"));
            }
        }
        if let Some(c) = bulk {
            self.bulk_move(&t_inv, c);
            self.check_ticked.clear();
        }
        if let Some(c) = click {
            self.check_open = if self.check_open == Some(c) { None } else { Some(c) };
        }
        let Some((s, k)) = self.check_open else {
            return;
        };
        let Some(l) = [self.sales_ds.as_ref(), self.purchase_ds.as_ref()][s] else {
            self.check_open = None;
            return;
        };
        let Some(is) = l.issues.get(k).cloned() else {
            self.check_open = None;
            return;
        };
        let key = l.fps[k].clone();
        let ok = self.checked.has(&key);
        let cur = if s == 1 { is.idx.and_then(|i| self.finals.get(i)).map(|f| f.cat) } else { None };
        let mut set_ok: Option<bool> = None;
        let mut move_to: Option<Cat> = None;
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{} {}", is.kind, is.number)).size(16.0).strong());
            if ok {
                ui.label(RichText::new(format!("{} 看過沒問題", ic::CHECK)).color(ok_col));
                if ui.button("改回還沒看").clicked() {
                    set_ok = Some(false);
                }
            } else if style::primary(ui, &format!("{} 看過沒問題", ic::CHECK)).on_hover_text("不再算在要處理的問題裡；金額變了會再出現").clicked() {
                set_ok = Some(true);
            }
            if let Some(c0) = cur {
                ui.separator();
                ui.label("這張現在是");
                style::cat_chip(ui, c0, false);
                ui.label("移到");
                for c in Cat::ALL {
                    let t = RichText::new(c.label()).color(style::cat_color(c, dark));
                    if ui.add(egui::Button::selectable(c == c0, t)).on_hover_text("跟進項判斷頁的移動一樣").clicked() && c != c0 {
                        move_to = Some(c);
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button(ic::X).on_hover_text("關閉明細").clicked() {
                    self.check_open = None;
                }
            });
        });
        ui.label(&is.text);
        let ds_kind = l.ds.kind;
        let show: Vec<(usize, Invoice)> = is.idx.into_iter().chain(is.rel.iter().copied()).map(|i| (i, l.ds.invoices[i].clone())).collect();
        egui::ScrollArea::vertical().id_salt("check_detail").show(ui, |ui| {
            if show.is_empty() {
                ui.label(RichText::new("這一項是整個檔案的提醒，沒有對應單一發票。").weak());
            }
            for (n, (_, v)) in show.iter().enumerate() {
                ui.add_space(6.0);
                if !is.rel.is_empty() {
                    ui.label(RichText::new(if v.number.as_str() < is.number.as_str() { "缺號前一張" } else { "缺號後一張" }).weak());
                }
                invoice_detail(ui, v, ds_kind, &format!("chk{s}_{k}_{n}"), &|_| false);
            }
        });
        if let Some(on) = set_ok {
            self.confirm_checks(&[key], on);
        }
        if let (Some(c), Some(i)) = (move_to, is.idx) {
            self.set_override(i, Some(c), None);
            self.toast(format!("{} 移到{}", is.number, c.label()));
        }
    }

    /// 看過沒問題 (on) or back to open, saved at once with one undo step.
    pub(super) fn confirm_checks(&mut self, keys: &[String], on: bool) {
        let label = format!("{} 筆{}", keys.len(), if on { "看過沒問題" } else { "改回還沒看" });
        let n = self.checked.set(keys, on, label.clone());
        self.views_dirty();
        if n > 0 {
            self.save_checked();
            self.toast(label);
        }
    }

    pub(super) fn save_checked(&mut self) {
        if let Err(e) = self.checked.save() {
            self.warn(format!("檢核確認存不進去：{e}"));
        }
    }

    /// Moves many 進項 invoices at once, the same way as on 進項判斷, and offers to remember the names.
    pub(super) fn bulk_move(&mut self, ids: &[usize], c: Cat) {
        let before: Vec<Option<Cat>> = ids.iter().map(|&i| self.finals.get(i).map(|f| f.cat)).collect();
        for &i in ids {
            self.put_override(i, Some(c), None);
        }
        // one save for the whole batch, not one per invoice
        self.save_overrides();
        self.refresh_finals();
        self.toast(format!("{} 張移到{}", ids.len(), c.label()));
        if self.cfg.learn {
            let moved: Vec<usize> = ids.iter().zip(&before).filter(|(_, b)| **b != Some(c)).map(|(&i, _)| i).collect();
            self.offer_remember_bulk(&moved, c);
        }
    }
}
