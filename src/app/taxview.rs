//! The 應稅 / 零稅率 / 免稅 summary shared by the 銷項 and 進項 pages.
use super::*;

/// One part of an invoice's amount; an invoice can have several (混合).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Taxable,
    Zero,
    Exempt,
}

impl Part {
    pub fn label(self) -> &'static str {
        match self {
            Part::Taxable => "應稅",
            Part::Zero => "零稅率",
            Part::Exempt => "免稅",
        }
    }
    pub fn has(self, c: &sales::SalesCalc) -> bool {
        match self {
            Part::Taxable => c.has_taxable(),
            Part::Zero => c.zero_rated != 0,
            Part::Exempt => c.exempt != 0,
        }
    }
}

pub use crate::sales::kind_label;

/// Counts and sums by part.
#[derive(Clone, Debug, Default)]
pub struct Sum {
    pub count: usize,
    pub t: Totals,
}

impl Sum {
    pub fn add(&mut self, c: &sales::SalesCalc) {
        self.count += 1;
        self.t.add(c);
    }
    /// True when an invoice is counted under two parts (a 混合 invoice).
    pub fn overlaps(&self) -> bool {
        self.t.taxable_count + self.t.zero_count + self.t.exempt_count > self.count
    }
}

/// The card: 全部合計 on the left, and 應稅 / 零稅率 / 免稅 with count, 未稅, 稅額 and 含稅 on the
/// right. A row of a part can be pressed to show only invoices with that part; returns the press.
/// `picked` is the part shown now; `filtered` says the sums are of the filtered invoices.
pub fn card(ui: &mut Ui, id: &str, s: &Sum, picked: Option<Part>, filtered: bool) -> Option<Option<Part>> {
    let mut press = None;
    let weak = ui.visuals().weak_text_color();
    egui::Frame::group(ui.style()).corner_radius(10.0).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
        // side by side when there is room, else the total above the table
        let wide = ui.available_width() > 640.0;
        let mut body = |ui: &mut Ui| {
            let left = ui.vertical(|ui| {
                ui.set_min_width(170.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                let acc = style::accent(style::is_dark(ui));
                if filtered {
                    ui.label(RichText::new(format!("{} 篩選後合計（含稅）", ic::FUNNEL)).size(13.0).color(acc));
                } else {
                    ui.label(RichText::new("全部合計（含稅）").size(13.0).color(weak));
                }
                let v = fmt_money(s.t.grand());
                let size = if v.chars().count() > 14 { 18.0 } else { 24.0 };
                ui.label(RichText::new(v).size(size).strong());
                ui.label(RichText::new(format!("{} 張", s.count)).size(12.0).color(weak));
                ui.label(RichText::new("應稅含稅＋零稅率＋免稅").size(12.0).color(weak));
            });
            // a line between the two halves, as tall as the content (a Separator here would take the
            // whole page height)
            let x = ui.cursor().left() + 4.0;
            if wide {
                ui.add_space(12.0);
            } else {
                ui.add_space(4.0);
            }
            let right = ui.vertical(|ui| {
                egui::Grid::new(id).num_columns(5).spacing([18.0, 4.0]).show(ui, |ui| {
                    ui.label("");
                    for (h, w) in [("張數", 56.0), ("未稅", 90.0), ("稅額", 80.0), ("含稅", 90.0)] {
                        super::num_cell_w(ui, RichText::new(h).size(12.0).color(weak), w);
                    }
                    ui.end_row();
                    let rows = [
                        (Part::Taxable, s.t.taxable_count, s.t.untaxed, Some(s.t.tax), s.t.total),
                        (Part::Zero, s.t.zero_count, s.t.zero_rated, None, s.t.zero_rated),
                        (Part::Exempt, s.t.exempt_count, s.t.exempt, None, s.t.exempt),
                    ];
                    for (p, n, untaxed, tax, total) in rows {
                        if p != Part::Taxable && n == 0 {
                            continue;
                        }
                        let on = picked == Some(p);
                        let r = ui.selectable_label(on, RichText::new(p.label()).strong());
                        let r = style::named(r.on_hover_text(if on { "再按一次顯示全部" } else { "只看有這部分金額的發票" }), &format!("只看{}", p.label()));
                        if r.clicked() {
                            press = Some(if on { None } else { Some(p) });
                        }
                        super::num_cell_w(ui, RichText::new(n.to_string()), 56.0);
                        super::num_cell_w(ui, RichText::new(fmt_money(untaxed)), 90.0);
                        super::num_cell_w(ui, RichText::new(tax.map(fmt_money).unwrap_or_else(|| "—".into())).color(if tax.is_none() { weak } else { ui.visuals().text_color() }), 80.0);
                        super::num_cell_w(ui, RichText::new(fmt_money(total)), 90.0);
                        ui.end_row();
                    }
                });
                if s.t.zero_count == 0 && s.t.exempt_count == 0 {
                    ui.label(RichText::new("沒有零稅率、免稅的發票").size(12.0).color(weak));
                } else if s.overlaps() {
                    ui.label(RichText::new("混合課稅的發票同時算在應稅和零稅率／免稅，張數加起來會比總張數多").size(12.0).color(weak));
                }
            });
            if wide {
                let y = left.response.rect.top().min(right.response.rect.top())..=left.response.rect.bottom().max(right.response.rect.bottom());
                ui.painter().vline(x, y, ui.visuals().widgets.noninteractive.bg_stroke);
            }
        };
        if wide {
            ui.horizontal_top(|ui| body(ui));
        } else {
            body(ui);
        }
    });
    press
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c(untaxed: i64, tax: i64, zero: i64, exempt: i64) -> sales::SalesCalc {
        sales::SalesCalc { included: true, untaxed, tax, total: untaxed + tax, zero_rated: zero, exempt, ..Default::default() }
    }
    #[test]
    fn parts_and_labels() {
        assert_eq!(kind_label(&c(100, 5, 0, 0)), "應稅");
        assert_eq!(kind_label(&c(0, 0, 0, 476)), "免稅");
        assert_eq!(kind_label(&c(0, 0, 900, 0)), "零稅率");
        assert_eq!(kind_label(&c(4113, 206, 0, 2676)), "混合");
        assert_eq!(kind_label(&c(0, 0, 0, 0)), "應稅"); // an all-zero invoice still counts once
        let mut s = Sum::default();
        for x in [c(100, 5, 0, 0), c(0, 0, 0, 476), c(4113, 206, 0, 2676)] {
            s.add(&x);
        }
        assert_eq!((s.count, s.t.taxable_count, s.t.exempt_count), (3, 2, 2));
        assert!(s.overlaps());
        assert_eq!(s.t.grand(), 105 + 476 + 4319 + 2676);
    }
}
