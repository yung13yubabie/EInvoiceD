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
use std::sync::Mutex;

const MAGIC: &[u8; 6] = b"EIDB01";

/// Records per compressed block. One block is about 100 KB unpacked and takes well under a
/// millisecond to unpack, so a lookup stays instant while the whole set stays packed in memory.
const BLOCK: usize = 4096;

/// One record as stored in a block.
#[derive(Clone, Debug)]
struct Rec {
    name: String,
    ind: [u32; 4], // 0 = none
}

/// The 1.7 million records: the sorted 統編 list stays unpacked for lookups; names and 行業 are
/// kept in deflate-packed blocks of [`BLOCK`] records (about 20 MB instead of about 80 MB).
#[derive(Default)]
pub struct BizDb {
    ids: Vec<u32>, // sorted
    blocks: Vec<Vec<u8>>,
    pub industries: HashMap<u32, String>,
    pub source: String,
    /// records already looked up; an import looks up the same few hundred sellers again and again
    memo: Mutex<HashMap<u32, Rec>>,
}

pub struct Entry<'a> {
    pub id: String,
    pub name: String,
    pub industries: Vec<(String, &'a str)>, // (6-digit code, name)
}

/// Packs records (already in 統編 order) into blocks.
#[derive(Default)]
struct Builder {
    ids: Vec<u32>,
    blocks: Vec<Vec<u8>>,
    raw: Vec<u8>,
}

impl Builder {
    fn push(&mut self, id: u32, name: &str, ind: [u32; 4]) {
        self.ids.push(id);
        let _ = put_str(&mut self.raw, name);
        let k = ind.iter().filter(|c| **c != 0).count() as u8;
        self.raw.push(k);
        for c in ind.iter().filter(|c| **c != 0) {
            self.raw.extend_from_slice(&c.to_le_bytes());
        }
        if self.ids.len().is_multiple_of(BLOCK) {
            self.seal();
        }
    }
    fn seal(&mut self) {
        if self.raw.is_empty() {
            return;
        }
        let mut e = DeflateEncoder::new(Vec::new(), Compression::new(6));
        let _ = e.write_all(&self.raw);
        self.blocks.push(e.finish().unwrap_or_default());
        self.raw.clear();
    }
    fn finish(mut self, industries: HashMap<u32, String>, source: String) -> BizDb {
        self.seal();
        self.ids.shrink_to_fit();
        BizDb { ids: self.ids, blocks: self.blocks, industries, source, memo: Mutex::new(HashMap::new()) }
    }
}

impl BizDb {
    pub fn len(&self) -> usize {
        self.ids.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Unpacks block `b`. Blocks are built here, so a bad one only means a damaged file: it reads as empty.
    fn block(&self, b: usize) -> Vec<Rec> {
        let Some(packed) = self.blocks.get(b) else { return Vec::new() };
        let mut d = DeflateDecoder::new(&packed[..]);
        let n = (self.ids.len() - b * BLOCK).min(BLOCK);
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let Ok(name) = get_str(&mut d) else { break };
            let mut k = [0u8; 1];
            if d.read_exact(&mut k).is_err() || k[0] > 4 {
                break;
            }
            let mut ind = [0u32; 4];
            for slot in ind.iter_mut().take(k[0] as usize) {
                *slot = get_u32(&mut d).unwrap_or(0);
            }
            out.push(Rec { name, ind });
        }
        out
    }

    fn entry(&self, id: u32, r: &Rec) -> Entry<'_> {
        let industries = r.ind.iter().filter(|c| **c != 0).map(|c| (format!("{c:06}"), self.industries.get(c).map(|s| s.as_str()).unwrap_or(""))).collect();
        Entry { id: format!("{id:08}"), name: r.name.clone(), industries }
    }

    fn rec_at(&self, i: usize) -> Option<Rec> {
        let id = *self.ids.get(i)?;
        if let Some(r) = self.memo.lock().ok().and_then(|m| m.get(&id).cloned()) {
            return Some(r);
        }
        let r = self.block(i / BLOCK).into_iter().nth(i % BLOCK)?;
        if let Ok(mut m) = self.memo.lock() {
            m.insert(id, r.clone());
        }
        Some(r)
    }

    pub fn get(&self, id: &str) -> Option<Entry<'_>> {
        let n: u32 = id.trim().parse().ok()?;
        let i = self.ids.binary_search(&n).ok()?;
        let r = self.rec_at(i)?;
        Some(self.entry(n, &r))
    }

    /// Search by 統編 prefix or name substring.
    pub fn search(&self, q: &str, limit: usize) -> Vec<Entry<'_>> {
        let q = q.trim();
        if q.is_empty() {
            return Vec::new();
        }
        if q.bytes().all(|b| b.is_ascii_digit()) {
            if q.len() >= 8 {
                return self.get(q).into_iter().collect();
            }
            // the 統編 that start with these digits are one run of the sorted list
            let scale = 10u64.pow(8 - q.len() as u32);
            let lo = q.parse::<u64>().unwrap_or(0) * scale;
            let from = self.ids.partition_point(|&x| (x as u64) < lo);
            let to = self.ids.partition_point(|&x| (x as u64) < lo + scale);
            return (from..to).take(limit).filter_map(|i| self.rec_at(i).map(|r| self.entry(self.ids[i], &r))).collect();
        }
        let mut out = Vec::new();
        for b in 0..self.blocks.len() {
            for (k, r) in self.block(b).into_iter().enumerate() {
                if r.name.contains(q) {
                    out.push(self.entry(self.ids[b * BLOCK + k], &r));
                    if out.len() >= limit {
                        return out;
                    }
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
            e.write_all(&(self.ids.len() as u32).to_le_bytes())?;
            for b in 0..self.blocks.len() {
                for (k, r) in self.block(b).iter().enumerate() {
                    e.write_all(&self.ids[b * BLOCK + k].to_le_bytes())?;
                    put_str(&mut e, &r.name)?;
                    let n = r.ind.iter().filter(|c| **c != 0).count() as u8;
                    e.write_all(&[n])?;
                    for c in r.ind.iter().filter(|c| **c != 0) {
                        e.write_all(&c.to_le_bytes())?;
                    }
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
        let mut out = Builder::default();
        let mut last: Option<u32> = None;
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
            // lookups need 統編 order; this program always writes it so
            if last.is_some_and(|l| l >= id) {
                return Err("統編資料庫檔壞了：順序不對".into());
            }
            last = Some(id);
            out.push(id, &name, ind);
        }
        Ok(out.finish(industries, source))
    }

    /// Builds the index from the 財政部 CSV (UTF-8 or Big5) or a zip holding it.
    pub fn import(path: &Path, mut progress: impl FnMut(usize)) -> Result<BizDb, String> {
        let file_name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let is_zip = file_name.to_lowercase().ends_with(".zip");
        let f = std::fs::File::open(path).map_err(|e| format!("打不開：{e}"))?;
        let mut db = if is_zip {
            let mut z = zip::ZipArchive::new(f).map_err(|e| format!("壓縮檔打不開：{e}"))?;
            let idx = (0..z.len()).find(|&i| z.by_index(i).map(|e| e.name().is_ok_and(|n| n.to_lowercase().ends_with(".csv"))).unwrap_or(false)).ok_or("壓縮檔裡沒有 CSV")?;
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
        if n.is_multiple_of(50_000) {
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
    let mut out = Builder::default();
    for id in ids {
        if let Some((name, ind)) = map.remove(&id) {
            out.push(id, &name, ind);
        }
    }
    Ok(out.finish(industries, String::new()))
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

    #[test]
    fn blocks_hold_many_records_and_save_the_same_file() {
        // 10,000 made-up 統編 span three blocks
        let mut b = Builder::default();
        for k in 0..10_000u32 {
            b.push(10_000_000 + k * 7, &format!("範例公司{k}"), [561111, if k % 3 == 0 { 474111 } else { 0 }, 0, 0]);
        }
        let mut ind = HashMap::new();
        ind.insert(561111, "餐館".to_string());
        let db = b.finish(ind, "測試".into());
        assert_eq!(db.len(), 10_000);
        let e = db.get("10069993").unwrap(); // k = 9999
        assert_eq!(e.name, "範例公司9999");
        assert_eq!(e.industries[0], ("561111".to_string(), "餐館"));
        assert!(db.get("10000001").is_none());
        assert_eq!(db.search("範例公司4096", 5).len(), 1);
        assert_eq!(db.search("100000", 50).len(), 15); // 10000000..10000099 step 7
        let dir = std::env::temp_dir().join("eid_bizdb_blocks");
        let _ = std::fs::create_dir_all(&dir);
        let (p1, p2) = (dir.join("a.bin"), dir.join("b.bin"));
        db.save(&p1).unwrap();
        let back = BizDb::load(&p1).unwrap();
        back.save(&p2).unwrap();
        assert_eq!(std::fs::read(&p1).unwrap(), std::fs::read(&p2).unwrap());
        assert_eq!(back.get("10034965").map(|e| e.name), Some("範例公司4995".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EID_BIZDB_CHECK=path: a real database file loads and saves back to the very same bytes.
    #[test]
    #[ignore]
    fn real_file_round_trip() {
        let Ok(p) = std::env::var("EID_BIZDB_CHECK") else { return };
        let t = std::time::Instant::now();
        let db = BizDb::load(Path::new(&p)).unwrap();
        let load_ms = t.elapsed().as_millis();
        let out = std::env::temp_dir().join("eid_bizdb_real.bin");
        db.save(&out).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), std::fs::read(&out).unwrap());
        let packed: usize = db.blocks.iter().map(|b| b.len()).sum::<usize>() + db.ids.len() * 4;
        let t = std::time::Instant::now();
        let hits = db.search("保全", 200).len();
        eprintln!("REAL {} records, load {load_ms} ms, packed {} MB, name search {} ms ({hits} hits)", db.len(), packed / 1_000_000, t.elapsed().as_millis());
        let _ = std::fs::remove_file(&out);
    }
}
