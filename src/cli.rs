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
    // einvoice-desk --cli --docx covers.json clients.json out.docx  (writes the 證明單 from saved lists)
    if let Some(i) = args.iter().position(|a| a == "--docx") {
        let arg = |k: usize| args.get(i + k).ok_or("用法：--docx covers.json clients.json out.docx");
        let covers: crate::cover::Covers = serde_json::from_str(&std::fs::read_to_string(arg(1)?).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let mut clients: crate::cover::Clients = serde_json::from_str(&std::fs::read_to_string(arg(2)?).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        clients.migrate_tags();
        for w in crate::docx::write_covers(std::path::Path::new(arg(3)?), &covers.list, &clients)? {
            println!("注意：{w}");
        }
        println!("{} 家 -> {}", covers.list.len(), arg(3)?);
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
    let (memory, mw) = crate::memory::Memory::load();
    if let Some(w) = mw {
        println!("注意：{w}");
    }
    if !memory.is_empty() {
        println!("記住的品名 {} 個（{}）", memory.list.len(), crate::config::data_dir().join(crate::memory::FILE).display());
    }
    let mut parts = Vec::new();
    for p in files {
        let ds = import::read_file(&p, &subject)?;
        let subj = if subject.is_empty() { import::guess_subject(&ds) } else { subject.clone() };
        // a file holding both 進項 and 銷項 is split by the subject (its dominant 統編)
        let mixed_subj = if subject.is_empty() { import::subject_of(&ds) } else { subject.clone() };
        let split = import::split_mixed(ds, &mixed_subj);
        if split.len() > 1 {
            parts.extend(split.into_iter().map(|d| (d, mixed_subj.clone(), true)));
        } else {
            parts.extend(split.into_iter().map(|d| (d, subj.clone(), false)));
        }
    }
    // what the cover needs, per subject: (銷項 dataset + report, 進項 dataset + final classes)
    let mut covers: std::collections::BTreeMap<String, (Option<(Dataset, sales::SalesReport)>, Option<(Dataset, Vec<Option<classify::Cat>>)>)> = Default::default();
    for (mut ds, subj, was_split) in parts {
        if !was_split {
            ds.kind = import::guess_kind(&ds.file_name, &subj, &ds.invoices);
        }
        println!("== {} ({}) 主體 {subj}: {} 張, {} 筆明細", ds.file_name, ds.kind.label(), ds.invoices.len(), ds.detail.rows.len());
        for i in sales::checks(&ds) {
            println!("  檢核 {} {}", i.number, i.text);
        }
        match ds.kind {
            Kind::Sales => {
                let rep = sales::report(&ds, &subj);
                for (per, t) in &rep.periods {
                    for (lab, x) in [("一般", &t.b2b), ("B2C", &t.b2c), ("小計", &t.all)] {
                        println!(
                            "  {} {lab}: {} 張 應稅未稅 {} 稅 {} 應稅含稅 {} 零稅率 {} 張 {} 免稅 {} 張 {} 全部合計 {}",
                            period_label(*per),
                            x.count,
                            fmt_money(x.untaxed),
                            fmt_money(x.tax),
                            fmt_money(x.total),
                            x.zero_count,
                            fmt_money(x.zero_rated),
                            x.exempt_count,
                            fmt_money(x.exempt),
                            fmt_money(x.grand())
                        );
                    }
                }
                println!("  不計入 {}（作廢 {}）", rep.excluded, rep.voided);
                export::write_all(&[out.join(export::file_name(&ds, "申報彙總"))], "Excel", |_, tmp| export::export_sales(tmp, &ds, &rep, &subj))?;
                covers.entry(subj.clone()).or_default().0 = Some((ds, rep));
            }
            Kind::Purchase => {
                let judges: Vec<_> = ds.invoices.iter().map(|v| classify::judge_with(v, &subj, db.as_ref(), &rules, Some(&memory))).collect();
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
                // the combined file plus the three the window writes (可扣 / 不可扣 / 人工判斷), all or none
                let what: Vec<Option<classify::Cat>> = std::iter::once(None).chain(classify::Cat::ALL.into_iter().map(Some)).collect();
                let targets: Vec<PathBuf> = what.iter().map(|w| out.join(export::file_name(&ds, w.map_or("扣抵判斷", |c| c.label())))).collect();
                export::write_all(&targets, "Excel", |k, tmp| export::export_purchases(tmp, &ds, &finals, &subj, what[k]))?;
                let cats = judges.iter().map(|j| j.included.then_some(j.cat)).collect();
                covers.entry(subj.clone()).or_default().1 = Some((ds, cats));
            }
        }
    }
    for (subj, (s, p)) in &covers {
        let e = crate::cover::build_entry(subj, s.as_ref().map(|(d, r)| (d, r)), p.as_ref().map(|(d, c)| (d, c.as_slice())));
        if let Some(e) = e {
            let f = |x: &crate::cover::Sums| {
                let mut s = format!("{} 張 未稅 {} 稅 {} 含稅 {}", x.count, fmt_money(x.untaxed), fmt_money(x.tax), fmt_money(x.total));
                if x.zero_count > 0 {
                    s.push_str(&format!(" 零稅率 {} 張 {}", x.zero_count, fmt_money(x.zero)));
                }
                if x.exempt_count > 0 {
                    s.push_str(&format!(" 免稅 {} 張 {}", x.exempt_count, fmt_money(x.exempt)));
                }
                s
            };
            println!("== 封面 {subj} {}", period_label(e.period));
            if e.has_sales {
                println!("  銷項 {}（作廢 {}）", f(&e.sales), e.sales_voided);
                println!("  使用 {}", e.used.iter().map(|r| r.text()).collect::<Vec<_>>().join("、"));
                println!("  空白 {}", e.blank.iter().map(|r| r.text()).collect::<Vec<_>>().join("、"));
            }
            if e.has_purchase {
                println!("  進項可扣 {}", f(&e.in_yes));
                println!("  進項不可扣 {}", f(&e.in_no));
                println!("  人工 {} 張", e.in_manual);
            }
        }
    }
    Ok(())
}
