//! 全台統編資料庫：統一編號 → 營業人名稱 + 行業代號/名稱 (最多 4 個).
//!
//! Built from the 財政部「全國營業(稅籍)登記資料集」CSV (or its zip), which the user
//! downloads on a connected PC and imports once. Kept as a compressed index file next
//! to the exe, so lookups work offline.

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;

const MAGIC: &[u8; 6] = b"EIDB01";

#[derive(Clone, Copy, Debug)]
struct Rec {
    id: u32,
    name_off: u32,
    name_len: u32,
    ind: [u32; 4], // 0 = none
}

#[derive(Default)]
pub struct BizDb {
    recs: Vec<Rec>, // sorted by id
    names: String,
    pub industries: HashMap<u32, String>,
    pub source: String, // file name + import date
}

pub struct Entry<'a> {
    pub id: String,
    pub name: &'a str,
    pub industries: Vec<(String, &'a str)>, // (6-digit code, name)
}

impl BizDb {
    pub fn len(&self) -> usize {
        self.recs.len()
    }
    pub fn is_empty(&self) -> bool {
        self.recs.is_empty()
    }

    fn entry(&self, r: &Rec) -> Entry<'_> {
        let name = &self.names[r.name_off as usize..(r.name_off + r.name_len) as usize];
        let industries = r
            .ind
            .iter()
            .filter(|c| **c != 0)
            .map(|c| (format!("{c:06}"), self.industries.get(c).map(|s| s.as_str()).unwrap_or("")))
            .collect();
        Entry { id: format!("{:08}", r.id), name, industries }
    }

    pub fn get(&self, id: &str) -> Option<Entry<'_>> {
        let n: u32 = id.trim().parse().ok()?;
        let i = self.recs.binary_search_by_key(&n, |r| r.id).ok()?;
        Some(self.entry(&self.recs[i]))
    }

    /// Search by 統編 prefix or name substring.
    pub fn search(&self, q: &str, limit: usize) -> Vec<Entry<'_>> {
        let q = q.trim();
        if q.is_empty() {
            return Vec::new();
        }
        if q.bytes().all(|b| b.is_ascii_digit()) {
            if q.len() == 8 {
                return self.get(q).into_iter().collect();
            }
            return self.recs.iter().filter(|r| format!("{:08}", r.id).starts_with(q)).take(limit).map(|r| self.entry(r)).collect();
        }
        let mut out = Vec::new();
        for r in &self.recs {
            let name = &self.names[r.name_off as usize..(r.name_off + r.name_len) as usize];
            if name.contains(q) {
                out.push(self.entry(r));
                if out.len() >= limit {
                    break;
                }
            }
        }
        out
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("tmp");
        {
            let f = std::fs::File::create(&tmp)?;
            let mut w = std::io::BufWriter::new(f);
            w.write_all(MAGIC)?;
            let mut e = DeflateEncoder::new(w, Compression::new(6));
            put_str(&mut e, &self.source)?;
            e.write_all(&(self.industries.len() as u32).to_le_bytes())?;
            let mut inds: Vec<_> = self.industries.iter().collect();
            inds.sort();
            for (c, n) in inds {
                e.write_all(&c.to_le_bytes())?;
                put_str(&mut e, n)?;
            }
            e.write_all(&(self.recs.len() as u32).to_le_bytes())?;
            for r in &self.recs {
                e.write_all(&r.id.to_le_bytes())?;
                let name = &self.names[r.name_off as usize..(r.name_off + r.name_len) as usize];
                put_str(&mut e, name)?;
                let k = r.ind.iter().filter(|c| **c != 0).count() as u8;
                e.write_all(&[k])?;
                for c in r.ind.iter().filter(|c| **c != 0) {
                    e.write_all(&c.to_le_bytes())?;
                }
            }
            e.finish()?.flush()?;
        }
        std::fs::rename(&tmp, path)
    }

    pub fn load(path: &Path) -> Result<BizDb, String> {
        let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let mut r = BufReader::new(f);
        let mut m = [0u8; 6];
        r.read_exact(&mut m).map_err(|e| e.to_string())?;
        if &m != MAGIC {
            return Err("統編資料庫檔格式不對".into());
        }
        let mut d = BufReader::new(DeflateDecoder::new(r));
        let bad = |e: std::io::Error| format!("統編資料庫檔壞了：{e}");
        let source = get_str(&mut d).map_err(bad)?;
        let n_ind = get_u32(&mut d).map_err(bad)?;
        let mut industries = HashMap::new();
        for _ in 0..n_ind {
            let c = get_u32(&mut d).map_err(bad)?;
            industries.insert(c, get_str(&mut d).map_err(bad)?);
        }
        let n = get_u32(&mut d).map_err(bad)? as usize;
        // the count comes from the file: don't trust it for allocation (Taiwan has under 2 million)
        let mut recs = Vec::with_capacity(n.min(4_000_000));
        let mut names = String::with_capacity(n.min(4_000_000) * 30);
        for _ in 0..n {
            let id = get_u32(&mut d).map_err(bad)?;
            let name = get_str(&mut d).map_err(bad)?;
            let mut k = [0u8; 1];
            d.read_exact(&mut k).map_err(bad)?;
            if k[0] > 4 {
                return Err("統編資料庫檔壞了：行業數不對".into());
            }
            let mut ind = [0u32; 4];
            for j in 0..k[0] as usize {
                ind[j] = get_u32(&mut d).map_err(bad)?;
            }
            let off = names.len() as u32;
            names.push_str(&name);
            recs.push(Rec { id, name_off: off, name_len: name.len() as u32, ind });
        }
        Ok(BizDb { recs, names, industries, source })
    }

    /// Builds the index from the 財政部 CSV (UTF-8 or Big5) or a zip holding it.
    pub fn import(path: &Path, mut progress: impl FnMut(usize)) -> Result<BizDb, String> {
        let file_name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let is_zip = file_name.to_lowercase().ends_with(".zip");
        let f = std::fs::File::open(path).map_err(|e| format!("打不開：{e}"))?;
        let mut db = if is_zip {
            let mut z = zip::ZipArchive::new(f).map_err(|e| format!("壓縮檔打不開：{e}"))?;
            let idx = (0..z.len())
                .find(|&i| z.by_index(i).map(|e| e.name().is_ok_and(|n| n.to_lowercase().ends_with(".csv"))).unwrap_or(false))
                .ok_or("壓縮檔裡沒有 CSV")?;
            let entry = z.by_index(idx).map_err(|e| e.to_string())?;
            from_reader(BufReader::with_capacity(1 << 20, entry), &mut progress)?
        } else {
            from_reader(BufReader::with_capacity(1 << 20, f), &mut progress)?
        };
        let today = jiff::ZonedDateTime::now().date().to_string();
        db.source = format!("{file_name}（{today} 匯入）");
        Ok(db)
    }
}

fn put_str(w: &mut impl Write, s: &str) -> std::io::Result<()> {
    let b = s.as_bytes();
    let n = b.len().min(u16::MAX as usize);
    w.write_all(&(n as u16).to_le_bytes())?;
    w.write_all(&b[..n])
}
fn get_u32(r: &mut impl Read) -> std::io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}
fn get_str(r: &mut impl Read) -> std::io::Result<String> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b)?;
    let mut v = vec![0u8; u16::from_le_bytes(b) as usize];
    r.read_exact(&mut v)?;
    Ok(String::from_utf8_lossy(&v).into_owned())
}

fn from_reader<R: Read>(mut r: BufReader<R>, progress: &mut impl FnMut(usize)) -> Result<BizDb, String> {
    // Peek to tell UTF-8 from Big5.
    let head = r.fill_buf().map_err(|e| e.to_string())?.to_vec();
    let cut = head.len().min(60_000);
    let utf8 = match std::str::from_utf8(&head[..cut]) {
        Ok(_) => true,
        Err(e) => e.valid_up_to() + 4 >= cut, // a character split at the end of the peek
    };
    if utf8 {
        parse_csv(r, progress)
    } else {
        let mut all = Vec::new();
        r.read_to_end(&mut all).map_err(|e| e.to_string())?;
        let text = encoding_rs::BIG5.decode(&all).0.into_owned();
        drop(all);
        parse_csv(std::io::Cursor::new(text.into_bytes()), progress)
    }
}

fn clean(s: &[u8]) -> String {
    let t = String::from_utf8_lossy(s);
    t.trim_start_matches('\u{feff}').trim().to_string()
}

fn parse_csv<R: Read>(r: R, progress: &mut impl FnMut(usize)) -> Result<BizDb, String> {
    let mut rd = csv::ReaderBuilder::new().has_headers(false).flexible(true).from_reader(r);
    let mut rec = csv::ByteRecord::new();
    // find the header row (the file may open with a title line)
    let mut cols: Option<(usize, usize, Vec<(usize, Option<usize>)>)> = None;
    for _ in 0..20 {
        if !rd.read_byte_record(&mut rec).map_err(|e| e.to_string())? {
            break;
        }
        let h: Vec<String> = rec.iter().map(clean).collect();
        let id = h.iter().position(|c| c == "統一編號");
        let name = h.iter().position(|c| c == "營業人名稱");
        if let (Some(id), Some(name)) = (id, name) {
            let mut ind = Vec::new();
            for (i, c) in h.iter().enumerate() {
                if c.starts_with("行業代號") {
                    let nm = h.get(i + 1).filter(|n| n.starts_with("名稱") || n.starts_with("行業名稱")).map(|_| i + 1);
                    ind.push((i, nm));
                }
            }
            cols = Some((id, name, ind));
            break;
        }
    }
    let (ci, cn, cind) = cols.ok_or("找不到「統一編號」「營業人名稱」欄，這不是全國營業(稅籍)登記資料集的 CSV")?;
    let mut map: HashMap<u32, (String, [u32; 4])> = HashMap::with_capacity(1_800_000);
    let mut industries: HashMap<u32, String> = HashMap::new();
    let mut n = 0usize;
    while rd.read_byte_record(&mut rec).map_err(|e| e.to_string())? {
        n += 1;
        if n % 50_000 == 0 {
            progress(n);
        }
        let Some(id) = rec.get(ci).map(clean) else { continue };
        if !crate::tin::is_8_digits(&id) {
            continue;
        }
        let id: u32 = id.parse().unwrap();
        let name = rec.get(cn).map(clean).unwrap_or_default();
        let mut ind = [0u32; 4];
        let mut k = 0;
        for (c, nm) in &cind {
            let code = rec.get(*c).map(clean).unwrap_or_default();
            if code.is_empty() || !code.bytes().all(|b| b.is_ascii_digit()) || k >= 4 {
                continue;
            }
            let Ok(code) = code.parse::<u32>() else { continue };
            if code == 0 {
                continue;
            }
            ind[k] = code;
            k += 1;
            if let Some(nm) = nm {
                let label = rec.get(*nm).map(clean).unwrap_or_default();
                if !label.is_empty() {
                    industries.entry(code).or_insert(label);
                }
            }
        }
        map.insert(id, (name, ind));
    }
    if map.is_empty() {
        return Err("CSV 裡沒有讀到任何統編".into());
    }
    let mut ids: Vec<u32> = map.keys().copied().collect();
    ids.sort_unstable();
    let mut recs = Vec::with_capacity(ids.len());
    let mut names = String::new();
    for id in ids {
        let (name, ind) = map.remove(&id).unwrap();
        let off = names.len() as u32;
        names.push_str(&name);
        recs.push(Rec { id, name_off: off, name_len: name.len() as u32, ind });
    }
    Ok(BizDb { recs, names, industries, source: String::new() })
}

#[cfg(test)]
mod tests {
    #[test]
    fn crafted_file_does_not_blow_up() {
        use std::io::Write;
        // header says 4 billion records but the stream ends at once
        let mut body = Vec::new();
        body.extend_from_slice(&0u16.to_le_bytes()); // source ""
        body.extend_from_slice(&0u32.to_le_bytes()); // no industries
        body.extend_from_slice(&u32::MAX.to_le_bytes());
        let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(&body).unwrap();
        let mut f = MAGIC.to_vec();
        f.extend(e.finish().unwrap());
        let p = std::env::temp_dir().join("eid_crafted.bin");
        std::fs::write(&p, f).unwrap();
        assert!(super::BizDb::load(&p).is_err());
        let _ = std::fs::remove_file(&p);
    }

    use super::*;
    #[test]
    fn csv_roundtrip() {
        let dir = std::env::temp_dir().join("eid_bizdb_test");
        let _ = std::fs::create_dir_all(&dir);
        let csv = "全國營業(稅籍)登記資料集,,\n營業地址,統一編號,總機構統一編號,營業人名稱,資本額,設立日期,組織別名稱,使用統一發票,行業代號,名稱,行業代號1,名稱1,行業代號2,名稱2,行業代號3,名稱3\n\
\"台北市某路1號\",12345675,,範例餐飲有限公司,100000,1000101,有限公司,Y,561111,餐館,,,,,,\n\
台中市,04595257,,範例文具行,0,1000101,獨資,Y,464211,文具批發,474111,文具零售,,,,\n";
        let p = dir.join("t.csv");
        std::fs::write(&p, format!("\u{feff}{csv}")).unwrap();
        let db = BizDb::import(&p, |_| {}).unwrap();
        assert_eq!(db.len(), 2);
        let e = db.get("12345675").unwrap();
        assert_eq!(e.name, "範例餐飲有限公司");
        assert_eq!(e.industries[0], ("561111".to_string(), "餐館"));
        let out = dir.join("t.bin");
        db.save(&out).unwrap();
        let db2 = BizDb::load(&out).unwrap();
        assert_eq!(db2.get("04595257").unwrap().industries.len(), 2);
        assert_eq!(db2.search("文具", 10).len(), 1);
        // Big5 file
        let (b5, _, _) = encoding_rs::BIG5.encode(csv);
        let p2 = dir.join("b5.csv");
        std::fs::write(&p2, &b5).unwrap();
        let db3 = BizDb::import(&p2, |_| {}).unwrap();
        assert_eq!(db3.get("12345675").unwrap().name, "範例餐飲有限公司");
    }
}
