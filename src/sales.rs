//! 銷項彙總: B2C 含稅拆稅, 只計「開立已確認」, plus checks shared with 進項.

use crate::model::*;
use crate::tin;
use std::collections::BTreeMap;

pub const OK_STATUS: &str = "開立已確認";

#[derive(Clone, Debug, Default)]
pub struct SalesCalc {
    pub included: bool,
    pub reason: String, // why excluded, or a note
    pub b2c: bool,
    pub untaxed: i64, // 應稅未稅
    pub zero_rated: i64,
    pub exempt: i64,
    pub tax: i64,
    pub total: i64, // 含稅合計
}

#[derive(Clone, Debug, Default)]
pub struct Totals {
    pub count: usize,
    pub untaxed: i64,
    pub zero_rated: i64,
    pub exempt: i64,
    pub tax: i64,
    pub total: i64,
}

impl Totals {
    pub fn add(&mut self, c: &SalesCalc) {
        self.count += 1;
        self.untaxed += c.untaxed;
        self.zero_rated += c.zero_rated;
        self.exempt += c.exempt;
        self.tax += c.tax;
        self.total += c.total;
    }
    pub fn sales(&self) -> i64 {
        self.untaxed + self.zero_rated + self.exempt
    }
}

#[derive(Clone, Debug, Default)]
pub struct PeriodTotals {
    pub b2b: Totals,
    pub b2c: Totals,
    pub all: Totals,
}

pub fn is_void(status: &str) -> bool {
    status.contains("作廢") || status.contains("註銷")
}

/// Works out one 銷項 invoice. `subject` is the 主體統編.
pub fn calc(v: &Invoice, subject: &str) -> SalesCalc {
    let mut c = SalesCalc::default();
    if v.status != OK_STATUS {
        c.reason = if is_void(&v.status) { format!("{}，不計入", v.status) } else { format!("狀態「{}」不是開立已確認，不計入", v.status) };
        return c;
    }
    if !subject.is_empty() && v.seller_id != subject {
        c.reason = format!("賣方 {} 不是主體 {subject}，不計入", v.seller_id);
        return c;
    }
    c.included = true;
    c.b2c = tin::is_b2c_buyer(&v.buyer_id);
    c.zero_rated = v.zero_rated;
    c.exempt = v.exempt;
    if c.b2c && v.tax == 0 {
        // 含稅金額：/1.05 算未稅，/1.05×0.05 算稅額，各自四捨五入
        c.untaxed = round_div(v.taxable * 100, 105);
        c.tax = round_div(v.taxable * 5, 105);
        c.total = v.taxable + v.zero_rated + v.exempt;
        c.reason = "B2C 含稅拆稅".into();
    } else {
        if c.b2c {
            c.reason = "B2C 但檔案已有稅額，照檔案金額".into();
        }
        c.untaxed = v.taxable;
        c.tax = v.tax;
        c.total = v.total;
    }
    c
}

pub struct SalesReport {
    pub calcs: Vec<SalesCalc>,
    pub periods: BTreeMap<(i32, u32), PeriodTotals>,
    pub all: PeriodTotals,
    pub excluded: usize,
    pub voided: usize,
}

pub fn report(ds: &Dataset, subject: &str) -> SalesReport {
    let calcs: Vec<SalesCalc> = ds.invoices.iter().map(|v| calc(v, subject)).collect();
    let mut periods: BTreeMap<(i32, u32), PeriodTotals> = BTreeMap::new();
    let mut all = PeriodTotals::default();
    let (mut excluded, mut voided) = (0, 0);
    for (v, c) in ds.invoices.iter().zip(&calcs) {
        if !c.included {
            excluded += 1;
            if is_void(&v.status) {
                voided += 1;
            }
            continue;
        }
        let p = period_of(&v.date).unwrap_or((0, 0));
        let e = periods.entry(p).or_default();
        for t in [e, &mut all] {
            if c.b2c { t.b2c.add(c) } else { t.b2b.add(c) }
            t.all.add(c);
        }
    }
    SalesReport { calcs, periods, all, excluded, voided }
}

#[derive(Clone, Debug)]
pub struct Issue {
    pub kind: &'static str, // 類別 for filtering
    pub number: String,     // invoice number, or empty for file-level
    pub text: String,
    pub idx: Option<usize>, // the invoice this is about
    pub rel: Vec<usize>,    // invoices around it (跳號: the numbers before and after the gap)
}

/// Checks that apply to both 銷項 and 進項.
pub fn checks(ds: &Dataset) -> Vec<Issue> {
    let mut out: Vec<Issue> = ds.warnings.iter().map(|w| Issue { kind: "匯入", number: String::new(), text: w.clone(), idx: None, rel: vec![] }).collect();
    for (i, v) in ds.invoices.iter().enumerate() {
        let mut say = |kind: &'static str, t: String| out.push(Issue { kind, number: v.number.clone(), text: t, idx: Some(i), rel: vec![] });
        if v.sales_total != v.taxable + v.zero_rated + v.exempt {
            say("金額不符", format!("銷售額合計 {} 不等於應稅+零稅+免稅 {}", v.sales_total, v.taxable + v.zero_rated + v.exempt));
        }
        let b2c = tin::is_b2c_buyer(&v.buyer_id);
        if !(ds.kind == Kind::Sales && b2c && v.tax == 0) && v.sales_total + v.tax != v.total {
            say("金額不符", format!("銷售額 {} + 稅額 {} 不等於總計 {}", v.sales_total, v.tax, v.total));
        }
        if !b2c {
            let expect = round_div(v.taxable * 5, 100);
            let gap = (v.tax - expect).abs();
            if ds.kind == Kind::Sales && gap > 0 || gap > 1 {
                say("稅額不符", format!("稅額 {} 和應稅銷售額×5% 的 {} 差 {}", v.tax, expect, v.tax - expect));
            }
            let id = if ds.kind == Kind::Sales { &v.buyer_id } else { &v.seller_id };
            if !tin::checksum_ok(id) {
                say("統編檢查碼", format!("統編 {id} 檢查碼不對"));
            }
        }
        if !v.lines.is_empty() {
            let sum: f64 = v.lines.iter().map(|l| l.amount).sum();
            let s = sum.round() as i64;
            if s != v.sales_total && s != v.total && (sum - v.sales_total as f64).abs() > 1.0 && (sum - v.total as f64).abs() > 1.0 {
                say("明細不符", format!("明細金額加總 {s} 對不上銷售額 {} 或總計 {}", v.sales_total, v.total));
            }
        } else if !ds.detail.rows.is_empty() {
            say("沒有明細", "沒有明細".into());
        }
    }
    if ds.kind == Kind::Sales {
        let pos: std::collections::HashMap<&str, usize> = ds.invoices.iter().enumerate().map(|(i, v)| (v.number.trim(), i)).collect();
        for (track, from, to) in gaps(ds) {
            let t = if from == to { format!("{track}{from:08} 不在檔案裡") } else { format!("{track}{from:08} 到 {track}{to:08} 共 {} 號不在檔案裡", to - from + 1) };
            let rel = [format!("{track}{:08}", from - 1), format!("{track}{:08}", to + 1)].iter().filter_map(|n| pos.get(n.as_str()).copied()).collect();
            let number = if from == to { format!("{track}{from:08}") } else { format!("{track}{from:08}～{to:08}") };
            out.push(Issue { kind: "跳號", number, text: format!("{t}（可能作廢、空白未使用或沒匯出，要回平台查）"), idx: None, rel });
        }
    }
    out
}

/// Missing numbers inside each 字軌's used range: (字軌, first missing, last missing).
pub fn gaps(ds: &Dataset) -> Vec<(String, u64, u64)> {
    let mut by: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    for v in &ds.invoices {
        let n = v.number.trim();
        if n.len() == 10 && n[..2].chars().all(|c| c.is_ascii_uppercase()) {
            if let Ok(x) = n[2..].parse::<u64>() {
                by.entry(n[..2].to_string()).or_default().push(x);
            }
        }
    }
    let mut out = Vec::new();
    for (t, mut v) in by {
        v.sort_unstable();
        v.dedup();
        for w in v.windows(2) {
            // a jump of more than 50 is another 配號 roll, not a gap
            if w[1] > w[0] + 1 && w[1] - w[0] <= 50 {
                out.push((t.clone(), w[0] + 1, w[1] - 1));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn inv(no: &str, buyer: &str, taxable: i64, tax: i64, status: &str) -> Invoice {
        Invoice {
            number: no.into(),
            status: status.into(),
            date: "2026-11-05 10:00:00".into(),
            buyer_id: buyer.into(),
            seller_id: "04595257".into(),
            taxable,
            sales_total: taxable,
            tax,
            total: taxable + tax,
            tax_type: "應稅".into(),
            ..Default::default()
        }
    }
    #[test]
    fn b2c_split_and_status() {
        let ds = Dataset {
            kind: Kind::Sales,
            file_name: "x".into(),
            stem: "x".into(),
            head: Sheet::default(),
            detail: Sheet::default(),
            invoices: vec![
                inv("AB00000001", "0000000000", 147000, 0, OK_STATUS),
                inv("AB00000002", "12345675", 10000, 500, OK_STATUS),
                inv("AB00000003", "0000000000", 100, 0, OK_STATUS),
                inv("AB00000005", "12345675", 9999, 500, "作廢已確認"),
            ],
            warnings: vec![],
        };
        let r = report(&ds, "04595257");
        assert_eq!(r.all.b2c.untaxed, 140000 + 95);
        assert_eq!(r.all.b2c.tax, 7000 + 5);
        assert_eq!(r.all.b2c.total, 147100);
        assert_eq!(r.all.b2b.untaxed, 10000);
        assert_eq!(r.all.all.tax, 7005 + 500);
        assert_eq!(r.voided, 1);
        assert_eq!(r.periods.len(), 1);
        assert_eq!(gaps(&ds), vec![("AB".to_string(), 4, 4)]);
    }
}
