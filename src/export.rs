//! Excel 匯出：跟平台下載檔一樣分「發票」(表頭) 和「明細」兩頁，後面加判斷欄，另加「彙總」頁。

use crate::classify::{Cat, Judge, Nature};
use crate::model::*;
use crate::sales::{SalesReport, Totals};
use rust_xlsxwriter::{Color, Format, FormatAlign, Workbook, Worksheet, XlsxError};
use std::path::Path;

const NUMERIC: [&str; 9] = ["銷售額合計", "應稅銷售額", "零稅銷售額", "免稅銷售額", "營業稅", "總計", "數量", "單價", "金額"];

pub struct Fmt {
    head: Format,
    head_added: Format,
    money: Format,
    text: Format,
    bold: Format,
    bold_money: Format,
}

impl Fmt {
    fn new() -> Fmt {
        let head = Format::new().set_bold().set_background_color(Color::RGB(0xDDEBF7)).set_align(FormatAlign::Center);
        Fmt {
            head_added: head.clone().set_background_color(Color::RGB(0xFCE4D6)),
            head,
            money: Format::new().set_num_format("#,##0"),
            text: Format::new().set_num_format("@"),
            bold: Format::new().set_bold(),
            bold_money: Format::new().set_bold().set_num_format("#,##0"),
        }
    }
}

fn put(ws: &mut Worksheet, f: &Fmt, r: u32, c: u16, header: &str, v: &str) -> Result<(), XlsxError> {
    if NUMERIC.contains(&norm(header).as_str()) {
        let t: String = v.trim().chars().filter(|c| *c != ',').collect();
        if let Ok(x) = t.parse::<f64>() {
            let fmt = if x.fract() == 0.0 { &f.money } else { &f.text };
            if x.fract() == 0.0 {
                ws.write_number_with_format(r, c, x, fmt)?;
            } else {
                ws.write_number(r, c, x)?;
            }
            return Ok(());
        }
    }
    if v.is_empty() {
        return Ok(());
    }
    ws.write_string_with_format(r, c, v, &f.text)?;
    Ok(())
}

/// Writes one sheet: the original columns, then `extra` columns.
fn write_sheet(
    ws: &mut Worksheet,
    f: &Fmt,
    sheet: &Sheet,
    rows: &[usize],
    extra_heads: &[&str],
    mut extra: impl FnMut(usize) -> Vec<Cell>,
) -> Result<(), XlsxError> {
    let mut original: Vec<String> = sheet.headers.clone();
    while original.last().is_some_and(|h| h.trim().is_empty()) {
        original.pop();
    }
    // written exactly as in the source file; matched without whitespace
    let headers: Vec<String> = original.iter().map(|h| norm(h)).collect();
    let n = headers.len();
    if n + extra_heads.len() == 0 {
        // the source file had no such sheet (e.g. no 明細): leave the sheet empty
        return Ok(());
    }
    for (c, h) in original.iter().enumerate() {
        ws.write_string_with_format(0, c as u16, h, &f.head)?;
    }
    for (k, h) in extra_heads.iter().enumerate() {
        ws.write_string_with_format(0, (n + k) as u16, *h, &f.head_added)?;
    }
    for (out_r, &src) in rows.iter().enumerate() {
        let r = (out_r + 1) as u32;
        let row = &sheet.rows[src];
        for c in 0..n {
            put(ws, f, r, c as u16, &headers[c], row.get(c).map(|s| s.as_str()).unwrap_or(""))?;
        }
        for (k, cell) in extra(src).into_iter().enumerate() {
            let c = (n + k) as u16;
            match cell {
                Cell::Text(s) if !s.is_empty() => {
                    ws.write_string(r, c, &s)?;
                }
                Cell::Money(v) => {
                    ws.write_number_with_format(r, c, v as f64, &f.money)?;
                }
                _ => {}
            }
        }
    }
    let last_col = (n + extra_heads.len()).saturating_sub(1) as u16;
    ws.autofilter(0, 0, rows.len() as u32, last_col)?;
    ws.set_freeze_panes(1, 1)?;
    for c in 0..=last_col {
        let h = if (c as usize) < n { headers[c as usize].as_str() } else { extra_heads[c as usize - n] };
        let w = match h {
            "買方名稱" | "賣方名稱" | "傳送方名稱" | "品名" | "備註" | "總備註" => 30.0,
            "發票日期" | "開立確認時間" | "最後異動時間" => 19.0,
            _ => 12.0,
        };
        ws.set_column_width(c, w)?;
    }
    Ok(())
}

fn sheet_name<'a>(s: &'a Sheet, fallback: &'a str) -> &'a str {
    if s.name.trim().is_empty() { fallback } else { s.name.as_str() }
}

/// Export file name: the source file's own name with a note after it.
pub fn file_name(ds: &Dataset, note: &str) -> String {
    format!("{}_{note}.xlsx", ds.stem)
}

pub enum Cell {
    Text(String),
    Money(i64),
}

fn t(s: impl Into<String>) -> Cell {
    Cell::Text(s.into())
}

fn totals_rows(ws: &mut Worksheet, f: &Fmt, r: &mut u32, label: &str, x: &Totals) -> Result<(), XlsxError> {
    ws.write_string(*r, 0, label)?;
    ws.write_number(*r, 1, x.count as f64)?;
    for (c, v) in [x.untaxed, x.zero_rated, x.exempt, x.sales(), x.tax, x.total].into_iter().enumerate() {
        ws.write_number_with_format(*r, (c + 2) as u16, v as f64, &f.money)?;
    }
    *r += 1;
    Ok(())
}

pub fn export_sales(path: &Path, ds: &Dataset, rep: &SalesReport, subject: &str) -> Result<(), String> {
    let f = Fmt::new();
    let mut wb = Workbook::new();
    let e = |e: XlsxError| e.to_string();
    let all: Vec<usize> = (0..ds.head.rows.len()).collect();
    let by_row: std::collections::HashMap<usize, usize> = ds.invoices.iter().enumerate().map(|(i, v)| (v.row, i)).collect();
    {
        let ws = wb.add_worksheet().set_name(sheet_name(&ds.head, "發票")).map_err(e)?;
        let extra = ["計入申報", "買方類型", "申報期", "計算未稅", "計算稅額", "計算含稅", "備註"];
        write_sheet(ws, &f, &ds.head, &all, &extra, |src| {
            let Some(&i) = by_row.get(&src) else { return vec![] };
            let (v, c) = (&ds.invoices[i], &rep.calcs[i]);
            if !c.included {
                return vec![t("不計入"), t(""), t(""), t(""), t(""), t(""), t(c.reason.clone())];
            }
            vec![
                t("計入"),
                t(if c.b2c { "B2C" } else { "一般統編" }),
                t(period_of(&v.date).map(period_label).unwrap_or_default()),
                Cell::Money(c.untaxed + c.zero_rated + c.exempt),
                Cell::Money(c.tax),
                Cell::Money(c.total),
                t(c.reason.clone()),
            ]
        })
        .map_err(e)?;
    }
    {
        let ws = wb.add_worksheet().set_name(sheet_name(&ds.detail, "明細")).map_err(e)?;
        let rows: Vec<usize> = (0..ds.detail.rows.len()).collect();
        write_sheet(ws, &f, &ds.detail, &rows, &[], |_| vec![]).map_err(e)?;
    }
    {
        let ws = wb.add_worksheet().set_name("彙總").map_err(e)?;
        ws.write_string_with_format(0, 0, &format!("銷項彙總　主體 {subject}　來源 {}", ds.file_name), &f.bold).map_err(e)?;
        ws.write_string(1, 0, "只計「開立已確認」；買方統編為 0 或空白的 B2C 發票，含稅金額 ÷1.05 算未稅、÷1.05×0.05 算稅額，各自四捨五入到整數。").map_err(e)?;
        let heads = ["項目", "張數", "應稅未稅", "零稅", "免稅", "銷售額合計", "稅額", "含稅合計"];
        let mut r = 3;
        for (c, h) in heads.iter().enumerate() {
            ws.write_string_with_format(r, c as u16, *h, &f.head).map_err(e)?;
        }
        r += 1;
        for (p, pt) in &rep.periods {
            let lab = if p.0 == 0 { "日期不明".to_string() } else { period_label(*p) };
            totals_rows(ws, &f, &mut r, &format!("{lab} 一般統編"), &pt.b2b).map_err(e)?;
            totals_rows(ws, &f, &mut r, &format!("{lab} B2C"), &pt.b2c).map_err(e)?;
            totals_rows(ws, &f, &mut r, &format!("{lab} 小計"), &pt.all).map_err(e)?;
        }
        if rep.periods.len() > 1 {
            totals_rows(ws, &f, &mut r, "全部合計", &rep.all.all).map_err(e)?;
        }
        r += 1;
        ws.write_string(r, 0, &format!("不計入 {} 張（其中作廢 {} 張），見發票頁的「計入申報」欄。", rep.excluded, rep.voided)).map_err(e)?;
        ws.set_column_width(0, 26).map_err(e)?;
        for c in 1..8 {
            ws.set_column_width(c, 14).map_err(e)?;
        }
    }
    wb.save(path).map_err(|e| format!("存檔失敗：{e}"))
}

/// Final decision for one purchase invoice (rule result plus any manual move).
pub struct Final<'a> {
    pub judge: &'a Judge,
    pub cat: Cat,
    pub nature: Nature,
    pub moved: bool,
    pub note: String,
}

/// `only`: write just one category (for one-file-per-category export).
pub fn export_purchases(path: &Path, ds: &Dataset, finals: &[Final], subject: &str, only: Option<Cat>) -> Result<(), String> {
    let f = Fmt::new();
    let mut wb = Workbook::new();
    let e = |e: XlsxError| e.to_string();
    let keep = |i: usize| finals[i].judge.included && only.is_none_or(|c| finals[i].cat == c);
    let by_row: std::collections::HashMap<usize, usize> = ds.invoices.iter().enumerate().map(|(i, v)| (v.row, i)).collect();
    let mut head_rows: Vec<usize> = ds.invoices.iter().enumerate().filter(|(i, _)| keep(*i)).map(|(_, v)| v.row).collect();
    // group by category, then keep the file's order
    head_rows.sort_by_key(|r| (finals[by_row[r]].cat, *r));
    let extra = ["判斷結果", "備註", "成本或費用", "建議科目", "可扣稅額", "手動調整"];
    let extra_cells = |src: usize| {
        let Some(&i) = by_row.get(&src) else { return vec![] };
        let fi = &finals[i];
        let reason = if fi.moved {
            if fi.note.is_empty() { format!("手動改為{}（規則原本：{}，{}）", fi.cat.label(), fi.judge.cat.label(), fi.judge.reason) } else { fi.note.clone() }
        } else {
            fi.judge.reason.clone()
        };
        vec![
            t(fi.cat.label()),
            t(reason),
            t(fi.nature.label()),
            t(fi.judge.account.clone()),
            Cell::Money(crate::classify::deductible_tax(&ds.invoices[i], fi.cat)),
            t(if fi.moved { "是" } else { "" }),
        ]
    };
    {
        let ws = wb.add_worksheet().set_name(sheet_name(&ds.head, "發票")).map_err(e)?;
        write_sheet(ws, &f, &ds.head, &head_rows, &extra, extra_cells).map_err(e)?;
    }
    {
        // detail rows of the kept invoices, in the same order
        let mut line_of: std::collections::HashMap<usize, (usize, usize)> = std::collections::HashMap::new();
        let mut rows = Vec::new();
        for &hr in &head_rows {
            let i = by_row[&hr];
            for (k, l) in ds.invoices[i].lines.iter().enumerate() {
                rows.push(l.row);
                line_of.insert(l.row, (i, k));
            }
        }
        let ws = wb.add_worksheet().set_name(sheet_name(&ds.detail, "明細")).map_err(e)?;
        write_sheet(ws, &f, &ds.detail, &rows, &["發票判斷", "品項判斷", "備註", "品項性質"], |src| {
            let Some(&(i, k)) = line_of.get(&src) else { return vec![] };
            let lj = &finals[i].judge.lines[k];
            vec![
                t(finals[i].cat.label()),
                t(lj.cat.map(|c| c.label()).unwrap_or("—")),
                t(lj.reason.clone()),
                t(if lj.cat.is_some() { lj.nature.label() } else { "" }),
            ]
        })
        .map_err(e)?;
    }
    {
        let ws = wb.add_worksheet().set_name("彙總").map_err(e)?;
        let title = match only {
            Some(c) => format!("進項判斷　{}　主體 {subject}　來源 {}", c.label(), ds.file_name),
            None => format!("進項判斷　主體 {subject}　來源 {}", ds.file_name),
        };
        ws.write_string_with_format(0, 0, &title, &f.bold).map_err(e)?;
        ws.write_string(1, 0, "一張發票只要有一個品項不能扣，整張不能扣；品名模糊時查賣方的營業項目，趨近不能扣的歸不能扣。").map_err(e)?;
        for (c, h) in ["分類", "張數", "銷售額", "稅額", "總計"].iter().enumerate() {
            ws.write_string_with_format(3, c as u16, *h, &f.head).map_err(e)?;
        }
        let mut r = 4;
        let mut sum = (0usize, 0i64, 0i64, 0i64);
        for cat in Cat::ALL {
            if only.is_some_and(|c| c != cat) {
                continue;
            }
            let (mut n, mut s, mut tx, mut tot) = (0, 0, 0, 0);
            for (i, v) in ds.invoices.iter().enumerate() {
                if finals[i].judge.included && finals[i].cat == cat {
                    n += 1;
                    s += v.sales_total;
                    tx += v.tax;
                    tot += v.total;
                }
            }
            ws.write_string(r, 0, cat.label()).map_err(e)?;
            ws.write_number(r, 1, n as f64).map_err(e)?;
            for (c, x) in [s, tx, tot].into_iter().enumerate() {
                ws.write_number_with_format(r, (c + 2) as u16, x as f64, &f.money).map_err(e)?;
            }
            sum = (sum.0 + n, sum.1 + s, sum.2 + tx, sum.3 + tot);
            r += 1;
        }
        if only.is_none() {
            ws.write_string_with_format(r, 0, "合計", &f.bold).map_err(e)?;
            ws.write_number(r, 1, sum.0 as f64).map_err(e)?;
            for (c, x) in [sum.1, sum.2, sum.3].into_iter().enumerate() {
                ws.write_number_with_format(r, (c + 2) as u16, x as f64, &f.bold_money).map_err(e)?;
            }
            r += 2;
            let out = ds.invoices.iter().enumerate().filter(|(i, _)| !finals[*i].judge.included).count();
            if out > 0 {
                ws.write_string(r, 0, &format!("另有 {out} 張不是主體的或不是開立已確認，沒有列入（見「未列入」頁）。")).map_err(e)?;
            }
        }
        ws.set_column_width(0, 16).map_err(e)?;
        for c in 1..5 {
            ws.set_column_width(c, 14).map_err(e)?;
        }
    }
    if only.is_none() {
        let rows: Vec<usize> = ds.invoices.iter().enumerate().filter(|(i, _)| !finals[*i].judge.included).map(|(_, v)| v.row).collect();
        if !rows.is_empty() {
            let ws = wb.add_worksheet().set_name("未列入").map_err(e)?;
            write_sheet(ws, &f, &ds.head, &rows, &["備註"], |src| by_row.get(&src).map(|&i| vec![t(finals[i].judge.reason.clone())]).unwrap_or_default()).map_err(e)?;
        }
    }
    wb.save(path).map_err(|e| format!("存檔失敗：{e}"))
}
