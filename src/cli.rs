//! Command-line mode (for testing and batch use):
//! einvoice-desk --cli [--subject 12345678] [--bizdb file] [--out dir] file.xlsx...

use crate::{bizdb::BizDb, classify, export, import, model::*, rules::Rules, sales};
use std::path::PathBuf;

pub fn run(args: &[String]) -> Result<(), String> {
    // einvoice-desk --cli --build-bizdb BGMOPEN1.zip 統編資料庫.bin
    if let Some(i) = args.iter().position(|a| a == "--build-bizdb") {
        let (src, dst) = (args.get(i + 1).ok_or("少了來源檔")?, args.get(i + 2).ok_or("少了輸出檔")?);
        let db = BizDb::import(std::path::Path::new(src), |n| eprintln!("{n}"))?;
        db.save(std::path::Path::new(dst)).map_err(|e| e.to_string())?;
        println!("{} 筆，行業 {} 種 -> {dst}", db.len(), db.industries.len());
        return Ok(());
    }
    let mut subject = String::new();
    let mut out = PathBuf::from(".");
    let mut files = Vec::new();
    let mut db: Option<BizDb> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--cli" => {}
            "--subject" => subject = it.next().cloned().unwrap_or_default(),
            "--out" => out = PathBuf::from(it.next().cloned().unwrap_or_default()),
            "--bizdb" => {
                let p = PathBuf::from(it.next().cloned().unwrap_or_default());
                db = Some(if p.extension().is_some_and(|e| e == "bin") { BizDb::load(&p)? } else { BizDb::import(&p, |_| {})? });
            }
            _ => files.push(PathBuf::from(a)),
        }
    }
    let rules = Rules::default();
    for p in files {
        let mut ds = import::read_file(&p, &subject)?;
        let subj = if subject.is_empty() { import::guess_subject(&ds) } else { subject.clone() };
        ds.kind = import::guess_kind(&ds.file_name, &subj, &ds.invoices);
        println!("== {} ({}) 主體 {subj}: {} 張, {} 筆明細", ds.file_name, ds.kind.label(), ds.invoices.len(), ds.detail.rows.len());
        for i in sales::checks(&ds) {
            println!("  檢核 {} {}", i.number, i.text);
        }
        match ds.kind {
            Kind::Sales => {
                let rep = sales::report(&ds, &subj);
                for (per, t) in &rep.periods {
                    for (lab, x) in [("一般", &t.b2b), ("B2C", &t.b2c), ("小計", &t.all)] {
                        println!("  {} {lab}: {} 張 未稅 {} 稅 {} 含稅 {}", period_label(*per), x.count, fmt_money(x.sales()), fmt_money(x.tax), fmt_money(x.total));
                    }
                }
                println!("  不計入 {}（作廢 {}）", rep.excluded, rep.voided);
                export::export_sales(&out.join(export::file_name(&ds, "申報彙總")), &ds, &rep, &subj)?;
            }
            Kind::Purchase => {
                let judges: Vec<_> = ds.invoices.iter().map(|v| classify::judge(v, &subj, db.as_ref(), &rules)).collect();
                for c in classify::Cat::ALL {
                    let n: Vec<_> = judges.iter().zip(&ds.invoices).filter(|(j, _)| j.included && j.cat == c).collect();
                    println!("  {}: {} 張 稅額 {}", c.label(), n.len(), fmt_money(n.iter().map(|(_, v)| v.tax).sum()));
                }
                if std::env::var_os("EID_VERBOSE").is_some() {
                    for (j, v) in judges.iter().zip(&ds.invoices) {
                        println!("    {} {} {} {} | {}", v.number, j.cat.label(), j.nature.label(), j.account, j.reason);
                    }
                }
                let finals: Vec<export::Final> = judges.iter().map(|j| export::Final { judge: j, cat: j.cat, nature: j.nature, moved: false, note: String::new() }).collect();
                export::export_purchases(&out.join(export::file_name(&ds, "扣抵判斷")), &ds, &finals, &subj, None)?;
            }
        }
    }
    Ok(())
}
