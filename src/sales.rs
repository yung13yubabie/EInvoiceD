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
    /// buyer 統編 blank or not 8 digits: not B2C, file figures kept, listed in 檢核
    pub odd_buyer: bool,
    pub untaxed: i64, // 應稅未稅
    pub zero_rated: i64,
    pub exempt: i64,
    pub tax: i64,
    pub total: i64, // 應稅含稅 = 應稅未稅 + 稅額; 零稅率 and 免稅 are not in it
}

impl SalesCalc {
    /// Has an 應稅 part (an invoice with no amount at all counts as 應稅 once).
    pub fn has_taxable(&self) -> bool {
        self.untaxed != 0 || self.tax != 0 || (self.zero_rated == 0 && self.exempt == 0)
    }
    /// Everything on the invoice: 應稅含稅 + 零稅率 + 免稅.
    pub fn grand(&self) -> i64 {
        self.total + self.zero_rated + self.exempt
    }
}

#[derive(Clone, Debug, Default)]
pub struct Totals {
    pub count: usize,
    /// invoices with an 應稅 part, and with any 零稅率 / 免稅 amount (a 混合 one is in two)
    pub taxable_count: usize,
    pub zero_count: usize,
    pub exempt_count: usize,
    pub untaxed: i64,
    pub zero_rated: i64,
    pub exempt: i64,
    pub tax: i64,
    pub total: i64,
}

impl Totals {
    pub fn add(&mut self, c: &SalesCalc) {
        self.count += 1;
        self.taxable_count += c.has_taxable() as usize;
        self.zero_count += (c.zero_rated != 0) as usize;
        self.exempt_count += (c.exempt != 0) as usize;
        self.untaxed += c.untaxed;
        self.zero_rated += c.zero_rated;
        self.exempt += c.exempt;
        self.tax += c.tax;
        self.total += c.total;
    }
    pub fn merge(&mut self, o: &Totals) {
        self.count += o.count;
        self.taxable_count += o.taxable_count;
        self.zero_count += o.zero_count;
        self.exempt_count += o.exempt_count;
        self.untaxed += o.untaxed;
        self.zero_rated += o.zero_rated;
        self.exempt += o.exempt;
        self.tax += o.tax;
        self.total += o.total;
    }
    /// 全部合計: 應稅含稅 + 零稅率 + 免稅.
    pub fn grand(&self) -> i64 {
        self.total + self.zero_rated + self.exempt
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
    c.odd_buyer = tin::odd_buyer(&v.buyer_id);
    let b2c = c.b2c;
    amounts(v, b2c, &mut c);
    if c.reason.is_empty() && c.odd_buyer {
        c.reason = "買方統編空白或不是 8 碼，沒有逆推，照檔案金額".into();
    }
    c
}

/// 課稅別 as worked out from the amounts: 應稅, 零稅率, 免稅 or 混合.
pub fn kind_label(c: &SalesCalc) -> &'static str {
    let parts = [c.has_taxable(), c.zero_rated != 0, c.exempt != 0].iter().filter(|x| **x).count();
    if parts > 1 {
        "混合"
    } else if c.zero_rated != 0 {
        "零稅率"
    } else if c.exempt != 0 {
        "免稅"
    } else {
        "應稅"
    }
}

/// A 進項 invoice's amounts by 課稅別 (never back-calculated: the buyer is the client).
pub fn purchase_amounts(v: &Invoice) -> SalesCalc {
    let mut c = SalesCalc { included: true, ..Default::default() };
    amounts(v, false, &mut c);
    c
}

/// The amounts of one invoice in 應稅 (未稅, 稅額, 含稅), 零稅率 and 免稅, by its 課稅別.
/// `back_calc` is true only for a 銷項 invoice to a consumer (買方統編 all zeros): its 應稅 part is
/// 含稅 and is split. 進項 never is. Used by both pages, the exports and the cover.
pub fn amounts(v: &Invoice, back_calc: bool, c: &mut SalesCalc) {
    c.zero_rated = v.zero_rated;
    c.exempt = v.exempt;
    // a whole 免稅 or 零稅率 invoice is never split: no tax in it, whichever column holds the amount
    let whole = |v: &Invoice| {
        if v.sales_total != 0 { v.sales_total } else { v.total }
    };
    match tax_kind(v) {
        TaxKind::Exempt if v.tax == 0 => {
            (c.untaxed, c.tax, c.total, c.zero_rated) = (0, 0, 0, 0);
            c.exempt = whole(v);
            c.reason = "免稅，整張另計，不拆稅".into();
            return;
        }
        TaxKind::ZeroRated if v.tax == 0 => {
            (c.untaxed, c.tax, c.total, c.exempt) = (0, 0, 0, 0);
            c.zero_rated = whole(v);
            c.reason = "零稅率，整張另計，不拆稅".into();
            return;
        }
        TaxKind::Exempt | TaxKind::ZeroRated => {
            // 課稅別 and a tax amount disagree: keep the file's figures (also listed in 檢核)
            c.untaxed = v.taxable;
            c.tax = v.tax;
            c.total = v.taxable + v.tax;
            c.reason = format!("課稅別「{}」但有稅額 {}，照檔案金額", v.tax_type.trim(), v.tax);
            return;
        }
        _ => {}
    }
    if back_calc && v.tax == 0 {
        // 含稅金額：/1.05 算未稅，/1.05×0.05 算稅額，各自四捨五入；混合發票只拆應稅的部分
        c.untaxed = round_div(v.taxable * 100, 105);
        c.tax = round_div(v.taxable * 5, 105);
        c.total = v.taxable;
        c.reason = if v.zero_rated != 0 || v.exempt != 0 { "B2C 含稅拆稅（只拆應稅部分，零稅率、免稅另計）".into() } else { "B2C 含稅拆稅".into() };
    } else {
        if back_calc {
            c.reason = "B2C 但檔案已有稅額，照檔案金額".into();
        }
        c.untaxed = v.taxable;
        c.tax = v.tax;
        c.total = v.taxable + v.tax;
        if c.reason.is_empty() && (v.zero_rated != 0 || v.exempt != 0) {
            c.reason = "混合課稅：應稅照檔案金額，零稅率、免稅另計".into();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaxKind {
    Taxable,
    ZeroRated,
    Exempt,
    Mixed,
    Other,
}

/// 課稅別 as the platform writes it: 應稅, 零稅率, 免稅, 混合應稅與免稅或零稅率, or empty.
pub fn tax_kind(v: &Invoice) -> TaxKind {
    let t = v.tax_type.trim();
    if t.is_empty() || t == "應稅" || t == "特種應稅" {
        TaxKind::Taxable
    } else if t.contains("混合") {
        TaxKind::Mixed
    } else if t.contains("零稅") {
        TaxKind::ZeroRated
    } else if t.contains("免稅") {
        TaxKind::Exempt
    } else {
        TaxKind::Other
    }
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
            if c.b2c {
                t.b2c.add(c)
            } else {
                t.b2b.add(c)
            }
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
        match tax_kind(v) {
            TaxKind::Exempt | TaxKind::ZeroRated if v.tax != 0 => {
                say("課稅別不符", format!("課稅別「{}」卻有稅額 {}，照檔案金額計算，請確認", v.tax_type.trim(), v.tax));
            }
            _ => {}
        }
        let b2c = tin::is_b2c_buyer(&v.buyer_id);
        if !(ds.kind == Kind::Sales && b2c && v.tax == 0) && v.sales_total + v.tax != v.total {
            say("金額不符", format!("銷售額 {} + 稅額 {} 不等於總計 {}", v.sales_total, v.tax, v.total));
        }
        if ds.kind == Kind::Sales && tin::odd_buyer(&v.buyer_id) {
            let t = if v.buyer_id.trim().is_empty() { "買方統編空白".to_string() } else { format!("買方統編「{}」不是 8 碼", v.buyer_id.trim()) };
            say("買方統編", format!("{t}，不算 B2C、沒有逆推，照檔案金額"));
        } else if !b2c {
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
        if n.len() == 10
            && n.is_ascii()
            && n[..2].chars().all(|c| c.is_ascii_uppercase())
            && let Ok(x) = n[2..].parse::<u64>()
        {
            by.entry(n[..2].to_string()).or_default().push(x);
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
    fn ds_of(invoices: Vec<Invoice>) -> Dataset {
        Dataset { kind: Kind::Sales, file_name: "x".into(), stem: "x".into(), head: Sheet::default(), detail: Sheet::default(), invoices, warnings: vec![] }
    }
    fn kind(mut v: Invoice, kind: &str, taxable: i64, zero: i64, exempt: i64, tax: i64) -> Invoice {
        v.tax_type = kind.into();
        v.taxable = taxable;
        v.zero_rated = zero;
        v.exempt = exempt;
        v.sales_total = taxable + zero + exempt;
        v.tax = tax;
        v.total = v.sales_total + tax;
        v
    }
    #[test]
    fn tax_kinds_and_buyers() {
        let base = |no: &str, buyer: &str| inv(no, buyer, 0, 0, OK_STATUS);
        let mixed = "混合應稅與免稅或零稅率";
        // 免稅 / 零稅率: the whole amount, never split, even for a consumer
        let c = calc(&kind(base("AB00000001", "0000000000"), "免稅", 0, 0, 476, 0), "04595257");
        assert_eq!((c.untaxed, c.tax, c.total, c.zero_rated, c.exempt, c.grand()), (0, 0, 0, 0, 476, 476));
        let c = calc(&kind(base("AB00000002", "12345675"), "零稅率", 0, 9000, 0, 0), "04595257");
        assert_eq!((c.untaxed, c.zero_rated, c.exempt, c.grand()), (0, 9000, 0, 9000));
        // a 免稅 invoice whose amount sits in the 應稅 column is still all 免稅
        let c = calc(&kind(base("AB00000003", "12345675"), "免稅", 300, 0, 0, 0), "04595257");
        assert_eq!((c.untaxed, c.exempt), (0, 300));
        // 免稅 with a tax amount: the file's figures, flagged
        let v = kind(base("AB00000004", "12345675"), "免稅", 1000, 0, 0, 50);
        let c = calc(&v, "04595257");
        assert_eq!((c.untaxed, c.tax, c.exempt), (1000, 50, 0));
        // 混合 to a company: 應稅 as filed, 免稅 apart
        let c = calc(&kind(base("AB00000005", "12345675"), mixed, 4113, 0, 2676, 206), "04595257");
        assert_eq!((c.untaxed, c.tax, c.total, c.exempt, c.grand()), (4113, 206, 4319, 2676, 6995));
        // 混合 to a consumer: only the 應稅 part is split
        let c = calc(&kind(base("AB00000006", "0000000000"), mixed, 10500, 0, 2000, 0), "04595257");
        assert!(c.b2c);
        assert_eq!((c.untaxed, c.tax, c.total, c.exempt, c.grand()), (10000, 500, 10500, 2000, 12500));
        // blank or odd buyer: not B2C, nothing split, listed
        for b in ["", "  ", "123", "A2345678"] {
            let v = kind(base("AB00000007", b), "應稅", 10500, 0, 0, 0);
            let c = calc(&v, "04595257");
            assert!(!c.b2c && c.odd_buyer, "{b:?}");
            assert_eq!((c.untaxed, c.tax, c.total), (10500, 0, 10500));
            let ds = ds_of(vec![v]);
            let is = checks(&ds);
            assert!(is.iter().any(|i| i.kind == "買方統編"), "{b:?}: {:?}", is.iter().map(|i| &i.text).collect::<Vec<_>>());
            assert!(!is.iter().any(|i| i.kind == "統編檢查碼" || i.kind == "稅額不符"), "{b:?}");
        }
        // the totals: counts per part, a 混合 invoice in two
        let ds = ds_of(vec![
            kind(base("AB00000011", "12345675"), "應稅", 1000, 0, 0, 50),
            kind(base("AB00000012", "12345675"), "免稅", 0, 0, 476, 0),
            kind(base("AB00000013", "12345675"), mixed, 4113, 0, 2676, 206),
            kind(base("AB00000014", "0000000000"), "零稅率", 0, 800, 0, 0),
        ]);
        let r = report(&ds, "04595257");
        let a = &r.all.all;
        assert_eq!((a.count, a.taxable_count, a.zero_count, a.exempt_count), (4, 2, 1, 2));
        assert_eq!((a.untaxed, a.tax, a.total, a.zero_rated, a.exempt), (5113, 256, 5369, 800, 3152));
        assert_eq!(a.grand(), 5369 + 800 + 3152);
        // 進項 is never back-calculated
        let mut p = kind(base("AB00000021", "0000000000"), "應稅", 1050, 0, 0, 0);
        p.seller_id = "12345675".into();
        let c = purchase_amounts(&p);
        assert_eq!((c.untaxed, c.tax, c.total), (1050, 0, 1050));
    }

    #[test]
    fn odd_numbers_never_panic() {
        // 10 bytes but not 10 ASCII characters: no 字軌 to read, no panic
        let ds = ds_of(vec![inv("發票號1", "12345675", 100, 5, OK_STATUS), inv("AB00000001", "12345675", 100, 5, OK_STATUS), inv("AB00000003", "12345675", 100, 5, OK_STATUS)]);
        assert_eq!("發票號1".len(), 10);
        assert_eq!(gaps(&ds), vec![("AB".to_string(), 2, 2)]);
        let r = report(&ds, "04595257");
        let _ = crate::cover::build_entry("04595257", Some((&ds, &r)), None);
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
