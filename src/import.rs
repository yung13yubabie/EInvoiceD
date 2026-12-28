//! Reads the 財政部電子發票整合服務平台 xlsx export (表頭 sheet + 明細 sheet).

use crate::model::*;
use calamine::{Data, Reader, open_workbook_auto};
use std::collections::HashMap;
use std::path::Path;

fn cell_text(d: &Data) -> String {
    match d {
        Data::Empty => String::new(),
        Data::String(s) => s.trim().to_string(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                let s = format!("{f:.6}");
                s.trim_end_matches('0').trim_end_matches('.').to_string()
            }
        }
        Data::Bool(b) => b.to_string(),
        Data::DateTime(dt) => excel_serial_to_text(dt.as_f64()),
        Data::DateTimeIso(s) => s.replace('T', " "),
        Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("{e:?}"),
    }
}

/// Excel serial date (1900 system) to "YYYY-MM-DD HH:MM:SS".
pub fn excel_serial_to_text(v: f64) -> String {
    let days = v.floor() as i64;
    let secs = ((v - v.floor()) * 86400.0).round() as i64;
    // serial 25569 = 1970-01-01
    let base = jiff::civil::date(1970, 1, 1);
    let Ok(d) = base.checked_add(jiff::Span::new().days(days - 25569)) else { return v.to_string() };
    let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    if secs == 0 { d.to_string() } else { format!("{d} {h:02}:{m:02}:{s:02}") }
}

fn sheet_from_rows(name: &str, rows: Vec<Vec<String>>, must: &str) -> Option<Sheet> {
    let hi = rows.iter().take(15).position(|r| r.iter().any(|c| norm(c) == must))?;
    let mut headers = rows[hi].clone();
    // drop trailing empty header columns
    while headers.last().is_some_and(|h| h.trim().is_empty()) {
        headers.pop();
    }
    let n = headers.len();
    let mut out = Vec::new();
    for r in rows.into_iter().skip(hi + 1) {
        if r.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        let mut r = r;
        r.resize(n, String::new());
        out.push(r);
    }
    Some(Sheet { name: name.to_string(), headers, rows: out })
}

/// Reads an export file. `subject` is the 主體統編 (may be empty: then guessed).
pub fn read_file(path: &Path, subject: &str) -> Result<Dataset, String> {
    let mut wb = open_workbook_auto(path).map_err(|e| format!("打不開檔案：{e}"))?;
    let names = wb.sheet_names().to_vec();
    let mut head = None;
    let mut detail = None;
    for n in &names {
        let Ok(range) = wb.worksheet_range(n) else { continue };
        let rows: Vec<Vec<String>> = range.rows().map(|r| r.iter().map(cell_text).collect()).collect();
        let has = |w: &str| rows.iter().take(15).any(|r| r.iter().any(|c| norm(c) == w));
        if head.is_none() && has("發票號碼") && has("總計") {
            head = sheet_from_rows(n, rows, "發票號碼");
        } else if detail.is_none() && has("發票號碼") && has("品名") {
            detail = sheet_from_rows(n, rows, "發票號碼");
        }
    }
    let head = head.ok_or("找不到發票表頭工作表（要有「發票號碼」和「總計」欄）")?;
    let detail = detail.unwrap_or_default();
    let file_name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    build(head, detail, &file_name, subject)
}

pub fn build(head: Sheet, detail: Sheet, file_name: &str, subject: &str) -> Result<Dataset, String> {
    let mut warnings = Vec::new();
    let c = |name: &str| head.col(name);
    let need = ["發票號碼", "發票日期", "買方統一編號", "賣方統一編號", "總計"];
    for n in need {
        if c(n).is_none() {
            return Err(format!("表頭工作表少了「{n}」欄"));
        }
    }
    let get = |r: &Vec<String>, name: &str| c(name).and_then(|i| r.get(i)).cloned().unwrap_or_default();
    let mut invoices: Vec<Invoice> = Vec::new();
    let mut by_no: HashMap<String, usize> = HashMap::new();
    for (i, r) in head.rows.iter().enumerate() {
        let number = get(r, "發票號碼");
        if number.is_empty() {
            continue;
        }
        let taxable = parse_int(&get(r, "應稅銷售額"));
        let zero_rated = parse_int(&get(r, "零稅銷售額"));
        let exempt = parse_int(&get(r, "免稅銷售額"));
        let mut sales_total = parse_int(&get(r, "銷售額合計"));
        if c("銷售額合計").is_none() {
            sales_total = taxable + zero_rated + exempt;
        }
        let inv = Invoice {
            row: i,
            number: number.clone(),
            buyer_mark: get(r, "買受人註記"),
            format: get(r, "格式代號"),
            status: get(r, "發票狀態"),
            date: get(r, "發票日期"),
            buyer_id: get(r, "買方統一編號"),
            buyer_name: get(r, "買方名稱"),
            seller_id: get(r, "賣方統一編號"),
            seller_name: get(r, "賣方名稱"),
            sales_total,
            taxable,
            zero_rated,
            exempt,
            tax: parse_int(&get(r, "營業稅")),
            total: parse_int(&get(r, "總計")),
            tax_type: get(r, "課稅別"),
            lines: Vec::new(),
        };
        if let Some(&prev) = by_no.get(&number) {
            warnings.push(format!("發票 {number} 在表頭出現兩次（第 {} 列和第 {} 列），只用第一次", invoices[prev].row + 2, i + 2));
            continue;
        }
        by_no.insert(number, invoices.len());
        invoices.push(inv);
    }
    let dc = |name: &str| detail.col(name);
    let dget = |r: &Vec<String>, name: &str| dc(name).and_then(|i| r.get(i)).cloned().unwrap_or_default();
    let mut orphan = 0;
    for (i, r) in detail.rows.iter().enumerate() {
        let no = dget(r, "發票號碼");
        let Some(&k) = by_no.get(&no) else {
            orphan += 1;
            continue;
        };
        invoices[k].lines.push(Line {
            row: i,
            seq: dget(r, "序號"),
            name: dget(r, "品名"),
            qty: parse_f64(&dget(r, "數量")),
            unit: dget(r, "單位"),
            price: parse_f64(&dget(r, "單價")),
            amount: parse_f64(&dget(r, "金額")),
            note: dget(r, "單一欄位備註"),
        });
    }
    if orphan > 0 {
        warnings.push(format!("明細有 {orphan} 列找不到對應的發票表頭"));
    }
    let kind = guess_kind(file_name, subject, &invoices);
    let stem = file_name.split('、').next().unwrap_or(file_name);
    let stem = stem.rsplit_once('.').map(|(a, _)| a).unwrap_or(stem).to_string();
    Ok(Dataset { kind, file_name: file_name.to_string(), stem, head, detail, invoices, warnings })
}

/// 銷項 when the subject is the seller, 進項 when it is the buyer. Falls back to the file name.
pub fn guess_kind(file_name: &str, subject: &str, invoices: &[Invoice]) -> Kind {
    if file_name.contains("銷項") {
        return Kind::Sales;
    }
    if file_name.contains("進項") {
        return Kind::Purchase;
    }
    let s = subject.trim();
    if !s.is_empty() {
        let sell = invoices.iter().filter(|v| v.seller_id == s).count();
        let buy = invoices.iter().filter(|v| v.buyer_id == s).count();
        if sell != buy {
            return if sell > buy { Kind::Sales } else { Kind::Purchase };
        }
    }
    // the side with one dominant number is the subject
    let distinct = |f: fn(&Invoice) -> &str| invoices.iter().map(f).collect::<std::collections::HashSet<_>>().len();
    if distinct(|v| &v.seller_id) <= distinct(|v| &v.buyer_id) { Kind::Sales } else { Kind::Purchase }
}

/// 主體統編 guess: the 8 digits before "_" in the file name, else the most common seller (銷項) / buyer (進項).
pub fn guess_subject(ds: &Dataset) -> String {
    let stem = ds.file_name.split(['_', '-', ' ', '.']).next().unwrap_or("");
    if crate::tin::is_8_digits(stem) {
        return stem.to_string();
    }
    let mut count: HashMap<&str, usize> = HashMap::new();
    for v in &ds.invoices {
        let id = if ds.kind == Kind::Sales { &v.seller_id } else { &v.buyer_id };
        *count.entry(id.as_str()).or_default() += 1;
    }
    count.into_iter().max_by_key(|(_, n)| *n).map(|(k, _)| k.to_string()).unwrap_or_default()
}

/// Puts a second file of the same kind under the first (same columns needed).
/// Invoices already in `a` are kept once (with a warning).
pub fn merge(a: &Dataset, b: &Dataset, subject: &str) -> Result<Dataset, String> {
    let same = |x: &Sheet, y: &Sheet| {
        let n = |s: &Sheet| s.headers.iter().map(|h| norm(h)).filter(|h| !h.is_empty()).collect::<Vec<_>>();
        n(x) == n(y)
    };
    if !same(&a.head, &b.head) || (!b.detail.headers.is_empty() && !a.detail.headers.is_empty() && !same(&a.detail, &b.detail)) {
        return Err(format!("「{}」的欄位和已匯入的檔案不一樣，沒辦法合併", b.file_name));
    }
    let mut head = a.head.clone();
    // invoices already imported are skipped, so importing the same file twice changes nothing
    let known: std::collections::HashSet<&str> = a.invoices.iter().map(|v| v.number.as_str()).collect();
    let hcol = b.head.col("發票號碼").unwrap_or(0);
    let before = head.rows.len();
    head.rows.extend(b.head.rows.iter().filter(|r| !known.contains(r.get(hcol).map(|s| s.as_str()).unwrap_or(""))).cloned());
    let skipped = b.head.rows.len() - (head.rows.len() - before);
    let mut detail = if a.detail.headers.is_empty() { b.detail.clone() } else { a.detail.clone() };
    if !a.detail.headers.is_empty() {
        // a 明細 row of an invoice that `a` already has would double its lines
        let col = b.detail.col("發票號碼").unwrap_or(0);
        detail.rows.extend(b.detail.rows.iter().filter(|r| !known.contains(r.get(col).map(|s| s.as_str()).unwrap_or(""))).cloned());
    }
    let name = if skipped == b.head.rows.len() { a.file_name.clone() } else { format!("{}、{}", a.file_name, b.file_name) };
    let mut ds = build(head, detail, &name, subject)?;
    ds.kind = a.kind;
    if skipped > 0 {
        ds.warnings.push(format!("「{}」有 {skipped} 張發票已經匯入過，沒有重複加入", b.file_name));
    }
    Ok(ds)
}

#[cfg(test)]
mod date_tests {
    #[test]
    fn excel_serial() {
        assert_eq!(super::excel_serial_to_text(25569.0), "1970-01-01");
        assert_eq!(super::excel_serial_to_text(46000.5), "2025-12-09 12:00:00");
        assert_eq!(super::excel_serial_to_text(46361.0), "2026-12-05");
    }
}
