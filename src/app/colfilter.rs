//! Excel-style column filters: click a column title to tick which values to show and to sort.

use std::collections::{BTreeSet, HashMap};

use eframe::egui;
use egui::containers::menu::{MenuButton, MenuConfig};
use egui::{PopupCloseBehavior, RichText, Ui};
use egui_phosphor::regular as ic;

#[derive(Default)]
pub struct ColFilters {
    /// column → values to keep; a column that isn't here keeps everything
    keep: HashMap<&'static str, BTreeSet<String>>,
    /// text typed in a column's value search
    find: HashMap<&'static str, String>,
    /// (column, descending)
    pub sort: Option<(&'static str, bool)>,
}

/// The longest value text shown in a filter list (full text on hover).
const SHOW: usize = 42;

impl ColFilters {
    /// A text that changes whenever what the filters keep or the sort changes (for caching views).
    pub fn key(&self) -> String {
        let mut cols: Vec<_> = self.keep.iter().collect();
        cols.sort_by_key(|(c, _)| **c);
        format!("{cols:?}{:?}", self.sort)
    }

    pub fn keeps(&self, col: &str, val: &str) -> bool {
        self.keep.get(col).is_none_or(|s| s.contains(val))
    }
    pub fn active(&self, col: &str) -> bool {
        self.keep.contains_key(col)
    }
    /// Some column is filtered (a sort alone is not a filter).
    pub fn filtering(&self) -> bool {
        !self.keep.is_empty()
    }
    /// For a column that holds several values per row (品名): the row stays when any value is kept.
    pub fn keeps_any<'a>(&self, col: &str, mut vals: impl Iterator<Item = &'a str>) -> bool {
        !self.active(col) || vals.any(|v| self.keeps(col, v))
    }
    pub fn clear(&mut self) {
        self.keep.clear();
        self.find.clear();
        self.sort = None;
    }
    pub fn clear_col(&mut self, col: &str) {
        self.keep.remove(col);
    }
    pub fn set_only(&mut self, col: &'static str, vals: impl IntoIterator<Item = String>) {
        self.keep.insert(col, vals.into_iter().collect());
    }
    /// The single value a column is filtered to, if it is filtered to exactly one.
    pub fn only_one(&self, col: &str) -> Option<&str> {
        self.keep.get(col).filter(|s| s.len() == 1).and_then(|s| s.iter().next()).map(|s| s.as_str())
    }
    /// Short text of what is filtered, for the line above the table.
    pub fn summary(&self) -> String {
        let mut cols: Vec<_> = self.keep.iter().collect();
        cols.sort_by_key(|(k, _)| *k);
        cols.iter()
            .map(|(k, v)| {
                let shown: Vec<String> = v.iter().take(3).map(|s| short(s, 12)).collect();
                let more = if v.len() > 3 { format!(" 等 {} 個", v.len()) } else { String::new() };
                if v.is_empty() { format!("{k}：無") } else { format!("{k}：{}{more}", shown.join("、")) }
            })
            .collect::<Vec<_>>()
            .join("　")
    }

    /// A column title that opens the filter. `values` gives every value in the column with its
    /// count (only called while the list is open); `None` means the column can only be sorted.
    pub fn header(&mut self, ui: &mut Ui, col: &'static str, values: Option<&dyn Fn() -> Vec<(String, usize)>>) {
        let on = self.active(col);
        let sort_mark = match self.sort {
            Some((c, false)) if c == col => format!(" {}", ic::SORT_ASCENDING),
            Some((c, true)) if c == col => format!(" {}", ic::SORT_DESCENDING),
            _ => String::new(),
        };
        let funnel = if on { ic::FUNNEL } else { ic::CARET_DOWN };
        let mut text = RichText::new(format!("{col}{sort_mark} {funnel}")).strong();
        if on {
            text = text.color(ui.visuals().selection.stroke.color);
        }
        let btn = egui::Button::new(text).frame(false);
        let cfg = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        let (resp, _) = MenuButton::from_button(btn).config(cfg).ui(ui, |ui| {
            ui.set_min_width(220.0);
            ui.set_max_width(320.0);
            ui.horizontal(|ui| {
                let asc = self.sort == Some((col, false));
                let desc = self.sort == Some((col, true));
                if ui.selectable_label(asc, format!("{} 由小到大", ic::SORT_ASCENDING)).clicked() {
                    self.sort = if asc { None } else { Some((col, false)) };
                }
                if ui.selectable_label(desc, format!("{} 由大到小", ic::SORT_DESCENDING)).clicked() {
                    self.sort = if desc { None } else { Some((col, true)) };
                }
            });
            let Some(values) = values else { return };
            ui.separator();
            let all = values();
            let f = {
                let find = self.find.entry(col).or_default();
                if all.len() > 8 {
                    ui.add(egui::TextEdit::singleline(find).hint_text(format!("{} 找值", ic::MAGNIFYING_GLASS)).desired_width(280.0));
                }
                find.trim().to_string()
            };
            let shown: Vec<&(String, usize)> = all.iter().filter(|(v, _)| f.is_empty() || v.contains(&f)).collect();
            ui.horizontal(|ui| {
                if ui.small_button("全選").clicked() {
                    if f.is_empty() {
                        self.keep.remove(col);
                    } else {
                        let set = self.keep.entry(col).or_insert_with(|| all.iter().map(|(v, _)| v.clone()).collect());
                        set.extend(shown.iter().map(|(v, _)| v.clone()));
                    }
                }
                if ui.small_button("全不選").clicked() {
                    let set = self.keep.entry(col).or_insert_with(|| all.iter().map(|(v, _)| v.clone()).collect());
                    if f.is_empty() {
                        set.clear();
                    } else {
                        for (v, _) in &shown {
                            set.remove(v);
                        }
                    }
                }
                if self.keep.contains_key(col) && ui.small_button(format!("{} 清除", ic::X)).clicked() {
                    self.keep.remove(col);
                }
            });
            let few = shown.len() <= 12;
            let list = |ui: &mut Ui| {
                for (v, n) in shown {
                    let mut on = self.keeps(col, v);
                    let label = if v.is_empty() { "（空白）".to_string() } else { short(v, SHOW) };
                    let r = ui.checkbox(&mut on, format!("{label}　{n}"));
                    let r = if v.chars().count() > SHOW { r.on_hover_text(v.as_str()) } else { r };
                    if r.changed() {
                        let set = self.keep.entry(col).or_insert_with(|| all.iter().map(|(x, _)| x.clone()).collect());
                        if on {
                            set.insert(v.clone());
                        } else {
                            set.remove(v);
                        }
                        if set.len() == all.len() {
                            self.keep.remove(col);
                        }
                    }
                }
            };
            if few {
                list(ui);
            } else {
                egui::ScrollArea::vertical().max_height(320.0).min_scrolled_height(320.0).show(ui, list);
            }
        });
        resp.on_hover_text("點一下可以篩選或排序");
    }
}

/// Distinct values with counts, most common first.
pub fn count<'a>(it: impl Iterator<Item = String> + 'a) -> Vec<(String, usize)> {
    let mut m: HashMap<String, usize> = HashMap::new();
    for v in it {
        *m.entry(v).or_default() += 1;
    }
    let mut v: Vec<(String, usize)> = m.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

/// Same values sorted by value (dates, amounts as text).
pub fn count_sorted<'a>(it: impl Iterator<Item = String> + 'a) -> Vec<(String, usize)> {
    let mut v = count(it);
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

pub fn short(s: &str, n: usize) -> String {
    if s.chars().count() > n { format!("{}…", s.chars().take(n).collect::<String>()) } else { s.to_string() }
}

/// A 備註 grouped by its rule: names inside 「」 and numbers become …, so the same rule groups together.
pub fn reason_kind(reason: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    let mut last_digit = false;
    for c in reason.chars() {
        match c {
            '「' => {
                depth += 1;
                if depth == 1 {
                    out.push_str("「…」");
                }
            }
            '」' => depth = (depth - 1i32).max(0),
            _ if depth > 0 => {}
            c if c.is_ascii_digit() || c == ',' && last_digit => {
                if !last_digit {
                    out.push('#');
                }
                last_digit = true;
                continue;
            }
            _ => out.push(c),
        }
        last_digit = false;
    }
    out
}

/// Every 品名 in a set of invoices, each counted once per invoice that has it.
pub fn item_names<'a>(invoices: impl Iterator<Item = &'a crate::model::Invoice>) -> Vec<(String, usize)> {
    count(invoices.flat_map(|v| {
        let mut n: Vec<String> = v.lines.iter().map(|x| x.name.clone()).collect();
        n.sort();
        n.dedup();
        n
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reason_groups() {
        assert_eq!(reason_kind("第 1 項「選物鏡框」沒有對到規則，查賣方：行業 471200 百貨公司"), "第 # 項「…」沒有對到規則，查賣方：行業 # 百貨公司");
        assert_eq!(reason_kind("品名有「停車」：停車費"), "品名有「…」：停車費");
    }
}
