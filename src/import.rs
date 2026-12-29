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

/// Builds a sheet from a range: the header row is the first of the top 15 that holds `must`;
/// rows below it are cut or padded to the header width, and blank rows are left out.
fn sheet_from_range(name: &str, range: &calamine::Range<Data>, must: &str) -> Result<Option<Sheet>, String> {
    let Some(hi) = range.rows().take(15).position(|r| r.iter().any(|c| norm(&cell_text(c)) == must)) else { return Ok(None) };
    let Some(hrow) = range.rows().nth(hi) else { return Ok(None) };
    let mut headers: Vec<String> = hrow.iter().map(cell_text).collect();
    // drop trailing empty header columns
    while headers.last().is_some_and(|h| h.trim().is_empty()) {
        headers.pop();
    }
    let n = headers.len();
    let mut out = Rows::default();
    let mut cells: Vec<String> = Vec::with_capacity(n);
    for r in range.rows().skip(hi + 1) {
        cells.clear();
        cells.extend(r.iter().take(n).map(cell_text));
        if cells.iter().all(|c| c.trim().is_empty()) && r.iter().skip(n).all(|c| cell_text(c).trim().is_empty()) {
            continue;
        }
        cells.resize(n, String::new());
        out.push(cells.iter().map(String::as_str))?;
    }
    out.shrink_to_fit();
    Ok(Some(Sheet { name: name.to_string(), headers, rows: out }))
}

/// What to tell him when a file can't be opened: the likely cause in plain words, then the
/// library's own message in brackets for when he has to ask someone.
fn open_error(e: &str) -> String {
    let l = e.to_lowercase();
    let why = if l.contains("zip") || l.contains("eocd") {
        "這不是完整的 xlsx 檔，可能下載沒完成，或副檔名被改過。請回平台重新下載"
    } else if l.contains("password") || l.contains("encrypt") {
        "這個檔有密碼保護，請先在 Excel 取消密碼再匯入"
    } else if l.contains("no such file") || l.contains("not found") || l.contains("找不到") {
        "找不到這個檔，可能被移走或改名了"
    } else if l.contains("denied") || l.contains("being used") || l.contains("os error 32") {
        "這個檔正被其他程式使用或沒有權限讀取，請先在 Excel 關掉它"
    } else if l.contains("extension") || l.contains("unsupported") {
        "只能匯入 xlsx 或 xls 檔"
    } else {
        "這個檔打不開"
    };
    format!("打不開檔案：{why}（{e}）")
}

/// Reads an export file. `subject` is the 主體統編 (may be empty: then guessed).
pub fn read_file(path: &Path, subject: &str) -> Result<Dataset, String> {
    let mut wb = open_workbook_auto(path).map_err(|e| open_error(&e.to_string()))?;
    let names = wb.sheet_names().to_vec();
    let mut head = None;
    let mut detail = None;
    for n in &names {
        let Ok(range) = wb.worksheet_range(n) else { continue };
        let has = |w: &str| range.rows().take(15).any(|r| r.iter().any(|c| norm(&cell_text(c)) == w));
        if head.is_none() && has("發票號碼") && has("總計") {
            head = sheet_from_range(n, &range, "發票號碼")?;
        } else if detail.is_none() && has("發票號碼") && has("品名") {
            detail = sheet_from_range(n, &range, "發票號碼")?;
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
    let get = |r: &Row, name: &str| c(name).and_then(|i| r.get(i)).map(str::to_string).unwrap_or_default();
    let mut invoices: Vec<Invoice> = Vec::new();
    let mut by_no: HashMap<String, usize> = HashMap::new();
    for (i, r) in head.rows.iter().enumerate() {
        let r = &r;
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
    let dget = |r: &Row, name: &str| dc(name).and_then(|i| r.get(i)).map(str::to_string).unwrap_or_default();
    let mut orphan = 0;
    for (i, r) in detail.rows.iter().enumerate() {
        let r = &r;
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
    let stem = stem_of(file_name);
    Ok(Dataset { kind, file_name: file_name.to_string(), stem, head, detail, invoices, warnings })
}

/// The export name's base: the file's own name without its last extension. Taken from one real
/// file name only (never from a joined list), so a 「、」 or extra dots inside the name stay.
pub fn stem_of(file_name: &str) -> String {
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    match base.rsplit_once('.') {
        Some((a, ext)) if !a.is_empty() && !ext.is_empty() && !ext.contains(' ') => a.to_string(),
        _ => base.to_string(),
    }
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
    head.rows.extend_from(&b.head.rows, |r| !known.contains(r.get(hcol).unwrap_or("")))?;
    let skipped = b.head.rows.len() - (head.rows.len() - before);
    let mut detail = if a.detail.headers.is_empty() { b.detail.clone() } else { a.detail.clone() };
    if !a.detail.headers.is_empty() {
        // a 明細 row of an invoice that `a` already has would double its lines
        let col = b.detail.col("發票號碼").unwrap_or(0);
        detail.rows.extend_from(&b.detail.rows, |r| !known.contains(r.get(col).unwrap_or("")))?;
    }
    let name = if skipped == b.head.rows.len() { a.file_name.clone() } else { format!("{}、{}", a.file_name, b.file_name) };
    let mut ds = build(head, detail, &name, subject)?;
    ds.kind = a.kind;
    // the exports keep the first file's name; the joined name is only for showing
    ds.stem = a.stem.clone();
    if skipped > 0 {
        ds.warnings.push(format!("「{}」有 {skipped} 張發票已經匯入過，沒有重複加入", b.file_name));
    }
    Ok(ds)
}

#[cfg(test)]
mod stem_tests {
    use super::stem_of;
    #[test]
    fn stems() {
        assert_eq!(stem_of("甲、乙.xlsx"), "甲、乙");
        assert_eq!(stem_of("99990004_進項_20261221.xlsx"), "99990004_進項_20261221");
        assert_eq!(stem_of("a.b.c.xlsx"), "a.b.c");
        assert_eq!(stem_of("沒有副檔名"), "沒有副檔名");
        assert_eq!(stem_of(".xlsx"), ".xlsx");
        assert_eq!(stem_of("尾巴點."), "尾巴點.");
    }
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

/// The 統編 that appears most often as seller or buyer (all-zero B2C buyers left out):
/// in a file of one company's invoices that is the company itself.
pub fn dominant_id(invoices: &[Invoice]) -> String {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for v in invoices {
        for id in [v.seller_id.trim(), v.buyer_id.trim()] {
            if crate::tin::is_8_digits(id) && !crate::tin::is_b2c_buyer(id) {
                *count.entry(id).or_default() += 1;
            }
        }
    }
    let mut best: Vec<(&str, usize)> = count.into_iter().collect();
    best.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    best.first().map(|(k, _)| k.to_string()).unwrap_or_default()
}

/// The subject of a file: the 8 digits at the start of its name, else the dominant 統編.
pub fn subject_of(ds: &Dataset) -> String {
    let stem = ds.file_name.split(['_', '-', ' ', '.']).next().unwrap_or("");
    if crate::tin::is_8_digits(stem) && ds.invoices.iter().any(|v| v.seller_id.trim() == stem || v.buyer_id.trim() == stem) {
        return stem.to_string();
    }
    dominant_id(&ds.invoices)
}

/// Whether `split_mixed` would split this file by `subject`.
pub fn split_mixed_check(ds: &Dataset, subject: &str) -> bool {
    let s = subject.trim();
    !s.is_empty() && ds.invoices.iter().any(|v| v.seller_id.trim() == s) && ds.invoices.iter().any(|v| v.buyer_id.trim() == s)
}

/// A file holding both 銷項 (subject is the seller) and 進項 (subject is the buyer) is split in two.
/// Files with only one side come back as they are, so single 進項 / 銷項 files work exactly as before.
pub fn split_mixed(ds: Dataset, subject: &str) -> Vec<Dataset> {
    let s = subject.trim();
    let sells = ds.invoices.iter().filter(|v| v.seller_id.trim() == s).count();
    let buys = ds.invoices.iter().filter(|v| v.buyer_id.trim() == s).count();
    if s.is_empty() || sells == 0 || buys == 0 {
        return vec![ds];
    }
    let neither = ds.invoices.len() - ds.invoices.iter().filter(|v| v.seller_id.trim() == s || v.buyer_id.trim() == s).count();
    let mut out = Vec::new();
    for kind in [Kind::Sales, Kind::Purchase] {
        let keep: std::collections::HashSet<&str> =
            ds.invoices.iter().filter(|v| if kind == Kind::Sales { v.seller_id.trim() == s } else { v.buyer_id.trim() == s && v.seller_id.trim() != s }).map(|v| v.number.as_str()).collect();
        let pick = |sh: &Sheet| {
            let col = sh.col("發票號碼").unwrap_or(0);
            Sheet { name: sh.name.clone(), headers: sh.headers.clone(), rows: sh.rows.filtered(|r| keep.contains(r.get(col).unwrap_or(""))) }
        };
        let (head, detail) = (pick(&ds.head), pick(&ds.detail));
        let Ok(mut part) = build(head, detail, &ds.file_name, s) else { continue };
        part.kind = kind;
        part.stem = ds.stem.clone();
        if neither > 0 {
            part.warnings.push(format!("有 {neither} 張發票的買方和賣方都不是 {s}，沒有放進進項或銷項"));
        }
        out.push(part);
    }
    out
}

#[cfg(test)]
mod split_tests {
    use super::*;
    fn sheet(rows: &[(&str, &str, &str)]) -> (Sheet, Sheet) {
        let h = ["發票號碼", "發票狀態", "發票日期", "買方統一編號", "買方名稱", "賣方統一編號", "賣方名稱", "銷售額合計", "應稅銷售額", "零稅銷售額", "免稅銷售額", "營業稅", "總計"];
        let head = Sheet {
            name: "btb411w_xls1".into(),
            headers: h.iter().map(|s| s.to_string()).collect(),
            rows: rows
                .iter()
                .map(|(no, buyer, seller)| [*no, "開立已確認", "2026-09-05 10:00:00", buyer, "", seller, "範例", "1000", "1000", "0", "0", "50", "1050"].iter().map(|s| s.to_string()).collect())
                .collect(),
        };
        let detail = Sheet {
            name: "btb411w_xls2".into(),
            headers: ["發票號碼", "品名", "金額"].iter().map(|s| s.to_string()).collect(),
            rows: rows.iter().map(|(no, _, _)| vec![no.to_string(), "影印紙".into(), "1000".into()]).collect(),
        };
        (head, detail)
    }
    #[test]
    fn mixed_file_splits_by_subject() {
        let (h, d) = sheet(&[("AA00000001", "99990015", "99990004"), ("AA00000002", "00000000", "99990004"), ("BB00000001", "99990004", "99990028"), ("CC00000001", "99990036", "99990042")]);
        let ds = build(h, d, "混合.xlsx", "").unwrap();
        assert_eq!(subject_of(&ds), "99990004");
        let parts = split_mixed(ds, "99990004");
        assert_eq!(parts.len(), 2);
        assert_eq!((parts[0].kind, parts[0].invoices.len(), parts[0].detail.rows.len()), (Kind::Sales, 2, 2));
        assert_eq!((parts[1].kind, parts[1].invoices.len(), parts[1].detail.rows.len()), (Kind::Purchase, 1, 1));
        assert!(parts[1].warnings.iter().any(|w| w.contains("1 張")));
    }
    #[test]
    fn merged_files_keep_the_first_name() {
        let (h1, d1) = sheet(&[("AA00000001", "99990015", "99990004")]);
        let (h2, d2) = sheet(&[("AA00000002", "99990015", "99990004")]);
        let a = build(h1, d1, "甲、乙.xlsx", "99990004").unwrap();
        assert_eq!(a.stem, "甲、乙");
        let b = build(h2, d2, "丙.v2.xlsx", "99990004").unwrap();
        assert_eq!(b.stem, "丙.v2");
        let m = merge(&a, &b, "99990004").unwrap();
        assert_eq!(m.file_name, "甲、乙.xlsx、丙.v2.xlsx");
        assert_eq!(m.stem, "甲、乙");
    }
    #[test]
    fn single_side_file_is_left_alone() {
        let (h, d) = sheet(&[("AA00000001", "99990015", "99990004"), ("AA00000002", "00000000", "99990004")]);
        let ds = build(h, d, "99990004_銷項_x.xlsx", "").unwrap();
        let n = ds.invoices.len();
        let parts = split_mixed(ds, "99990004");
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].invoices.len(), n);
    }
}

#[cfg(test)]
mod open_errors {
    #[test]
    fn a_broken_file_gets_a_plain_reason() {
        let dir = std::env::temp_dir().join(format!("eid_badfile_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("壞掉.xlsx");
        std::fs::write(&p, b"PK\x03\x04 not really a zip").unwrap();
        let e = super::read_file(&p, "").err().unwrap();
        assert!(e.contains("不是完整的 xlsx 檔"), "{e}");
        let e = super::read_file(&dir.join("沒有這個檔.xlsx"), "").err().unwrap();
        assert!(e.contains("找不到這個檔"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
