//! Excel 匯出：跟平台下載檔一樣分「發票」(表頭) 和「明細」兩頁，後面加判斷欄，另加「彙總」頁。

use crate::classify::{Cat, Judge, Nature};
use crate::model::*;
use crate::sales::{SalesReport, Totals, kind_label};
use rust_xlsxwriter::{Color, Format, FormatAlign, Workbook, Worksheet, XlsxError};
use std::path::{Path, PathBuf};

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
fn write_sheet(ws: &mut Worksheet, f: &Fmt, sheet: &Sheet, rows: &[usize], extra_heads: &[&str], mut extra: impl FnMut(usize) -> Vec<Cell>) -> Result<(), XlsxError> {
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
/// Where a file is written before it replaces the real one, in the same folder.
pub fn temp_path(target: &Path) -> PathBuf {
    let name = target.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    target.with_file_name(format!("{name}.寫入中"))
}

/// Where the old copy waits while the new one goes in. A .舊檔 left by an earlier run (a crash, a
/// failed put-back) is never overwritten: the next free name is used.
fn old_path(target: &Path) -> PathBuf {
    let name = target.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut p = target.with_file_name(format!("{name}.舊檔"));
    let mut k = 2;
    while p.exists() {
        p = target.with_file_name(format!("{name}.舊檔{k}"));
        k += 1;
    }
    p
}

/// Removes the temporary files of a batch that will not be used.
pub fn drop_temps(pairs: &[(PathBuf, PathBuf)]) {
    for (tmp, _) in pairs {
        let _ = std::fs::remove_file(tmp);
    }
}

/// Writes a batch of files: each to its temporary name first, then all are put in place
/// together. A failed write (full disk, no permission) removes the temporary files and changes
/// nothing; the error names the file.
pub fn write_all(targets: &[PathBuf], app: &str, mut write: impl FnMut(usize, &Path) -> Result<(), String>) -> Result<(), String> {
    let pairs: Vec<(PathBuf, PathBuf)> = targets.iter().map(|t| (temp_path(t), t.clone())).collect();
    for (k, (tmp, t)) in pairs.iter().enumerate() {
        if let Err(e) = write(k, tmp) {
            drop_temps(&pairs);
            let name = t.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            return Err(format!("「{name}」寫不出來：{e}（這次沒有改動任何檔案）"));
        }
    }
    swap_in(&pairs, app)
}

/// Puts every finished temporary file in place, all or none. If one target can't be replaced
/// (most often because it is open in Excel or Word), the files already replaced get their old
/// copies back, the temporary files are removed, and the error names that file.
pub fn swap_in(pairs: &[(PathBuf, PathBuf)], app: &str) -> Result<(), String> {
    swap_in_with(pairs, app, |a, b| std::fs::rename(a, b))
}

fn swap_in_with(pairs: &[(PathBuf, PathBuf)], app: &str, rename: impl Fn(&Path, &Path) -> std::io::Result<()>) -> Result<(), String> {
    let mut done: Vec<(&Path, Option<PathBuf>)> = Vec::new();
    let file = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // puts the old copies back; returns the ones that could not be (old copy, its real name)
    let undo = |done: &[(&Path, Option<PathBuf>)]| -> Vec<(String, String)> {
        let mut stuck = Vec::new();
        for (t, old) in done.iter().rev() {
            if let Some(o) = old {
                let _ = std::fs::remove_file(t);
                if rename(o, t).is_err() {
                    stuck.push((file(o), file(t)));
                }
            } else {
                let _ = std::fs::remove_file(t);
            }
        }
        stuck
    };
    let fail = |target: &Path, stuck: Vec<(String, String)>| {
        let name = file(target);
        let head = format!("「{name}」存不進去，可能正開在 {app} 裡。請先在 {app} 關掉它再匯出一次");
        if stuck.is_empty() {
            format!("{head}（這次沒有改動任何檔案）")
        } else {
            let list: Vec<String> = stuck.iter().map(|(o, t)| format!("「{o}」改回「{t}」")).collect();
            format!("{head}。另外有舊檔沒能改回原名，原來的內容都還在：請把{}", list.join("、"))
        }
    };
    for (tmp, target) in pairs {
        let old = if target.exists() {
            let o = old_path(target);
            if rename(target, &o).is_err() {
                let stuck = undo(&done);
                drop_temps(pairs);
                return Err(fail(target, stuck));
            }
            Some(o)
        } else {
            None
        };
        if rename(tmp, target).is_err() {
            let mut stuck = Vec::new();
            if let Some(o) = &old {
                if rename(o, target).is_err() {
                    stuck.push((file(o), file(target)));
                }
            }
            stuck.extend(undo(&done));
            drop_temps(pairs);
            return Err(fail(target, stuck));
        }
        done.push((target.as_path(), old));
    }
    for (_, old) in done {
        if let Some(o) = old {
            let _ = std::fs::remove_file(o);
        }
    }
    Ok(())
}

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
    // 小計 and 合計 rows in bold
    let bold = label.contains("計");
    if bold {
        ws.write_string_with_format(*r, 0, label, &f.bold)?;
    } else {
        ws.write_string(*r, 0, label)?;
    }
    let cells = [
        (x.count as i64, false),
        (x.taxable_count as i64, false),
        (x.untaxed, true),
        (x.tax, true),
        (x.total, true),
        (x.zero_count as i64, false),
        (x.zero_rated, true),
        (x.exempt_count as i64, false),
        (x.exempt, true),
        (x.grand(), true),
    ];
    for (c, (v, money)) in cells.into_iter().enumerate() {
        if money {
            ws.write_number_with_format(*r, (c + 1) as u16, v as f64, if bold { &f.bold_money } else { &f.money })?;
        } else {
            ws.write_number(*r, (c + 1) as u16, v as f64)?;
        }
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
        let extra = ["計入申報", "買方類型", "申報期", "課稅別判斷", "應稅未稅", "稅額", "應稅含稅", "零稅率", "免稅", "全部合計", "備註"];
        write_sheet(ws, &f, &ds.head, &all, &extra, |src| {
            let Some(&i) = by_row.get(&src) else {
                return vec![];
            };
            let (v, c) = (&ds.invoices[i], &rep.calcs[i]);
            if !c.included {
                let mut out = vec![t("不計入")];
                out.extend((0..9).map(|_| t("")));
                out.push(t(c.reason.clone()));
                return out;
            }
            vec![
                t("計入"),
                t(if c.b2c {
                    "B2C"
                } else if c.odd_buyer {
                    "統編空白或不是8碼"
                } else {
                    "一般統編"
                }),
                t(period_of(&v.date).map(period_label).unwrap_or_default()),
                t(kind_label(c)),
                Cell::Money(c.untaxed),
                Cell::Money(c.tax),
                Cell::Money(c.total),
                Cell::Money(c.zero_rated),
                Cell::Money(c.exempt),
                Cell::Money(c.grand()),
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
        ws.write_string(1, 0, "應稅未稅＋稅額＝應稅含稅；零稅率、免稅整張另計，不拆稅；全部合計＝應稅含稅＋零稅率＋免稅。混合課稅的發票同時算在應稅和零稅率／免稅的張數裡。").map_err(e)?;
        let heads = ["項目", "張數", "應稅張數", "應稅未稅", "稅額", "應稅含稅", "零稅率張數", "零稅率", "免稅張數", "免稅", "全部合計"];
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
        for c in 1..11 {
            ws.set_column_width(c, 13).map_err(e)?;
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
        let Some(&i) = by_row.get(&src) else {
            return vec![];
        };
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
            let Some(&(i, k)) = line_of.get(&src) else {
                return vec![];
            };
            let lj = &finals[i].judge.lines[k];
            vec![t(finals[i].cat.label()), t(lj.cat.map(|c| c.label()).unwrap_or("—")), t(lj.reason.clone()), t(if lj.cat.is_some() { lj.nature.label() } else { "" })]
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
        ws.write_string(1, 0, "一張發票只要有一個品項不可扣，整張不可扣；品名模糊時查賣方的營業項目，趨近不可扣的歸不可扣。").map_err(e)?;
        ws.write_string(2, 0, "未稅＝應稅銷售額，不含稅額；零稅率、免稅另列，混合課稅的發票兩邊都算張數。").map_err(e)?;
        let heads = ["分類", "張數", "應稅張數", "應稅未稅", "稅額", "應稅含稅", "零稅率張數", "零稅率", "免稅張數", "免稅", "全部合計"];
        for (c, h) in heads.iter().enumerate() {
            ws.write_string_with_format(3, c as u16, *h, &f.head).map_err(e)?;
        }
        let amts: Vec<crate::sales::SalesCalc> = ds.invoices.iter().map(crate::sales::purchase_amounts).collect();
        let mut r = 4;
        let mut sum = Totals::default();
        for cat in Cat::ALL {
            if only.is_some_and(|c| c != cat) {
                continue;
            }
            let mut x = Totals::default();
            for (i, a) in amts.iter().enumerate() {
                if finals[i].judge.included && finals[i].cat == cat {
                    x.add(a);
                    sum.add(a);
                }
            }
            totals_rows(ws, &f, &mut r, cat.label(), &x).map_err(e)?;
        }
        if only.is_none() {
            totals_rows(ws, &f, &mut r, "合計", &sum).map_err(e)?;
        }
        // 成本 / 費用 / 固定資產 by class: 應稅未稅 and counts
        r += 1;
        ws.write_string_with_format(r, 0, "成本、費用、固定資產的應稅未稅", &f.bold).map_err(e)?;
        r += 1;
        let cats: Vec<Cat> = Cat::ALL.into_iter().filter(|c| only.is_none_or(|o| o == *c)).collect();
        ws.write_string_with_format(r, 0, "性質", &f.head).map_err(e)?;
        let mut col = 1u16;
        for c in &cats {
            ws.write_string_with_format(r, col, &format!("{}張數", c.label()), &f.head).map_err(e)?;
            ws.write_string_with_format(r, col + 1, &format!("{}未稅", c.label()), &f.head).map_err(e)?;
            col += 2;
        }
        ws.write_string_with_format(r, col, "張數", &f.head).map_err(e)?;
        ws.write_string_with_format(r, col + 1, "應稅未稅合計", &f.head).map_err(e)?;
        ws.write_string_with_format(r, col + 2, "零稅率＋免稅", &f.head).map_err(e)?;
        r += 1;
        for n in Nature::ALL.iter().map(Some).chain(std::iter::once(None)) {
            ws.write_string(r, 0, n.map(|n| n.label()).unwrap_or("合計")).map_err(e)?;
            let mut col = 1u16;
            let (mut tn, mut tv, mut other) = (0usize, 0i64, 0i64);
            for c in &cats {
                let (mut k, mut v) = (0usize, 0i64);
                for (i, a) in amts.iter().enumerate() {
                    if finals[i].judge.included && finals[i].cat == *c && n.is_none_or(|n| finals[i].nature == *n) {
                        k += a.has_taxable() as usize;
                        v += a.untaxed;
                        other += a.zero_rated + a.exempt;
                    }
                }
                ws.write_number(r, col, k as f64).map_err(e)?;
                ws.write_number_with_format(r, col + 1, v as f64, &f.money).map_err(e)?;
                tn += k;
                tv += v;
                col += 2;
            }
            ws.write_number(r, col, tn as f64).map_err(e)?;
            ws.write_number_with_format(r, col + 1, tv as f64, &f.money).map_err(e)?;
            ws.write_number_with_format(r, col + 2, other as f64, &f.money).map_err(e)?;
            r += 1;
        }
        if only.is_none() {
            r += 1;
            let out = ds.invoices.iter().enumerate().filter(|(i, _)| !finals[*i].judge.included).count();
            if out > 0 {
                ws.write_string(r, 0, &format!("另有 {out} 張不是主體的或不是開立已確認，沒有列入（見「未列入」頁）。")).map_err(e)?;
            }
        }
        ws.set_column_width(0, 16).map_err(e)?;
        for c in 1..11 {
            ws.set_column_width(c, 13).map_err(e)?;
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

#[cfg(test)]
mod swap_tests {
    use super::*;

    fn setup(tag: &str) -> (PathBuf, Vec<(PathBuf, PathBuf)>) {
        let dir = std::env::temp_dir().join(format!("eid-swap-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut pairs = Vec::new();
        for n in ["a_可扣.xlsx", "a_不可扣.xlsx", "a_人工判斷.xlsx"] {
            let t = dir.join(n);
            std::fs::write(&t, "old").unwrap();
            let tmp = temp_path(&t);
            std::fs::write(&tmp, "new").unwrap();
            pairs.push((tmp, t));
        }
        (dir, pairs)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        v.sort();
        v
    }

    #[test]
    fn all_replaced() {
        let (dir, pairs) = setup("ok");
        swap_in(&pairs, "Excel").unwrap();
        for (_, t) in &pairs {
            assert_eq!(std::fs::read_to_string(t).unwrap(), "new");
        }
        assert_eq!(names(&dir).len(), 3, "{:?}", names(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn one_locked_puts_all_back() {
        // the second file can't be moved, as when Excel holds it open
        for locked_step in [0usize, 1] {
            let (dir, pairs) = setup(&format!("lock{locked_step}"));
            let blocked = pairs[1].1.clone();
            let r = swap_in_with(&pairs, "Excel", |a, b| {
                let hit = if locked_step == 0 { a == blocked.as_path() } else { b == blocked.as_path() && !a.to_string_lossy().ends_with(".舊檔") };
                if hit { Err(std::io::Error::other("locked")) } else { std::fs::rename(a, b) }
            });
            let e = r.unwrap_err();
            assert!(e.contains("a_不可扣.xlsx") && e.contains("請先在 Excel 關掉它再匯出一次"), "{e}");
            for (_, t) in &pairs {
                assert_eq!(std::fs::read_to_string(t).unwrap(), "old", "{}", t.display());
            }
            assert_eq!(names(&dir).len(), 3, "leftovers {:?}", names(&dir));
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn leftover_old_copy_is_kept() {
        let (dir, pairs) = setup("leftover");
        // a .舊檔 from an earlier crash holds something the user may need
        let left = dir.join("a_可扣.xlsx.舊檔");
        std::fs::write(&left, "from before").unwrap();
        swap_in(&pairs, "Excel").unwrap();
        assert_eq!(std::fs::read_to_string(&left).unwrap(), "from before");
        assert_eq!(std::fs::read_to_string(&pairs[0].1).unwrap(), "new");
        assert_eq!(names(&dir).len(), 4, "{:?}", names(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_put_back_names_the_old_copy() {
        let (dir, pairs) = setup("stuck");
        let blocked = pairs[1].1.clone();
        let first = pairs[0].1.clone();
        // the second can't be replaced, and the first one's old copy can't be put back either
        let r = swap_in_with(&pairs, "Excel", |a, b| {
            if b == blocked.as_path() && !a.to_string_lossy().ends_with(".舊檔") {
                return Err(std::io::Error::other("locked"));
            }
            if b == first.as_path() && a.to_string_lossy().ends_with(".舊檔") {
                return Err(std::io::Error::other("locked"));
            }
            std::fs::rename(a, b)
        });
        let e = r.unwrap_err();
        assert!(e.contains("a_可扣.xlsx.舊檔") && e.contains("改回「a_可扣.xlsx」") && !e.contains("沒有改動任何檔案"), "{e}");
        assert_eq!(std::fs::read_to_string(dir.join("a_可扣.xlsx.舊檔")).unwrap(), "old");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn new_files_with_nothing_there() {
        let dir = std::env::temp_dir().join(format!("eid-swap-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let t = dir.join("甲、乙_可扣.xlsx");
        std::fs::write(temp_path(&t), "new").unwrap();
        swap_in(&[(temp_path(&t), t.clone())], "Excel").unwrap();
        assert_eq!(names(&dir), vec!["甲、乙_可扣.xlsx".to_string()]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
