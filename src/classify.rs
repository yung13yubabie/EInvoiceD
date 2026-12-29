//! 進項判斷：可扣 / 不可扣 / 人工判斷，加成本或費用。
//! 一張發票只要有一個品項不可扣，整張不可扣。

use crate::bizdb::BizDb;
use crate::memory::Memory;
use crate::model::*;
use crate::rules::{self, Rules};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
pub enum Cat {
    Yes,
    No,
    Manual,
}

impl Cat {
    pub fn label(self) -> &'static str {
        match self {
            Cat::Yes => "可扣",
            Cat::No => "不可扣",
            Cat::Manual => "人工判斷",
        }
    }
    pub const ALL: [Cat; 3] = [Cat::Yes, Cat::No, Cat::Manual];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Nature {
    Cost,
    Expense,
    Asset,
}

impl Nature {
    pub fn label(self) -> &'static str {
        match self {
            Nature::Cost => "成本",
            Nature::Expense => "費用",
            Nature::Asset => "固定資產",
        }
    }
    pub const ALL: [Nature; 3] = [Nature::Cost, Nature::Expense, Nature::Asset];
}

#[derive(Clone, Debug)]
pub struct LineJudge {
    pub cat: Option<Cat>, // None = not judged (zero amount or discount line)
    pub reason: String,
    pub nature: Nature,
    pub account: String,
}

#[derive(Clone, Debug)]
pub struct Judge {
    /// false when the invoice is filtered out (not the subject's, not 開立已確認)
    pub included: bool,
    pub cat: Cat,
    pub reason: String,
    pub nature: Nature,
    pub account: String,
    pub lines: Vec<LineJudge>,
    /// the items that decided the invoice (the 不可扣 ones, else the 人工 ones), in order
    pub deciding: Vec<usize>,
}

const SERVICE: [&str; 12] = ["勞務費", "租金支出", "修繕費", "水電瓦斯費", "郵電費", "廣告費", "運費", "書報雜誌", "旅費", "交通費", "伙食費", "交際費"];

/// What the seller's 行業 says (via 統編資料庫, else the seller's name).
/// The bool says whether the hit was the seller's main 行業 (or its name).
fn seller_view(v: &Invoice, db: Option<&BizDb>, r: &Rules) -> (Option<Cat>, String, String, bool) {
    // every registered trade counts, plus the seller's name; each gets its own verdict
    let mut texts: Vec<(String, String)> = Vec::new(); // (text, label for the reason)
    let entry = db.and_then(|d| d.get(&v.seller_id));
    if let Some(e) = &entry {
        for (code, name) in &e.industries {
            texts.push((name.to_string(), format!("{code} {name}")));
        }
    }
    let n_ind = texts.len();
    texts.push((v.seller_name.clone(), format!("賣方名稱「{}」", v.seller_name)));
    let mut verdicts: Vec<(usize, Cat, String, String)> = Vec::new(); // (text index, cat, reason, account)
    for (k, (t, _)) in texts.iter().enumerate() {
        for (list, cat) in [(&r.seller_no, Cat::No), (&r.seller_manual, Cat::Manual), (&r.seller_yes, Cat::Yes)] {
            if let Some(hit) = rules::find(list, t) {
                verdicts.push((k, cat, hit.reason.clone(), hit.account.clone()));
                break;
            }
        }
    }
    let all_trades = || {
        if n_ind > 1 {
            let list: Vec<String> = texts[..n_ind]
                .iter()
                .enumerate()
                .map(|(k, (_, lab))| match verdicts.iter().find(|x| x.0 == k) {
                    Some((_, c, _, _)) => format!("{lab}（{}）", c.label()),
                    None => lab.clone(),
                })
                .collect();
            format!("；登記行業 {n_ind} 項：{}", list.join("、"))
        } else {
            String::new()
        }
    };
    let pick = [Cat::No, Cat::Manual, Cat::Yes].into_iter().find_map(|c| verdicts.iter().find(|x| x.1 == c));
    if let Some((k, cat, why, acct)) = pick {
        let label = if *k < n_ind { format!("行業 {}", texts[*k].1) } else { texts[*k].1.clone() };
        let why = if why.is_empty() { format!("{label}看起來是營業用") } else { format!("{label}：{why}") };
        // 不可扣 from any trade wins, then 人工, then 可扣 (leaning 不可扣 goes to 不可扣)
        return (Some(*cat), format!("{why}{}", all_trades()), acct.clone(), false);
    }
    let why = if db.is_none_or(|d| d.is_empty()) {
        "還沒匯入統編資料庫，賣方名稱也看不出行業".to_string()
    } else if entry.is_none() {
        format!("統編資料庫查不到賣方 {}", v.seller_id)
    } else {
        format!("賣方行業看不出能不可扣{}", all_trades())
    };
    (None, why, String::new(), false)
}

fn is_vague(name: &str, r: &Rules) -> bool {
    let n = name.trim();
    n.chars().count() <= 1 || n.chars().all(|c| c.is_ascii_digit() || c.is_ascii_punctuation()) || r.vague.iter().any(|w| !w.is_empty() && n.contains(w.as_str()))
}

fn subject_industry(db: Option<&BizDb>, subject: &str) -> Vec<String> {
    db.and_then(|d| d.get(subject)).map(|e| e.industries.iter().map(|(c, _)| c[..4].to_string()).collect()).unwrap_or_default()
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn judge(v: &Invoice, subject: &str, db: Option<&BizDb>, r: &Rules) -> Judge {
    judge_with(v, subject, db, r, None)
}

/// Same as `judge`, with the item names he has had remembered deciding those items first.
/// What the 品名 rules alone say about one item name: the first of 不可扣, 人工, 可扣 (as the item
/// itself) that matches, with the keyword. None when only the seller check could decide. This is
/// the same order as [`judge_with`] uses, and is used to point out a remembered name the rules
/// now judge differently.
pub fn item_rule(name: &str, r: &Rules) -> Option<(Cat, String)> {
    let name = name.trim();
    if let Some(h) = rules::find(&r.item_no, name) {
        Some((Cat::No, h.kw.trim().to_string()))
    } else if let Some(h) = rules::find(&r.item_manual, name) {
        Some((Cat::Manual, h.kw.trim().to_string()))
    } else if let Some((h, true)) = rules::find_subject(&r.item_yes, name) {
        Some((Cat::Yes, h.kw.trim().to_string()))
    } else {
        None
    }
}

pub fn judge_with(v: &Invoice, subject: &str, db: Option<&BizDb>, r: &Rules, mem: Option<&Memory>) -> Judge {
    let mut j = Judge { included: true, cat: Cat::Manual, reason: String::new(), nature: Nature::Expense, account: String::new(), lines: Vec::new(), deciding: Vec::new() };
    if v.status != crate::sales::OK_STATUS {
        j.included = false;
        j.reason = format!("狀態「{}」，不計入", v.status);
        return j;
    }
    if !subject.is_empty() && v.buyer_id.trim() != subject {
        j.included = false;
        j.reason = format!("買方統編 {} 不是主體 {subject}", v.buyer_id);
        return j;
    }
    let seller = seller_view(v, db, r);
    // a seller that also sells goods (retail, wholesale, online shops) can't vouch for a product by its trade
    let seller_sells_goods =
        db.and_then(|d| d.get(&v.seller_id)).is_some_and(|e| e.industries.iter().any(|(_, n)| ["零售", "批發", "購物", "百貨", "郵購", "拍賣", "量販", "製造"].iter().any(|w| n.contains(w))));
    let subj_ind = subject_industry(db, subject);
    let seller_same_trade = !subj_ind.is_empty() && db.and_then(|d| d.get(&v.seller_id)).is_some_and(|e| e.industries.iter().any(|(c, _)| subj_ind.contains(&c[..4].to_string())));
    // judge each line
    let mut from_memory_no = false;
    for l in &v.lines {
        let name = l.name.trim();
        let mut lj = LineJudge { cat: None, reason: String::new(), nature: Nature::Expense, account: String::new() };
        if l.amount <= 0.0 {
            lj.reason = if l.amount < 0.0 { "折扣或退貨列，不單獨判斷".into() } else { "金額 0，不單獨判斷".into() };
            j.lines.push(lj);
            continue;
        }
        if let Some(m) = mem.and_then(|m| m.lookup(name, subject)) {
            // his own earlier decision on this item beats the built-in rules
            lj.cat = m.cat;
            lj.reason = format!("品名「{}」依你記住的品名：{}", short_name(name), m.cat.map(Cat::label).unwrap_or(""));
            from_memory_no |= m.cat == Some(Cat::No);
        } else if let Some(h) = rules::find(&r.item_no, name) {
            lj.cat = Some(Cat::No);
            lj.reason = format!("品名有「{}」：{}", h.kw, h.reason);
            lj.account = h.account.clone();
        } else if let Some(h) = rules::find(&r.item_manual, name) {
            lj.cat = Some(Cat::Manual);
            lj.reason = format!("品名有「{}」：{}", h.kw, h.reason);
            lj.account = h.account.clone();
        } else if let Some((h, true)) = rules::find_subject(&r.item_yes, name) {
            lj.cat = Some(Cat::Yes);
            lj.reason = format!("品名有「{}」，營業用", h.kw);
            lj.account = h.account.clone();
        } else {
            let vague = is_vague(name, r);
            let short = short_name(name);
            let lead = match rules::find_subject(&r.item_yes, name) {
                // a keyword that only describes the product (清潔「鹽」) doesn't make it deductible
                Some((h, false)) => format!("品名「{short}」有「{}」但不是品項主體", h.kw),
                _ if vague => format!("品名「{short}」很模糊"),
                _ => format!("品名「{short}」沒有對到規則"),
            };
            // a seller that "looks fine" only vouches for its own services; a specific product it sells could be personal
            let goods_from_ok_seller = !vague && seller.0 == Some(Cat::Yes) && (!SERVICE.contains(&seller.2.as_str()) || seller_sells_goods);
            match &seller.0 {
                Some(_) if goods_from_ok_seller => {
                    lj.cat = Some(Cat::Manual);
                    lj.reason = format!("{lead}，賣方（{}）也賣一般商品，要看是不是公司用", seller.1.split('看').next().unwrap_or(&seller.1));
                    lj.account = seller.2.clone();
                }
                Some(c) => {
                    lj.cat = Some(*c);
                    lj.reason = format!("{lead}，查賣方：{}", seller.1);
                    lj.account = seller.2.clone();
                }
                None => {
                    lj.cat = Some(Cat::Manual);
                    lj.reason = format!("{lead}，{}", seller.1);
                }
            }
        }
        // 成本 / 費用 / 固定資產
        let untaxed = if v.tax > 0 && (l.amount - v.total as f64).abs() < 1.0 { l.amount * 100.0 / 105.0 } else { l.amount };
        let service = SERVICE.contains(&lj.account.as_str());
        if untaxed >= r.asset_threshold as f64 && lj.cat != Some(Cat::No) && !service {
            lj.nature = Nature::Asset;
        } else if r.cost.iter().any(|k| !k.is_empty() && name.contains(k.as_str())) || seller_same_trade {
            lj.nature = Nature::Cost;
        }
        j.lines.push(lj);
    }
    // invoice level
    let judged: Vec<(usize, &LineJudge)> = j.lines.iter().enumerate().filter(|(_, l)| l.cat.is_some()).collect();
    let mut cat;
    if judged.is_empty() {
        // no usable lines: go by the seller
        cat = seller.0.unwrap_or(Cat::Manual);
        j.reason = if v.lines.is_empty() { format!("沒有明細，查賣方：{}", seller.1) } else { format!("明細都是 0 或折扣，查賣方：{}", seller.1) };
        j.account = seller.2.clone();
    } else if let Some((i, l)) = judged.iter().find(|(_, l)| l.cat == Some(Cat::No)) {
        cat = Cat::No;
        j.deciding = judged.iter().filter(|(_, l)| l.cat == Some(Cat::No)).map(|(k, _)| *k).collect();
        let lead = scanned(v, &judged, &j.deciding, "不可扣");
        j.reason = format!("{lead}第 {} 項「{}」{}，整張不可扣", i + 1, short_name(&v.lines[*i].name), strip_name(&l.reason));
        j.account = l.account.clone();
    } else if let Some((i, l)) = judged.iter().find(|(_, l)| l.cat == Some(Cat::Manual)) {
        cat = Cat::Manual;
        j.deciding = judged.iter().filter(|(_, l)| l.cat == Some(Cat::Manual)).map(|(k, _)| *k).collect();
        let lead = scanned(v, &judged, &j.deciding, "要人工判斷");
        j.reason = format!("{lead}第 {} 項「{}」{}", i + 1, short_name(&v.lines[*i].name), strip_name(&l.reason));
        j.account = l.account.clone();
    } else {
        cat = Cat::Yes;
        j.reason = if judged.len() == 1 && v.lines.len() == 1 {
            judged[0].1.reason.clone()
        } else {
            let one = if judged.len() == 1 { format!("：{}", judged[0].1.reason) } else { String::new() };
            format!("看過 {} 項，都可扣{}{one}", judged.len(), skipped_note(v, &judged))
        };
    }
    // the platform's 買受人註記 (the buyer's own choice on the platform)
    let mark = v.buyer_mark.trim();
    if mark.contains("不得") {
        cat = Cat::No;
        j.reason = format!("平台買受人註記「{mark}」");
    } else if mark.contains("得抵扣") {
        if cat == Cat::No && r.mark_conflict_to_manual && !from_memory_no {
            cat = Cat::Manual;
            j.reason = format!("平台已註記「{mark}」，但{}，要確認", j.reason);
        } else if cat == Cat::Manual {
            // a 人工 item keeps the whole invoice in 人工, even with the platform's mark
            j.reason = format!("{}（平台已註記「{mark}」）", j.reason);
        }
    }
    if v.tax == 0 && cat == Cat::Yes {
        cat = Cat::No;
        j.reason = "這張沒有營業稅額，沒有稅可扣".into();
    }
    j.cat = cat;
    // invoice nature and account: the biggest line wins; any asset line or asset mark makes it 固定資產
    if mark.contains("固定資產") || j.lines.iter().any(|l| l.nature == Nature::Asset) {
        j.nature = Nature::Asset;
    } else {
        let mut best: Option<(f64, &LineJudge)> = None;
        for (l, lj) in v.lines.iter().zip(&j.lines) {
            if lj.cat.is_some() && best.is_none_or(|(a, _)| l.amount > a) {
                best = Some((l.amount, lj));
            }
        }
        if let Some((_, lj)) = best {
            j.nature = lj.nature;
            if j.account.is_empty() {
                j.account = lj.account.clone();
            }
        } else if seller_same_trade {
            j.nature = Nature::Cost;
        }
    }
    if j.nature == Nature::Asset {
        j.account = "固定資產（待確認）".into();
    }
    j
}

/// 「看過 25 項：2 項不可扣（第 3、7 項）。」 for invoices with more than one item, so the
/// 備註 shows every item was checked and which ones decided it.
fn scanned(v: &Invoice, judged: &[(usize, &LineJudge)], deciding: &[usize], what: &str) -> String {
    if v.lines.len() <= 1 {
        return String::new();
    }
    let which: Vec<String> = deciding.iter().take(8).map(|k| (k + 1).to_string()).collect();
    let more = if deciding.len() > 8 { "…" } else { "" };
    format!("看過 {} 項：{} 項{what}（第 {}{more} 項）{}。", judged.len(), deciding.len(), which.join("、"), skipped_note(v, judged))
}

/// Discount and zero lines aren't judged; say how many, so the counts add up.
fn skipped_note(v: &Invoice, judged: &[(usize, &LineJudge)]) -> String {
    let skipped = v.lines.len() - judged.len();
    if skipped > 0 { format!("，另有 {skipped} 項折扣或 0 元不判斷") } else { String::new() }
}

/// Long product titles are cut for reasons and messages.
fn short_name(name: &str) -> String {
    let n = name.trim();
    if n.chars().count() > 26 { format!("{}…", n.chars().take(26).collect::<String>()) } else { n.to_string() }
}

fn strip_name(reason: &str) -> String {
    // line reasons start with 品名有「x」 / 品名「x」; at invoice level the item is named already
    if let Some(rest) = reason.strip_prefix("品名有") {
        return format!("有{rest}");
    }
    if let Some(p) = reason.find('」')
        && reason.starts_with("品名「")
    {
        return reason[p + '」'.len_utf8()..].to_string();
    }
    reason.to_string()
}

/// Tax that counts as deductible for an invoice in this category.
pub fn deductible_tax(v: &Invoice, cat: Cat) -> i64 {
    if cat == Cat::Yes { v.tax } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn inv(seller: &str, lines: &[(&str, f64)]) -> Invoice {
        let total: f64 = lines.iter().map(|l| l.1).sum();
        let sales = (total / 1.05).round() as i64;
        Invoice {
            number: "AB00000001".into(),
            status: "開立已確認".into(),
            date: "2026-12-01 10:00:00".into(),
            buyer_id: "04595257".into(),
            seller_id: "12345675".into(),
            seller_name: seller.into(),
            sales_total: sales,
            taxable: sales,
            tax: total as i64 - sales,
            total: total as i64,
            lines: lines.iter().enumerate().map(|(i, (n, a))| Line { row: i, name: n.to_string(), amount: *a, qty: 1.0, price: *a, ..Default::default() }).collect(),
            ..Default::default()
        }
    }
    #[test]
    fn three_ways() {
        let r = Rules::default();
        let j = judge(&inv("範例文具行", &[("A4 影印紙", 500.0), ("原子筆", 100.0)]), "04595257", None, &r);
        assert_eq!(j.cat, Cat::Yes, "{}", j.reason);
        // one bad line spoils the invoice
        let j = judge(&inv("某超商", &[("A4 影印紙", 500.0), ("拿鐵咖啡", 60.0)]), "04595257", None, &r);
        assert_eq!(j.cat, Cat::No);
        assert!(j.reason.contains("拿鐵"), "{}", j.reason);
        // vague item at a department store -> manual
        let j = judge(&inv("某某百貨股份有限公司", &[("該樓活動", 3555.0)]), "04595257", None, &r);
        assert_eq!(j.cat, Cat::Manual, "{}", j.reason);
        // vague item at a restaurant -> leans to 不可扣
        let j = judge(&inv("某某餐廳", &[("商品", 800.0)]), "04595257", None, &r);
        assert_eq!(j.cat, Cat::No);
        // not the subject's -> filtered out
        let mut x = inv("範例文具行", &[("A4", 500.0)]);
        x.buyer_id = "12345675".into();
        assert!(!judge(&x, "04595257", None, &r).included);
        // discount lines do not decide
        let j = judge(&inv("範例文具行", &[("碳粉匣", 3000.0), ("會員折扣", -100.0), ("贈品", 0.0)]), "04595257", None, &r);
        assert_eq!(j.cat, Cat::Yes, "{}", j.reason);
        // big single item -> 固定資產
        let j = judge(&inv("某電腦公司", &[("伺服器主機", 210000.0)]), "04595257", None, &r);
        assert_eq!(j.nature, Nature::Asset);
        // platform mark conflict
        let mut m = inv("某餐廳", &[("便當", 1000.0)]);
        m.buyer_mark = "得抵扣之進貨及費用".into();
        assert_eq!(judge(&m, "04595257", None, &r).cat, Cat::Manual);
        m.buyer_mark = "不得抵扣之進貨及費用".into();
        assert_eq!(judge(&inv("範例文具行", &[("A4", 500.0)]), "04595257", None, &r).cat, Cat::Yes);
    }

    #[test]
    fn every_item_is_checked() {
        let r = Rules::default();
        // the 不可扣 items are the 3rd and 5th: the reason names both, and the count adds up
        let v = inv("範例商行", &[("影印紙", 500.0), ("碳粉匣", 900.0), ("中秋禮盒", 800.0), ("折扣", -50.0), ("紅酒", 3000.0)]);
        let j = judge(&v, "04595257", None, &r);
        assert_eq!(j.cat, Cat::No, "{} {:?}", j.reason, j.lines.iter().map(|l| (l.cat, l.reason.clone())).collect::<Vec<_>>());
        assert_eq!(j.deciding, vec![2, 4]);
        assert!(j.reason.starts_with("看過 4 項：2 項不可扣（第 3、5 項），另有 1 項折扣或 0 元不判斷。第 3 項"), "{}", j.reason);
        // all 可扣: says how many were looked at
        let k = judge(&inv("範例商行", &[("影印紙", 500.0), ("碳粉匣", 900.0)]), "04595257", None, &r);
        assert_eq!(k.cat, Cat::Yes);
        assert!(k.deciding.is_empty() && k.reason.starts_with("看過 2 項，都可扣"), "{}", k.reason);
        // one item: the reason stays as it was
        let o = judge(&inv("範例商行", &[("影印紙", 500.0)]), "04595257", None, &r);
        assert!(!o.reason.contains("看過"), "{}", o.reason);
    }

    #[test]
    fn remembered_items() {
        let r = Rules::default();
        let mut m = Memory::default();
        // two clients taught opposite answers for the same item
        m.remember("咖啡豆 1kg", Cat::Yes, "04595257", "調整");
        m.remember("咖啡豆 1kg", Cat::No, "10458575", "調整");
        let mut v = inv("範例咖啡行", &[("咖啡豆 1kg", 800.0)]);
        let a = judge_with(&v, "04595257", None, &r, Some(&m));
        assert_eq!(a.cat, Cat::Yes);
        assert!(a.reason.contains("依你記住的品名"), "{}", a.reason);
        v.buyer_id = "10458575".into();
        let b = judge_with(&v, "10458575", None, &r, Some(&m));
        assert_eq!(b.cat, Cat::No);
        // a third client has nothing remembered: same as no memory at all
        v.buyer_id = "99990002".into();
        assert_eq!(judge_with(&v, "99990002", None, &r, Some(&m)).reason, judge(&v, "99990002", None, &r).reason);
        // one 不可扣 item still spoils the invoice, even when the rest is remembered as 可扣
        m.remember("影印紙", Cat::Yes, "10458575", "調整");
        let mut w = inv("範例商行", &[("影印紙", 500.0), ("咖啡豆 1kg", 800.0)]);
        w.buyer_id = "10458575".into();
        let c = judge_with(&w, "10458575", None, &r, Some(&m));
        assert_eq!(c.cat, Cat::No);
        assert!(c.reason.contains("第 2 項") && c.reason.contains("整張不可扣"), "{}", c.reason);
        // a remembered 可扣 item beats a built-in 不可扣 keyword
        m.remember("員工聚餐便當", Cat::Yes, "04595257", "調整");
        let d = judge_with(&inv("某某餐廳", &[("員工聚餐便當", 800.0)]), "04595257", None, &r, Some(&m));
        assert_eq!(d.cat, Cat::Yes);
        // the platform's 得抵扣 mark doesn't soften a remembered 不可扣
        let mut e = inv("範例咖啡行", &[("咖啡豆 1kg", 800.0)]);
        e.buyer_id = "10458575".into();
        e.buyer_mark = "得抵扣之進貨及費用".into();
        assert_eq!(judge_with(&e, "10458575", None, &r, Some(&m)).cat, Cat::No);
    }

    #[test]
    fn item_rule_matches_what_judge_does_for_the_item() {
        let r = Rules::default();
        for name in ["影印紙 A4", "電影票", "咖啡豆 1kg", "清潔鹽", "停車費", "某某某"] {
            let v = Invoice { status: crate::sales::OK_STATUS.into(), buyer_id: "99990002".into(), lines: vec![Line { name: name.into(), amount: 100.0, ..Default::default() }], ..Default::default() };
            let j = judge_with(&v, "99990002", None, &r, None);
            if let Some((c, kw)) = item_rule(name, &r) {
                assert_eq!(j.lines[0].cat, Some(c), "{name}");
                assert!(j.lines[0].reason.contains(&kw), "{name}");
            } else {
                assert!(!j.lines[0].reason.starts_with("品名有"), "{name}: {}", j.lines[0].reason);
            }
        }
    }
}
