//! 記住的品名 in the window: offer to remember after a move, the tick dialog for invoices with
//! several items, the list in 判斷規則, and turning earlier moves (manual.json) into memory.

use super::{App, Overrides};
use crate::classify::Cat;
use crate::memory::{self, Change, Learned};
use crate::style::{self, ic};
use eframe::egui::{self, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use std::collections::HashMap;
use std::time::Instant;

pub struct Ask {
    pub inv: usize,
    pub cat: Cat,
    /// (name, ticked, too vague)
    pub items: Vec<(String, bool, bool)>,
}

#[derive(Default)]
pub struct LearnUi {
    pub search: String,
    pub only: Option<Cat>,
    pub only_used: bool,
    pub undo: Vec<Vec<Learned>>,
    pub ask: Option<Ask>,
    pub legacy_seen: Option<String>, // file + client the earlier-moves offer was answered for
    pub flash: HashMap<String, Instant>,
    pub confirm_delete: Option<usize>,
    /// (client, names, invoices, counts) so the counts aren't rebuilt every frame
    /// moves that were already saved when the program started (made before this version)
    pub legacy_keys: std::collections::HashSet<String>,
    pub hits: Option<(String, usize, usize, HashMap<String, usize>)>,
    /// remembered names the 品名 rules now judge differently: (client, rules then, key → (rule's answer, keyword));
    /// cleared whenever the remembered names are saved
    pub conflicts: Option<(String, crate::rules::Rules, HashMap<String, (Cat, String)>)>,
    pub only_conflicts: bool,
}

const UNDO_KEEP: usize = 30;

/// The items of an invoice that can be remembered: positive amounts, one entry per name.
fn items_of(v: &crate::model::Invoice) -> Vec<String> {
    let mut seen = Vec::<String>::new();
    let mut out = Vec::new();
    for l in &v.lines {
        let k = memory::key_of(&l.name);
        if l.amount > 0.0 && !k.is_empty() && !seen.contains(&k) {
            seen.push(k);
            out.push(l.name.trim().to_string());
        }
    }
    out
}

impl App {
    /// After a move to 可扣 or 不可扣: remember straight away when it is clear which items it
    /// is about, else ask which items to remember.
    pub(super) fn offer_remember(&mut self, i: usize, cat: Cat, always_ask: bool) {
        if cat == Cat::Manual {
            return;
        }
        let client = self.subject();
        if client.is_empty() {
            self.warn("先填主體統編，才能把品名記在這家客戶底下");
            return;
        }
        let Some(l) = &self.purchase_ds else { return };
        let Some(v) = l.ds.invoices.get(i) else { return };
        let names = items_of(v);
        if names.is_empty() {
            return;
        }
        let items: Vec<(String, bool, bool)> = names.iter().map(|n| (n.clone(), false, memory::too_vague(n, &self.rules))).collect();
        let any_vague = items.iter().any(|x| x.2);
        let clear = cat == Cat::Yes || items.len() == 1;
        if clear && !any_vague && !always_ask {
            self.apply_remember(names, cat, "調整");
            return;
        }
        // 可扣: every item had to be deductible, so tick them all; 不可扣 with several items: he picks
        let items = items.into_iter().map(|(n, _, vague)| (n, !vague && clear, vague)).collect();
        self.ui_learn.ask = Some(Ask { inv: i, cat, items });
    }

    /// After moving several ticked invoices at once: remember every clear case in one go;
    /// invoices with several items moved to 不可扣 are left for him to tick one by one.
    pub(super) fn offer_remember_bulk(&mut self, ids: &[usize], cat: Cat) {
        if cat == Cat::Manual || ids.is_empty() {
            return;
        }
        if self.subject().is_empty() {
            self.warn("先填主體統編，才能把品名記在這家客戶底下");
            return;
        }
        let Some(l) = &self.purchase_ds else { return };
        let mut names = Vec::new();
        let mut left = 0;
        let mut vague = 0;
        for &i in ids {
            let Some(v) = l.ds.invoices.get(i) else { continue };
            let items = items_of(v);
            if items.is_empty() {
                continue;
            }
            if cat == Cat::No && items.len() > 1 {
                left += 1;
                continue;
            }
            for n in items {
                if memory::too_vague(&n, &self.rules) {
                    vague += 1;
                } else if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
        self.apply_remember(names, cat, "調整");
        if left > 0 || vague > 0 {
            let mut t = Vec::new();
            if left > 0 {
                t.push(format!("{left} 張有多個品項"));
            }
            if vague > 0 {
                t.push(format!("{vague} 個名稱太模糊"));
            }
            self.toast(format!("{}沒有記，要記的話打開那張發票按「記住品名」", t.join("、")));
        }
    }

    /// Remembers the names for the current client, then judges the file again.
    pub(super) fn apply_remember(&mut self, names: Vec<String>, cat: Cat, from: &str) {
        let client = self.subject();
        if names.is_empty() || client.is_empty() {
            return;
        }
        self.push_undo();
        let mut new = 0;
        let mut changed = Vec::new();
        for n in &names {
            match self.memory.remember(n, cat, &client, from) {
                Change::New => new += 1,
                Change::Changed(old) => changed.push(format!("「{}」原本記{}", n, old.map(Cat::label).unwrap_or(""))),
                Change::Same => {}
            }
            self.ui_learn.flash.insert(memory::key_of(n), Instant::now());
        }
        if new == 0 && changed.is_empty() {
            self.ui_learn.undo.pop();
            return;
        }
        self.save_memory();
        self.rejudge_after_memory(Some(names.iter().map(|n| memory::key_of(n)).collect()));
        let mut msg = format!("記住了 {} 個品名：{}", new + changed.len(), cat.label());
        if !changed.is_empty() {
            msg.push_str(&format!("（{}，改成{}）", changed.join("、"), cat.label()));
        }
        self.toast(msg);
    }

    fn push_undo(&mut self) {
        self.ui_learn.undo.push(self.memory.list.clone());
        // keep at most UNDO_KEEP steps, and not too many names in all, so a large memory
        // doesn't pile up copies
        while self.ui_learn.undo.len() > UNDO_KEEP || (self.ui_learn.undo.len() > 1 && self.ui_learn.undo.iter().map(Vec::len).sum::<usize>() > 400_000) {
            self.ui_learn.undo.remove(0);
        }
    }

    fn save_memory(&mut self) {
        self.ui_learn.conflicts = None;
        if let Err(e) = self.memory.save() {
            self.warn(format!("記住的品名存不進去：{e}"));
        }
    }

    /// Judges the 進項 again with the new memory (only invoices holding one of `keys` when
    /// given), and drops moves that memory now covers.
    pub(super) fn rejudge_after_memory(&mut self, keys: Option<std::collections::HashSet<String>>) {
        self.ui_learn.hits = None;
        let subject = self.subject();
        match keys {
            None => self.recompute(),
            Some(keys) => {
                let db = self.db.clone();
                if let Some(l) = &mut self.purchase_ds {
                    for (v, j) in l.ds.invoices.iter().zip(l.judges.iter_mut()) {
                        if v.lines.iter().any(|x| keys.contains(&memory::key_of(&x.name))) {
                            *j = crate::classify::judge_with(v, &subject, db.as_deref(), &self.rules, Some(&self.memory));
                        }
                    }
                }
                self.refresh_finals();
            }
        }
        let Some(l) = &self.purchase_ds else { return };
        let mut dropped = false;
        for (v, j) in l.ds.invoices.iter().zip(&l.judges) {
            let key = Overrides::key(&subject, &v.number);
            if let Some(o) = self.overrides.map.get_mut(&key) {
                if o.cat == Some(j.cat) {
                    o.cat = None;
                    dropped = true;
                }
                if o.cat.is_none() && o.nature.is_none() && o.note.is_empty() {
                    self.overrides.map.remove(&key);
                }
            }
        }
        if dropped {
            self.save_overrides();
            self.refresh_finals();
        }
    }

    /// How many invoices in the loaded 進項 use each remembered name of this client.
    pub(super) fn memory_hits(&self) -> HashMap<String, usize> {
        let mut m = HashMap::new();
        let subject = self.subject();
        let Some(l) = &self.purchase_ds else { return m };
        if self.memory.count_for(&subject) == 0 {
            return m;
        }
        for (v, j) in l.ds.invoices.iter().zip(&l.judges) {
            if !j.included {
                continue;
            }
            let mut seen = Vec::new();
            for x in &v.lines {
                if let Some(e) = self.memory.lookup(&x.name, &subject)
                    && !seen.contains(&e.key)
                {
                    seen.push(e.key.clone());
                    *m.entry(e.key.clone()).or_insert(0) += 1;
                }
            }
        }
        m
    }

    /// The dialog that asks which items of a multi-item invoice to remember.
    pub(super) fn remember_dialog(&mut self, ctx: &egui::Context) {
        let Some(ask) = &mut self.ui_learn.ask else { return };
        let number = self.purchase_ds.as_ref().and_then(|l| l.ds.invoices.get(ask.inv)).map(|v| v.number.clone()).unwrap_or_default();
        let dark = ctx.global_style().visuals.dark_mode;
        let mut done: Option<bool> = None;
        let modal = egui::Modal::new(egui::Id::NULL.with("remember_items")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new(format!("{} 記住哪些品名？", ic::BRAIN)).size(17.0).strong());
            ui.label(RichText::new(format!("發票 {number} 移到「{}」。勾的品名會記在這家客戶底下，下次直接判斷{}。", ask.cat.label(), ask.cat.label())).weak());
            if ask.cat == Cat::No && ask.items.len() > 1 {
                ui.label(RichText::new("只勾不可扣的那幾項。沒勾的不會記，下次照規則判斷。整張發票只要有一項不可扣，還是整張不可扣。").size(12.0).weak());
            }
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (name, tick, vague) in &mut ask.items {
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(tick, RichText::new(name.as_str()));
                        if *vague {
                            ui.label(RichText::new(format!("{} 名稱很模糊，記住後每張叫這個名字的都會套用", ic::WARNING)).size(12.0).color(ui.visuals().warn_fg_color));
                        }
                    });
                }
            });
            ui.add_space(8.0);
            let n = ask.items.iter().filter(|x| x.1).count();
            ui.horizontal(|ui| {
                let label = RichText::new(format!("{} 記住勾的 {n} 項", style::cat_icon(ask.cat))).color(style::cat_color(ask.cat, dark)).strong();
                if ui.add_enabled(n > 0, egui::Button::new(label)).clicked() {
                    done = Some(true);
                }
                if ui.button("這次不記").clicked() {
                    done = Some(false);
                }
            });
        });
        if modal.should_close() && done.is_none() {
            done = Some(false);
        }
        if let Some(keep) = done {
            let ask = self.ui_learn.ask.take().unwrap();
            if keep {
                let names = ask.items.into_iter().filter(|x| x.1).map(|x| x.0).collect();
                self.apply_remember(names, ask.cat, "調整");
            }
        }
    }

    /// Earlier moves (from before this version, or made while memory was off) for this file.
    fn legacy_moves(&self) -> Vec<(usize, Cat)> {
        let subject = self.subject();
        let Some(l) = &self.purchase_ds else { return Vec::new() };
        l.ds.invoices
            .iter()
            .zip(&l.judges)
            .enumerate()
            .filter(|(_, (_, j))| j.included)
            .filter_map(|(i, (v, j))| {
                let key = Overrides::key(&subject, &v.number);
                if !self.ui_learn.legacy_keys.contains(&key) {
                    return None;
                }
                let o = self.overrides.map.get(&key)?;
                let c = o.cat?;
                (c != Cat::Manual && c != j.cat && !items_of(v).is_empty()).then_some((i, c))
            })
            .collect()
    }

    /// Offers once per file and client to remember the items of invoices moved earlier.
    pub(super) fn legacy_banner(&mut self, ui: &mut Ui) {
        let tag = match &self.purchase_ds {
            Some(l) => format!("{}|{}", l.ds.file_name, self.subject()),
            None => return,
        };
        if self.ui_learn.legacy_seen.as_deref() == Some(tag.as_str()) || self.subject().is_empty() {
            return;
        }
        let moves = self.legacy_moves();
        if moves.is_empty() {
            return;
        }
        let clear: Vec<(usize, Cat)> = {
            let l = self.purchase_ds.as_ref().unwrap();
            moves.iter().copied().filter(|&(i, c)| c == Cat::Yes || items_of(&l.ds.invoices[i]).len() == 1).collect()
        };
        let several = moves.len() - clear.len();
        let mut act = None;
        egui::Frame::new().fill(ui.visuals().faint_bg_color).corner_radius(8.0).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("{} 這個檔有 {} 張以前手動移過，要把它們的品名記起來嗎？", ic::BRAIN, moves.len())).strong());
            let mut sub = format!("{} 張可以直接記住", clear.len());
            if several > 0 {
                sub.push_str(&format!("；{several} 張是多個品項移到不可扣，要逐張勾是哪幾項（打開發票按「記住品名」）"));
            }
            ui.label(RichText::new(sub).size(12.0).weak());
            ui.horizontal(|ui| {
                if !clear.is_empty() && style::primary(ui, &format!("記住 {} 張的品名", clear.len())).clicked() {
                    act = Some(true);
                }
                if ui.button("不用").clicked() {
                    act = Some(false);
                }
            });
        });
        ui.add_space(4.0);
        if let Some(go) = act {
            self.ui_learn.legacy_seen = Some(tag);
            if go {
                let l = self.purchase_ds.as_ref().unwrap();
                let rules = &self.rules;
                let mut by_cat: HashMap<Cat, Vec<String>> = HashMap::new();
                let mut vague = 0;
                for &(i, c) in &clear {
                    for n in items_of(&l.ds.invoices[i]) {
                        if memory::too_vague(&n, rules) {
                            vague += 1;
                        } else {
                            by_cat.entry(c).or_default().push(n);
                        }
                    }
                }
                // a name moved both ways: the 不可扣 answer wins, it is the safer one
                let no: Vec<String> = by_cat.remove(&Cat::No).unwrap_or_default();
                let no_keys: Vec<String> = no.iter().map(|n| memory::key_of(n)).collect();
                let yes: Vec<String> = by_cat.remove(&Cat::Yes).unwrap_or_default().into_iter().filter(|n| !no_keys.contains(&memory::key_of(n))).collect();
                self.apply_remember(yes, Cat::Yes, "舊紀錄");
                self.apply_remember(no, Cat::No, "舊紀錄");
                if vague > 0 {
                    self.toast(format!("{vague} 個名稱太模糊沒有記，要記的話打開那張發票按「記住品名」"));
                }
            }
        }
    }

    /// The 記住的品名 section of 判斷規則: this client's names, with search, change, delete, undo.
    pub(super) fn learned_section(&mut self, ui: &mut Ui) {
        let client = self.subject();
        let dark = style::is_dark(ui);
        let n_client = self.memory.count_for(&client);
        let title = if client.is_empty() { "記住的品名（先填主體統編）".to_string() } else { format!("記住的品名：{client} 共 {n_client} 個") };
        egui::CollapsingHeader::new(RichText::new(format!("{} {title}", ic::BRAIN)).strong()).id_salt("learned").default_open(true).show(ui, |ui| {
            ui.label(RichText::new("在進項判斷把發票移到可扣或不可扣時記下的品名，只用在這家客戶。判斷時先看這裡，再看下面的規則。日期、時間和長數字不算在名稱裡。").size(12.0).weak());
            if client.is_empty() {
                return;
            }
            let n_inv = self.purchase_ds.as_ref().map(|l| l.ds.invoices.len()).unwrap_or(0);
            let stale = !matches!(&self.ui_learn.hits, Some((c, n, k, _)) if *c == client && *n == self.memory.list.len() && *k == n_inv);
            if stale {
                self.ui_learn.hits = Some((client.clone(), self.memory.list.len(), n_inv, self.memory_hits()));
            }
            let hits = self.ui_learn.hits.as_ref().map(|h| h.3.clone()).unwrap_or_default();
            if !matches!(&self.ui_learn.conflicts, Some((c, r, _)) if *c == client && *r == self.rules) {
                let map = self
                    .memory
                    .list
                    .iter()
                    .filter(|e| e.client == client)
                    .filter_map(|e| crate::classify::item_rule(&e.name, &self.rules).filter(|(c, _)| Some(*c) != e.cat).map(|x| (e.key.clone(), x)))
                    .collect();
                self.ui_learn.conflicts = Some((client.clone(), self.rules.clone(), map));
            }
            let conflicts = self.ui_learn.conflicts.as_ref().map(|c| c.2.clone()).unwrap_or_default();
            let mut set_cat: Option<(usize, Cat)> = None;
            let mut delete: Option<usize> = None;
            let mut undo = false;
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.ui_learn.search).id_salt("learn_search").desired_width(200.0).hint_text(format!("{} 搜尋品名", ic::MAGNIFYING_GLASS)));
                for (lab, v) in [("全部", None), ("可扣", Some(Cat::Yes)), ("不可扣", Some(Cat::No))] {
                    if ui.selectable_label(self.ui_learn.only == v, lab).clicked() {
                        self.ui_learn.only = v;
                    }
                }
                if self.purchase_ds.is_some() {
                    ui.checkbox(&mut self.ui_learn.only_used, "只看這次檔案用到的");
                }
                if !conflicts.is_empty() || self.ui_learn.only_conflicts {
                    ui.checkbox(&mut self.ui_learn.only_conflicts, format!("只看跟規則不同的（{}）", conflicts.len()))
                        .on_hover_text("這些品名照你記住的算；下面的規則現在會判成別的。要照規則就刪掉，要保留就不用動");
                }
                let n = self.ui_learn.undo.len();
                if ui.add_enabled(n > 0, egui::Button::new(format!("{} 復原", ic::ARROW_U_UP_LEFT))).on_hover_text(format!("可以復原 {n} 步")).clicked() {
                    undo = true;
                }
            });
            let q = self.ui_learn.search.trim().to_lowercase();
            let qk = memory::key_of(&q);
            let rows: Vec<usize> = (0..self.memory.list.len())
                .rev() // newest first
                .filter(|&i| {
                    let e = &self.memory.list[i];
                    e.client == client
                        && self.ui_learn.only.is_none_or(|c| e.cat == Some(c))
                        && (!self.ui_learn.only_used || hits.contains_key(&e.key))
                        && (!self.ui_learn.only_conflicts || conflicts.contains_key(&e.key))
                        && (q.is_empty() || e.name.to_lowercase().contains(&q) || (!qk.is_empty() && e.key.contains(&qk)))
                })
                .collect();
            if rows.is_empty() {
                ui.label(RichText::new(if n_client == 0 { "還沒有記住的品名。在進項判斷移動發票時就會記下來。" } else { "沒有符合的品名" }).weak());
            } else {
                let now = Instant::now();
                let motion = style::motion_on(ui);
                let row_h = 26.0;
                TableBuilder::new(ui)
                    .id_salt("learned_table")
                    .striped(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .max_scroll_height(360.0)
                    .column(Column::remainder().at_least(180.0).clip(true))
                    .column(Column::exact(250.0))
                    .column(Column::exact(80.0))
                    .column(Column::exact(130.0))
                    .column(Column::exact(70.0))
                    .header(22.0, |mut h| {
                        for t in ["品名", "判斷", "這次用到", "記下時間", ""] {
                            h.col(|ui| {
                                ui.label(RichText::new(t).size(12.0).weak());
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(row_h, rows.len(), |mut row| {
                            let i = rows[row.index()];
                            let e = &self.memory.list[i];
                            // a name just remembered fades in from the accent colour
                            let glow = if motion { self.ui_learn.flash.get(&e.key).map(|t| 1.0 - (now.duration_since(*t).as_secs_f32() / 1.6)).filter(|a| *a > 0.0) } else { None };
                            row.col(|ui| {
                                if let Some(a) = glow {
                                    ui.painter().rect_filled(ui.max_rect(), 4.0, style::accent(dark).gamma_multiply(0.25 * a));
                                    ui.ctx().request_repaint();
                                }
                                let r = ui.label(e.name.as_str());
                                let mut tip = format!("比對用的名稱：{}", e.key);
                                if let Some(p) = e.prev {
                                    tip.push_str(&format!("\n原本記{}，後來改成{}", p.label(), e.cat.map(Cat::label).unwrap_or("")));
                                }
                                if e.from == "舊紀錄" {
                                    tip.push_str("\n從以前的手動調整轉過來");
                                }
                                r.on_hover_text(tip);
                            });
                            row.col(|ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    for c in [Cat::Yes, Cat::No] {
                                        let t = RichText::new(c.label()).color(style::cat_color(c, dark));
                                        if ui.add(egui::Button::selectable(e.cat == Some(c), t)).clicked() && e.cat != Some(c) {
                                            set_cat = Some((i, c));
                                        }
                                    }
                                    if e.prev.is_some() {
                                        ui.label(RichText::new(ic::ARROWS_CLOCKWISE).size(12.0).weak()).on_hover_text("改過");
                                    }
                                    if let Some((c, kw)) = conflicts.get(&e.key) {
                                        ui.label(RichText::new(format!("規則：{}", c.label())).size(12.0).color(ui.visuals().warn_fg_color))
                                            .on_hover_text(format!("品名有「{kw}」，規則現在會判成{}；記住的優先", c.label()));
                                    }
                                });
                            });
                            row.col(|ui| {
                                match hits.get(&e.key) {
                                    Some(n) => ui.label(format!("{n} 張")),
                                    None => ui.label(RichText::new("—").weak()),
                                };
                            });
                            row.col(|ui| {
                                ui.label(RichText::new(e.at.as_str()).size(12.0).weak());
                            });
                            row.col(|ui| {
                                if self.ui_learn.confirm_delete == Some(i) {
                                    if ui.small_button(RichText::new("確定刪").color(ui.visuals().error_fg_color)).clicked() {
                                        delete = Some(i);
                                    }
                                } else if ui.small_button(ic::TRASH).on_hover_text("刪掉，下次照規則判斷").clicked() {
                                    self.ui_learn.confirm_delete = Some(i);
                                }
                            });
                        });
                    });
            }
            if let Some((i, c)) = set_cat {
                self.push_undo();
                let name = self.memory.list[i].name.clone();
                self.memory.remember(&name, c, &client, "調整");
                let key = self.memory.list[i].key.clone();
                self.ui_learn.flash.insert(key.clone(), Instant::now());
                self.save_memory();
                self.rejudge_after_memory(Some([key].into()));
            }
            if let Some(i) = delete {
                self.push_undo();
                let key = self.memory.list[i].key.clone();
                self.memory.remove(i);
                self.ui_learn.confirm_delete = None;
                self.save_memory();
                self.rejudge_after_memory(Some([key].into()));
            }
            if undo && let Some(prev) = self.ui_learn.undo.pop() {
                self.memory.list = prev;
                self.memory.reindex();
                self.save_memory();
                self.rejudge_after_memory(None);
                self.toast("已復原上一步");
            }
        });
    }
}
