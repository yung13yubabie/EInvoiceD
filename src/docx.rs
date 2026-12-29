//! 統一發票證明單 as a Word file: A4, three clients to a page, cut lines between them.
//! Written as plain Office Open XML so the layout (exact row heights, borders, fonts) is fixed.

use crate::cover::{Client, Clients, CoverEntry, Range};
use crate::model::fmt_money;
use std::io::Write;
use std::path::Path;

const BLOCK_CM: f64 = 9.2; // one client's block; three fit on an A4 page with the margins below
const CONTENT_CM: f64 = 18.6;

fn twips(cm: f64) -> i64 {
    (cm * 566.929).round() as i64
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            // characters XML 1.0 can't hold are dropped
            c if (c as u32) < 0x20 && c != '\t' => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => o.push(c),
        }
    }
    o
}

/// Rough printed width in cm: CJK and full-width characters are one em, others about half.
fn width_cm(s: &str, pt: f64) -> f64 {
    let em = pt * 0.03528; // 1 pt = 0.03528 cm
    s.chars().map(|c| if c.is_ascii() { 0.52 * em } else { em }).sum()
}

/// The largest size from `start` down to `min` (half-point steps) at which `s` fits in `cm`.
fn fit_pt(s: &str, cm: f64, start: f64, min: f64) -> f64 {
    let mut pt = start;
    while pt > min && width_cm(s, pt) > cm {
        pt -= 0.5;
    }
    pt
}

fn run(text: &str, pt: f64, bold: bool) -> String {
    let b = if bold { "<w:b/><w:bCs/>" } else { "" };
    let hp = (pt * 2.0).round() as i64;
    format!(r#"<w:r><w:rPr>{b}<w:sz w:val="{hp}"/><w:szCs w:val="{hp}"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r>"#, esc(text))
}

fn para(runs: &str, align: &str, line_pt: Option<f64>) -> String {
    let sp = match line_pt {
        Some(p) => format!(r#"<w:spacing w:before="0" w:after="0" w:line="{}" w:lineRule="exact"/>"#, (p * 20.0).round() as i64),
        None => r#"<w:spacing w:before="0" w:after="0"/>"#.to_string(),
    };
    format!(r#"<w:p><w:pPr>{sp}<w:jc w:val="{align}"/></w:pPr>{runs}</w:p>"#)
}

/// A spacer paragraph of a fixed height.
fn gap(pt: f64) -> String {
    para(&run("", 1.0, false), "left", Some(pt))
}

fn borders(sz: u32, kind: &str, edges: &[&str]) -> String {
    let mut b = String::from("<w:tblBorders>");
    for e in ["top", "left", "bottom", "right", "insideH", "insideV"] {
        if edges.contains(&e) {
            b.push_str(&format!(r#"<w:{e} w:val="{kind}" w:sz="{sz}" w:space="0" w:color="000000"/>"#));
        } else {
            b.push_str(&format!(r#"<w:{e} w:val="nil"/>"#));
        }
    }
    b.push_str("</w:tblBorders>");
    b
}

struct Cell {
    text: String,
    pt: f64,
    bold: bool,
    align: &'static str,
}

fn cell(text: impl Into<String>, pt: f64, bold: bool, align: &'static str) -> Cell {
    Cell { text: text.into(), pt, bold, align }
}

/// A grid table with exact row heights. `inner` is content placed in cells as-is when given.
fn table(widths: &[f64], heights: &[f64], rows: &[Vec<Cell>], border_sz: u32) -> String {
    let all = ["top", "left", "bottom", "right", "insideH", "insideV"];
    let total: f64 = widths.iter().sum();
    let mut t = format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="{}" w:type="dxa"/><w:tblLayout w:type="fixed"/>{}<w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="50" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="50" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid>"#,
        twips(total),
        borders(border_sz, "single", &all)
    );
    for w in widths {
        t.push_str(&format!(r#"<w:gridCol w:w="{}"/>"#, twips(*w)));
    }
    t.push_str("</w:tblGrid>");
    for (r, row) in rows.iter().enumerate() {
        t.push_str(&format!(r#"<w:tr><w:trPr><w:cantSplit/><w:trHeight w:val="{}" w:hRule="exact"/></w:trPr>"#, twips(heights[r.min(heights.len() - 1)])));
        // an exact line height that fits inside the row, so no glyph is cut at the bottom
        let row_pt = heights[r.min(heights.len() - 1)] / 0.03528;
        for (c, x) in row.iter().enumerate() {
            let line = (x.pt * 1.25).min(row_pt - 1.0);
            t.push_str(&format!(
                r#"<w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/><w:vAlign w:val="center"/></w:tcPr>{}</w:tc>"#,
                twips(widths[c]),
                para(&run(&x.text, x.pt, x.bold), x.align, Some(line))
            ));
        }
        t.push_str("</w:tr>");
    }
    t.push_str("</w:tbl>");
    t
}

/// 「115 年 9-10 月份」: the entry's own text if typed, else from its 申報期.
pub fn period_text(e: &CoverEntry) -> (String, String) {
    let y = if e.label_year.trim().is_empty() { e.period.0.to_string() } else { e.label_year.trim().to_string() };
    let m = if e.label_months.trim().is_empty() { format!("{}-{}", e.period.1, e.period.1 + 1) } else { e.label_months.trim().to_string() };
    (y, m)
}

/// 備註 on the cover: the client's own 備註, then this period's.
pub fn note_text(e: &CoverEntry, c: Option<&Client>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(c) = c {
        let n = c.note.split_whitespace().collect::<Vec<_>>().join(" ");
        if !n.is_empty() {
            parts.push(n);
        }
    }
    let n = e.note.split_whitespace().collect::<Vec<_>>().join(" ");
    if !n.is_empty() {
        parts.push(n);
    }
    parts.join("；")
}

/// One client's block, laid out to fit the 9.2 cm row. Returns the XML and any warning.
fn block(e: &CoverEntry, c: Option<&Client>) -> (String, Option<String>) {
    let mut warn = None;
    let mut x = String::new();
    let (y, m) = period_text(e);
    x.push_str(&para(&run(&format!("{y} 年 {m} 月份統一發票證明單"), 13.0, true), "center", Some(17.0)));
    // heading: 簡稱 and #代號
    let short = c.map(|c| c.short.trim()).filter(|s| !s.is_empty()).unwrap_or(e.id.as_str()).to_string();
    let code = c.map(|c| c.code.trim().to_string()).filter(|s| !s.is_empty()).map(|s| format!("  #{s}")).unwrap_or_default();
    let name_pt = fit_pt(&format!("{short}{code}"), CONTENT_CM - 0.4, 17.0, 10.0);
    x.push_str(&para(&(run(&short, name_pt, true) + &run(&code, name_pt - 2.0, true)), "left", Some(name_pt + 5.0)));
    x.push_str(&para(&(run("統一編號：", 11.0, false) + &run(&e.id, 13.0, true)), "left", Some(16.0)));
    x.push_str(&gap(4.0));

    // number ranges (left) and amounts (right) side by side
    let mut rng: Vec<Vec<String>> = Vec::new();
    let used: Vec<&Range> = e.used.iter().collect();
    let blank: Vec<&Range> = e.blank.iter().collect();
    if used.is_empty() {
        rng.push(vec!["使用".into(), String::new(), String::new(), String::new()]);
    }
    for r in &used {
        rng.push(vec!["使用".into(), r.track.clone(), r.from.clone(), r.to.clone()]);
    }
    if blank.is_empty() {
        rng.push(vec!["空白".into(), String::new(), String::new(), String::new()]);
    }
    for r in &blank {
        rng.push(vec!["空白".into(), r.track.clone(), r.from.clone(), r.to.trim().to_string()]);
    }
    const MAX_RNG: usize = 10;
    let mut extra_note = String::new();
    if rng.len() > MAX_RNG {
        let rest: Vec<String> = rng[MAX_RNG - 1..].iter().map(|r| format!("{}{}{}～{}", r[0], r[1], r[2], r[3])).collect();
        extra_note = format!("其他字軌：{}", rest.join("、"));
        rng.truncate(MAX_RNG - 1);
        rng.push(vec!["其他".into(), String::new(), "見備註".into(), String::new()]);
    }
    // 3.9 cm for these tables; rows shrink when there are many 字軌
    let n_rows = rng.len().max(3) + 1;
    let row_h = (3.7 / n_rows as f64).min(0.62);
    // type size that leaves room for the line inside the row (1.25 × size + 1 pt)
    let base_pt = ((row_h / 0.03528 - 1.0) / 1.25).min(10.5).floor().max(6.0);
    let lw = [1.7, 1.1, 2.3, 2.3];
    let mut lrows = vec![vec![cell("電子發票", base_pt, true, "center"), cell("字軌", base_pt, true, "center"), cell("起號", base_pt, true, "center"), cell("迄號", base_pt, true, "center")]];
    for r in &rng {
        lrows.push(r.iter().enumerate().map(|(k, t)| cell(t.clone(), fit_pt(t, lw[k] - 0.15, base_pt, 6.0), false, "center")).collect());
    }
    let left = table(&lw, &[row_h], &lrows, 6);
    let rw = [2.3, 1.1, 2.35, 2.1, 2.35];
    let (pz, pzn) = (e.in_yes.zero + e.in_no.zero, e.in_yes.zero_count + e.in_no.zero_count);
    let (pe, pen) = (e.in_yes.exempt + e.in_no.exempt, e.in_yes.exempt_count + e.in_no.exempt_count);
    let extra = [e.has_sales && e.sales.zero_count > 0, e.has_sales && e.sales.exempt_count > 0, e.has_purchase && pzn > 0, e.has_purchase && pen > 0];
    // the rows share the 3.7 cm box, so more rows are lower, with type that still fits
    let rh = (3.7 / (4 + extra.iter().filter(|x| **x).count()) as f64).min(0.62);
    let rpt = ((rh / 0.03528 - 1.0) / 1.25).min(10.0).floor().max(6.0);
    let amt = |label: &str, show: bool, s: &crate::cover::Sums| -> Vec<Cell> {
        let mut v = vec![cell(label, fit_pt(label, rw[0] - 0.15, rpt, 6.0), false, "center")];
        let vals = if show { vec![s.count.to_string(), fmt_money(s.untaxed), fmt_money(s.tax), fmt_money(s.total)] } else { vec![String::new(); 4] };
        for (k, t) in vals.into_iter().enumerate() {
            let pt = fit_pt(&t, rw[k + 1] - 0.15, rpt, 6.0);
            v.push(cell(t, pt, false, "right"));
        }
        v
    };
    // 零稅率 and 免稅 rows only when there are any: count, the amount under 未稅 and 含稅, no 稅額
    let part = |label: &str, n: usize, v: i64| -> Vec<Cell> {
        let vals = [n.to_string(), fmt_money(v), "—".to_string(), fmt_money(v)];
        let mut row = vec![cell(label, fit_pt(label, rw[0] - 0.15, rpt, 6.0), false, "center")];
        for (k, t) in vals.into_iter().enumerate() {
            let pt = fit_pt(&t, rw[k + 1] - 0.15, rpt, 6.0);
            row.push(cell(t, pt, false, "right"));
        }
        row
    };
    let mut rrows = vec![
        ["", "張數", "未稅", "稅額", "含稅"].iter().map(|h| cell(*h, rpt, true, "center")).collect(),
        amt(if e.sales.zero_count + e.sales.exempt_count > 0 { "銷項應稅" } else { "銷項" }, e.has_sales, &e.sales),
    ];
    if extra[0] {
        rrows.push(part("銷項零稅率", e.sales.zero_count, e.sales.zero));
    }
    if extra[1] {
        rrows.push(part("銷項免稅", e.sales.exempt_count, e.sales.exempt));
    }
    rrows.push(amt("進項可扣", e.has_purchase, &e.in_yes));
    rrows.push(amt("進項不可扣", e.has_purchase, &e.in_no));
    if extra[2] {
        rrows.push(part("進項零稅率", pzn, pz));
    }
    if extra[3] {
        rrows.push(part("進項免稅", pen, pe));
    }
    let right = table(&rw, &[rh], &rrows, 6);
    // outer two-column layout table without borders
    let (lwid, rwid) = (7.8, 10.6);
    x.push_str(&format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="{}" w:type="dxa"/><w:tblLayout w:type="fixed"/>{}<w:tblCellMar><w:left w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid><w:gridCol w:w="{}"/><w:gridCol w:w="{}"/></w:tblGrid><w:tr><w:trPr><w:cantSplit/><w:trHeight w:val="{}" w:hRule="exact"/></w:trPr><w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/></w:tcPr>{left}{}</w:tc><w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/></w:tcPr>{right}{}</w:tc></w:tr></w:tbl>"#,
        twips(lwid + rwid),
        borders(0, "nil", &[]),
        twips(lwid),
        twips(rwid),
        twips(3.75),
        twips(lwid),
        gap(1.0),
        twips(rwid),
        gap(1.0),
    ));
    x.push_str(&gap(3.0));
    // sign-off boxes, stamped by hand
    let stamp = ["分", "算", "客自", "登銷", "登進"].iter().map(|t| cell(*t, 14.0, true, "center")).collect::<Vec<_>>();
    let empty = (0..5).map(|_| cell("", 10.0, false, "center")).collect::<Vec<_>>();
    x.push_str(&table(&[3.6; 5], &[0.68, 1.1], &[stamp, empty], 12));
    x.push_str(&gap(3.0));
    // 備註: up to two lines; smaller type when long, and cut with … when it still can't fit
    let mut note = note_text(e, c);
    if !extra_note.is_empty() {
        note = if note.is_empty() { extra_note } else { format!("{note}；{extra_note}") };
    }
    let avail = (CONTENT_CM - 0.3) * 2.0 - width_cm("備註：", 11.0);
    let mut pt = 11.0;
    while pt > 8.0 && width_cm(&note, pt) > avail {
        pt -= 0.5;
    }
    if width_cm(&note, pt) > avail {
        let mut cut = String::new();
        for ch in note.chars() {
            if width_cm(&format!("{cut}{ch}…"), pt) > avail {
                break;
            }
            cut.push(ch);
        }
        warn = Some(format!("{short} 的備註太長，封面只放得下前 {} 個字", cut.chars().count()));
        note = format!("{cut}…");
    }
    x.push_str(&para(&(run("備註：", 11.0, true) + &run(&note, pt, false)), "left", Some(pt + 3.0)));
    (x, warn)
}

/// Writes all entries, three to a page in list order. Returns warnings (notes cut short).
pub fn write_covers(path: &Path, entries: &[CoverEntry], clients: &Clients) -> Result<Vec<String>, String> {
    if entries.is_empty() {
        return Err("封面清單是空的".into());
    }
    let mut warns = Vec::new();
    let mut body = String::new();
    for (p, page) in entries.chunks(3).enumerate() {
        if p > 0 {
            body.push_str(r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/></w:pPr><w:r><w:br w:type="page"/></w:r></w:p>"#);
        }
        body.push_str(&format!(
            r#"<w:tbl><w:tblPr><w:tblW w:w="{}" w:type="dxa"/><w:tblLayout w:type="fixed"/>{}<w:tblCellMar><w:left w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid><w:gridCol w:w="{}"/></w:tblGrid>"#,
            twips(CONTENT_CM),
            borders(4, "dashed", &["insideH"]),
            twips(CONTENT_CM)
        ));
        for e in page {
            let (x, w) = block(e, clients.get(&e.id));
            warns.extend(w);
            body.push_str(&format!(
                r#"<w:tr><w:trPr><w:cantSplit/><w:trHeight w:val="{}" w:hRule="exact"/></w:trPr><w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/><w:vAlign w:val="center"/></w:tcPr>{x}</w:tc></w:tr>"#,
                twips(BLOCK_CM),
                twips(CONTENT_CM)
            ));
        }
        body.push_str("</w:tbl>");
    }
    body.push_str(&gap(1.0));
    let doc = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>{body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="0" w:footer="0" w:gutter="0"/></w:sectPr></w:body></w:document>"#,
        twips(0.7),
        twips(1.2),
        twips(0.6),
        twips(1.2)
    );
    let styles = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="標楷體" w:cs="Times New Roman"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="en-US" w:eastAsia="zh-TW"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:before="0" w:after="0"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="50" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="50" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style></w:styles>"#;
    let types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;
    let tmp = crate::export::temp_path(path);
    let write = || -> Result<(), String> {
        let f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let mut z = zip::ZipWriter::new(f);
        let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in [("[Content_Types].xml", types), ("_rels/.rels", rels), ("word/_rels/document.xml.rels", doc_rels), ("word/styles.xml", styles), ("word/document.xml", doc.as_str())] {
            z.start_file(name, opt).map_err(|e| e.to_string())?;
            z.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
        }
        z.finish().map_err(|e| e.to_string())?;
        Ok(())
    };
    let pairs = [(tmp.clone(), path.to_path_buf())];
    if let Err(e) = write() {
        // a half-written file (full disk, no permission) never stays behind
        crate::export::drop_temps(&pairs);
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        return Err(format!("「{name}」寫不出來：{e}（這次沒有改動任何檔案）"));
    }
    crate::export::swap_in(&pairs, "Word")?;
    Ok(warns)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> CoverEntry {
        CoverEntry { id: id.into(), period: (115, 9), has_sales: true, ..Default::default() }
    }

    #[test]
    fn three_to_a_page_and_valid_zip() {
        let dir = std::env::temp_dir().join(format!("eid-docx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut cl = Clients::default();
        cl.list.push(Client { id: "99990002".into(), short: "範例<甲>&".into(), code: "12".into(), note: "自繳".into(), ..Default::default() });
        for n in [1usize, 3, 4, 7] {
            let list: Vec<CoverEntry> = (0..n).map(|i| entry(if i == 0 { "99990002" } else { "99990010" })).collect();
            let p = dir.join(format!("{n}.docx"));
            write_covers(&p, &list, &cl).unwrap();
            let mut z = zip::ZipArchive::new(std::fs::File::open(&p).unwrap()).unwrap();
            let mut doc = String::new();
            std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut doc).unwrap();
            assert_eq!(doc.matches("w:type=\"page\"").count(), n.div_ceil(3) - 1, "{n} clients");
            assert_eq!(doc.matches("統一發票證明單").count(), n);
            assert!(doc.contains("範例&lt;甲&gt;&amp;") && doc.contains("#12") && doc.contains("自繳"));
            assert!(!doc.contains("申報"));
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn zero_and_exempt_rows_only_when_there_are_any() {
        use crate::cover::Sums;
        let dir = std::env::temp_dir().join(format!("eid-docx-parts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let read = |p: &Path| {
            let mut z = zip::ZipArchive::new(std::fs::File::open(p).unwrap()).unwrap();
            let mut doc = String::new();
            std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut doc).unwrap();
            doc
        };
        let plain = CoverEntry { has_purchase: true, sales: Sums { count: 3, untaxed: 1000, tax: 50, total: 1050, ..Default::default() }, ..entry("99990002") };
        let p = dir.join("plain.docx");
        write_covers(&p, std::slice::from_ref(&plain), &Clients::default()).unwrap();
        let d = read(&p);
        assert!(d.contains(">銷項<") && !d.contains("零稅率") && !d.contains("免稅"));
        let mut both = plain;
        both.sales.zero_count = 1;
        both.sales.zero = 9000;
        both.sales.exempt_count = 2;
        both.sales.exempt = 476;
        both.in_no.exempt_count = 1;
        both.in_no.exempt = 300;
        let p = dir.join("both.docx");
        write_covers(&p, &[both], &Clients::default()).unwrap();
        let d = read(&p);
        for t in ["銷項應稅", "銷項零稅率", "9,000", "銷項免稅", "476", "進項免稅", ">300<"] {
            assert!(d.contains(t), "{t}");
        }
        assert!(!d.contains("進項零稅率"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn covers_saved_before_v090_still_load() {
        // a v0.8.0 entry: Sums without the 零稅率 / 免稅 fields
        let old = r#"{"list":[{"id":"99990002","period":[115,9],"has_sales":true,"sales":{"count":3,"untaxed":1000,"tax":50,"total":1050},"in_yes":{"count":1,"untaxed":10,"tax":0,"total":10}}]}"#;
        let c: crate::cover::Covers = serde_json::from_str(old).unwrap();
        assert_eq!((c.list[0].sales.count, c.list[0].sales.untaxed, c.list[0].sales.zero_count, c.list[0].sales.exempt), (3, 1000, 0, 0));
    }

    #[test]
    fn characters_xml_cannot_hold_are_dropped() {
        assert_eq!(esc("a\u{1}b\u{FFFE}c\u{FFFF}d\te<&>"), "abcd\te&lt;&amp;&gt;");
    }

    #[test]
    fn period_label_can_be_changed() {
        let mut e = entry("99990002");
        assert_eq!(period_text(&e), ("115".into(), "9-10".into()));
        e.label_year = "116".into();
        e.label_months = "1-2".into();
        assert_eq!(period_text(&e), ("116".into(), "1-2".into()));
    }
}
