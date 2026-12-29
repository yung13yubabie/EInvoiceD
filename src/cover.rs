//! 客戶設定 and the 封面清單 (one entry per client and 申報期) behind the Word cover.
//! Both live as JSON in the data folder, next to the other settings.

use crate::classify::Cat;
use crate::config;
use crate::model::*;
use crate::sales::SalesReport;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// One client as Baylor sets it up: what goes on the cover besides the numbers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Client {
    pub id: String,    // 統一編號
    pub short: String, // 簡稱
    pub code: String,  // 代號（客戶編號）
    pub name: String,  // 營業人名稱 as the invoices show it
    /// v0.5.0 kept 自繳、403直扣法 … here; they now belong in 備註 (moved on load)
    #[serde(skip_serializing)]
    pub tags: Vec<String>,
    pub note: String, // 備註, e.g. 自繳、403直扣法
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Clients {
    pub list: Vec<Client>,
}

/// Every data file carries its format number. Files from v0.9.0 and before have none (= 0) and
/// read as they are; v0.9.0 reads the new files too, since it skips fields it doesn't know.
/// Raise this only when a field changes its meaning, and teach `load_json` to convert.
pub(crate) const FORMAT_VERSION: u64 = 1;
const FORMAT_KEY: &str = "format_version";

fn json_path(name: &str) -> PathBuf {
    config::data_dir().join(name)
}

/// Files that were there but couldn't be read or set aside this run: saving them is refused,
/// so an empty list never overwrites what he has on disk.
static NO_SAVE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn block_saving(name: &str) {
    if let Ok(mut v) = NO_SAVE.lock()
        && !v.iter().any(|x| x == name)
    {
        v.push(name.to_string());
    }
}

/// Reads a list. A file that can't be read as JSON is renamed to `….壞檔-<time>.json`, never
/// overwritten, so a damaged file can't silently wipe the list on the next save. A file that
/// can't be read at all (locked, no permission) or can't be renamed is left alone, and saving
/// it is refused for the rest of this run.
pub(crate) fn load_json<T: Default + for<'a> Deserialize<'a>>(name: &str) -> (T, Option<String>) {
    let p = json_path(name);
    let bytes = match std::fs::read(&p) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (T::default(), None),
        Err(e) => {
            block_saving(name);
            return (T::default(), Some(format!("{name} 讀不到（{e}），這次先不用它，也不會存檔蓋掉它")));
        }
    };
    let parsed = std::str::from_utf8(&bytes).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<serde_json::Value>(t).map_err(|e| e.to_string()));
    let version = parsed.as_ref().ok().and_then(|v| v.get(FORMAT_KEY)).and_then(|v| v.as_u64()).unwrap_or(0);
    let parsed = parsed.and_then(|v| serde_json::from_value::<T>(v).map_err(|e| e.to_string()));
    match parsed {
        Ok(v) if version > FORMAT_VERSION => {
            // written by a newer version: read what this one knows, but never save over it
            block_saving(name);
            (v, Some(format!("{name} 是新版程式存的，這次只讀不存，免得蓋掉新版的內容")))
        }
        Ok(v) => {
            if version < FORMAT_VERSION {
                // the first time this version opens an older file, a copy of it is kept as it was
                let stem = name.trim_end_matches(".json");
                let keep = p.with_file_name(format!("{stem}.v{version}備份.json"));
                if !keep.exists()
                    && let Err(e) = std::fs::copy(&p, &keep)
                {
                    return (v, Some(format!("{name} 讀得進來，但留舊版備份失敗（{e}）；原檔還在，存檔時會改成新格式")));
                }
            }
            (v, None)
        }
        // a newer version's file this one can't follow: never rename it and never save over it
        Err(e) if version > FORMAT_VERSION => {
            block_saving(name);
            (T::default(), Some(format!("{name} 是新版程式存的，這一版讀不懂（{e}），這次先不用它，也不會存檔蓋掉它")))
        }
        Err(e) => {
            let stamp = jiff::ZonedDateTime::now().strftime("%Y%m%d-%H%M%S").to_string();
            let stem = name.trim_end_matches(".json");
            // never land on an earlier kept-aside file
            let mut bad = p.with_file_name(format!("{stem}.壞檔-{stamp}.json"));
            let mut k = 2;
            while bad.exists() {
                bad = p.with_file_name(format!("{stem}.壞檔-{stamp}-{k}.json"));
                k += 1;
            }
            if std::fs::rename(&p, &bad).is_ok() {
                (T::default(), Some(format!("{name} 讀不出來（{e}），原檔改名留在 {}", bad.display())))
            } else {
                block_saving(name);
                (T::default(), Some(format!("{name} 讀不出來（{e}），這次先不用它，也不會存檔蓋掉它")))
            }
        }
    }
}

/// Writes through a temporary file so a crash mid-write can't leave half a file.
pub(crate) fn save_json<T: Serialize>(name: &str, v: &T) -> Result<(), String> {
    if NO_SAVE.lock().is_ok_and(|x| x.iter().any(|n| n == name)) {
        return Err(format!("{name} 開啟時讀不到，這次不存，免得蓋掉原檔"));
    }
    let mut val = serde_json::to_value(v).map_err(|e| e.to_string())?;
    if let Some(o) = val.as_object_mut() {
        o.insert(FORMAT_KEY.into(), FORMAT_VERSION.into());
    }
    let s = serde_json::to_string_pretty(&val).map_err(|e| e.to_string())?;
    let p = json_path(name);
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, s).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
}

impl Clients {
    pub fn load() -> (Clients, Option<String>) {
        let (mut c, err): (Clients, _) = load_json("clients.json");
        if c.migrate_tags() {
            let _ = c.save();
        }
        (c, err)
    }
    /// Moves v0.5.0 標註 into 備註, in front of what is already there, so nothing typed is lost.
    pub fn migrate_tags(&mut self) -> bool {
        let mut changed = false;
        for c in &mut self.list {
            if c.tags.is_empty() {
                continue;
            }
            let t = c.tags.join("、");
            c.note = if c.note.trim().is_empty() { t } else { format!("{t}；{}", c.note.trim()) };
            c.tags.clear();
            changed = true;
        }
        changed
    }
    pub fn save(&self) -> Result<(), String> {
        save_json("clients.json", self)
    }
    pub fn get(&self, id: &str) -> Option<&Client> {
        self.list.iter().find(|c| c.id == id.trim())
    }
    /// Adds a client the uploaded data shows but the list doesn't have yet, filled from the data.
    /// Returns true when one was added. An existing client is never changed.
    pub fn ensure(&mut self, id: &str, name: &str) -> bool {
        let id = id.trim();
        if id.is_empty() || self.get(id).is_some() {
            return false;
        }
        self.list.push(Client { id: id.into(), short: suggest_short(name), name: name.trim().into(), ..Default::default() });
        true
    }
}

/// 簡稱 suggestion: the name without the company-form words at its end.
pub fn suggest_short(name: &str) -> String {
    let mut s = name.trim().to_string();
    for suf in ["股份有限公司", "有限公司", "無限公司", "公司"] {
        if let Some(x) = s.strip_suffix(suf) {
            s = x.trim().to_string();
            break;
        }
    }
    s
}

/// The subject's own name, as the invoices show it: seller name on 銷項, buyer name on 進項
/// (on 進項 the platform often puts just the 統編 there, which isn't a name).
pub fn name_in_data(id: &str, sales: Option<&Dataset>, purchase: Option<&Dataset>) -> String {
    let real = |s: &str| !s.trim().is_empty() && !s.trim().chars().all(|c| c.is_ascii_digit());
    let from_sales = sales.and_then(|d| d.invoices.iter().find(|v| v.seller_id.trim() == id && real(&v.seller_name)).map(|v| v.seller_name.trim().to_string()));
    from_sales.or_else(|| purchase.and_then(|d| d.invoices.iter().find(|v| v.buyer_id.trim() == id && real(&v.buyer_name)).map(|v| v.buyer_name.trim().to_string()))).unwrap_or_default()
}

/// A run of invoice numbers in one 字軌, e.g. AB 12345600 to 12345699.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Range {
    pub track: String,
    pub from: String,
    pub to: String,
}

impl Range {
    pub fn text(&self) -> String {
        if self.to.is_empty() { format!("{}{}～", self.track, self.from) } else { format!("{}{}～{}{}", self.track, self.from, self.track, self.to) }
    }
}

/// Numbers used in the period per 字軌, 作廢 included (they used up a number). A jump of more than
/// 50 starts a new run (another 配號 roll); smaller holes stay inside the run and show in 檢核.
pub fn used_ranges(ds: &Dataset, period: (i32, u32)) -> Vec<Range> {
    let mut by: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    for v in &ds.invoices {
        if period_of(&v.date) != Some(period) {
            continue;
        }
        let n = v.number.trim();
        if n.len() == 10
            && n.is_ascii()
            && n[..2].chars().all(|c| c.is_ascii_uppercase())
            && let Ok(x) = n[2..].parse::<u64>()
        {
            by.entry(n[..2].to_string()).or_default().push(x);
        }
    }
    let mut out = Vec::new();
    for (t, mut v) in by {
        v.sort_unstable();
        v.dedup();
        let mut start = v[0];
        for w in v.windows(2) {
            if w[1] - w[0] > 50 {
                out.push(Range { track: t.clone(), from: format!("{start:08}"), to: format!("{:08}", w[0]) });
                start = w[1];
            }
        }
        out.push(Range { track: t, from: format!("{start:08}"), to: format!("{:08}", v[v.len() - 1]) });
    }
    out
}

/// 空白 starts right after the last used number of each 字軌; the end is typed by hand.
pub fn blank_after(used: &[Range]) -> Vec<Range> {
    let mut last: BTreeMap<&str, &str> = BTreeMap::new();
    for r in used {
        last.insert(&r.track, &r.to);
    }
    last.into_iter()
        .filter_map(|(t, to)| {
            let n: u64 = to.parse().ok()?;
            // a roll ending on …49 or …99 is used up: no blank left in it
            Some(Range { track: t.into(), from: format!("{:08}", n + 1), to: String::new() })
        })
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sums {
    /// 應稅: invoices with an 應稅 part, 未稅, 稅額, 含稅
    pub count: usize,
    pub untaxed: i64,
    pub tax: i64,
    pub total: i64,
    /// 零稅率 and 免稅, each with the invoices that have it (covers saved before v0.9.0 hold 0)
    pub zero_count: usize,
    pub zero: i64,
    pub exempt_count: usize,
    pub exempt: i64,
}

impl Sums {
    pub fn add(&mut self, c: &crate::sales::SalesCalc) {
        self.count += c.has_taxable() as usize;
        self.untaxed += c.untaxed;
        self.tax += c.tax;
        self.total += c.total;
        self.zero_count += (c.zero_rated != 0) as usize;
        self.zero += c.zero_rated;
        self.exempt_count += (c.exempt != 0) as usize;
        self.exempt += c.exempt;
    }
    pub fn from_totals(t: &crate::sales::Totals) -> Sums {
        Sums { count: t.taxable_count, untaxed: t.untaxed, tax: t.tax, total: t.total, zero_count: t.zero_count, zero: t.zero_rated, exempt_count: t.exempt_count, exempt: t.exempt }
    }
}

/// One client's cover for one 申報期.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CoverEntry {
    pub id: String,
    pub period: (i32, u32),
    pub has_sales: bool,
    pub has_purchase: bool,
    pub sales: Sums,
    pub sales_voided: usize,
    pub in_yes: Sums,
    pub in_no: Sums,
    pub in_manual: usize, // 人工 left undecided when it was added
    pub used: Vec<Range>,
    pub blank: Vec<Range>,
    pub note: String,
    pub added: String,
    /// what the cover's title shows as 年度 and 月份期間; empty means taken from `period`
    pub label_year: String,
    pub label_months: String,
}

/// Builds the cover from what is loaded. `cats` are the final 進項 classes (rule result plus
/// manual moves), None for invoices that aren't counted.
pub fn build_entry(id: &str, sales: Option<(&Dataset, &SalesReport)>, purchase: Option<(&Dataset, &[Option<Cat>])>) -> Option<CoverEntry> {
    let mut e = CoverEntry { id: id.trim().into(), ..Default::default() };
    // the period with the most 銷項 invoices, else the most 進項 invoices
    let mut votes: BTreeMap<(i32, u32), usize> = BTreeMap::new();
    for v in sales.map(|s| s.0.invoices.iter()).into_iter().flatten() {
        if let Some(p) = period_of(&v.date) {
            *votes.entry(p).or_default() += 1;
        }
    }
    if votes.is_empty() {
        for v in purchase.map(|s| s.0.invoices.iter()).into_iter().flatten() {
            if let Some(p) = period_of(&v.date) {
                *votes.entry(p).or_default() += 1;
            }
        }
    }
    e.period = votes.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0))).map(|(p, _)| p)?;
    if let Some((ds, rep)) = sales {
        e.has_sales = true;
        if let Some(t) = rep.periods.get(&e.period) {
            e.sales = Sums::from_totals(&t.all);
        }
        e.sales_voided = ds.invoices.iter().filter(|v| period_of(&v.date) == Some(e.period) && v.status.contains("作廢")).count();
        e.used = used_ranges(ds, e.period);
        e.blank = blank_after(&e.used);
    }
    if let Some((ds, cats)) = purchase {
        e.has_purchase = true;
        for (v, c) in ds.invoices.iter().zip(cats) {
            let s = match c {
                Some(Cat::Yes) => &mut e.in_yes,
                Some(Cat::No) => &mut e.in_no,
                Some(Cat::Manual) => {
                    e.in_manual += 1;
                    continue;
                }
                None => continue,
            };
            s.add(&crate::sales::purchase_amounts(v));
        }
    }
    Some(e)
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Covers {
    pub list: Vec<CoverEntry>,
}

impl Covers {
    pub fn load() -> (Covers, Option<String>) {
        load_json("covers.json")
    }
    pub fn save(&self) -> Result<(), String> {
        save_json("covers.json", self)
    }
    /// Adds the entry, or replaces the same client's entry for the same period in place.
    /// A blank end and a 備註 typed earlier are kept when the run is the same. Returns true on replace.
    pub fn upsert(&mut self, mut e: CoverEntry) -> bool {
        if let Some(old) = self.list.iter_mut().find(|x| x.id == e.id && x.period == e.period) {
            for b in &mut e.blank {
                if let Some(o) = old.blank.iter().find(|o| o.track == b.track && o.from == b.from) {
                    b.to = o.to.clone();
                }
            }
            if e.note.is_empty() {
                e.note = old.note.clone();
            }
            if e.label_year.is_empty() && e.label_months.is_empty() {
                e.label_year = old.label_year.clone();
                e.label_months = old.label_months.clone();
            }
            *old = e;
            true
        } else {
            self.list.push(e);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn inv(no: &str, date: &str, status: &str) -> Invoice {
        Invoice { number: no.into(), date: date.into(), status: status.into(), ..Default::default() }
    }
    fn ds(v: Vec<Invoice>) -> Dataset {
        Dataset { kind: Kind::Sales, file_name: String::new(), stem: String::new(), head: Default::default(), detail: Default::default(), invoices: v, warnings: vec![] }
    }
    #[test]
    fn ranges_and_blank() {
        let d = ds(vec![
            inv("ZZ00100900", "2026-09-01 10:00:00", "開立已確認"),
            inv("ZZ00100901", "2026-09-02 10:00:00", "作廢"),
            inv("ZZ00100903", "2026-10-30 10:00:00", "開立已確認"),
            inv("GA11110050", "2026-10-03 10:00:00", "開立已確認"),
            inv("ZZ00100999", "2026-11-01 10:00:00", "開立已確認"), // next period
        ]);
        let u = used_ranges(&d, (115, 9));
        assert_eq!(u, vec![Range { track: "GA".into(), from: "11110050".into(), to: "11110050".into() }, Range { track: "ZZ".into(), from: "00100900".into(), to: "00100903".into() }]);
        let b = blank_after(&u);
        assert_eq!(b[0].text(), "GA11110051～");
        assert_eq!(b[1].text(), "ZZ00100904～");
    }
    #[test]
    fn upsert_replaces_and_keeps_typed_end() {
        let mut c = Covers::default();
        let e = CoverEntry { id: "99990004".into(), period: (115, 9), blank: vec![Range { track: "ZZ".into(), from: "00000051".into(), to: String::new() }], ..Default::default() };
        assert!(!c.upsert(e.clone()));
        c.list[0].blank[0].to = "00000099".into();
        c.list[0].note = "手寫".into();
        let mut e2 = e.clone();
        e2.sales.untaxed = 5;
        assert!(c.upsert(e2));
        assert_eq!(c.list.len(), 1);
        assert_eq!((c.list[0].sales.untaxed, c.list[0].blank[0].to.as_str(), c.list[0].note.as_str()), (5, "00000099", "手寫"));
    }
    #[test]
    fn old_files_load_get_a_copy_and_newer_ones_are_never_overwritten() {
        let _g = crate::config::TEST_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("eid_format_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: this test sets the data folder for its own process only
        unsafe { std::env::set_var("EID_DATA_DIR", &dir) };
        // other tests in this process may have marked these names as not to be saved
        if let Ok(mut v) = NO_SAVE.lock() {
            v.clear();
        }
        // a v0.9.0 file: no format number
        let old = r#"{"list":[{"id":"99990004","short":"範例","code":"1001","note":"自繳"}]}"#;
        std::fs::write(dir.join("clients.json"), old).unwrap();
        let (c, err) = Clients::load();
        assert!(err.is_none());
        assert_eq!(c.get("99990004").map(|x| x.short.as_str()), Some("範例"));
        assert_eq!(std::fs::read_to_string(dir.join("clients.v0備份.json")).unwrap(), old, "the old file is kept as it was");
        c.save().unwrap();
        let saved = std::fs::read_to_string(dir.join("clients.json")).unwrap();
        assert!(saved.contains("\"format_version\": 1"));
        // v0.9.0 reads the new file: the extra field is skipped
        let back: Clients = serde_json::from_str(&saved).unwrap();
        assert_eq!(back.list.len(), 1);
        // a file from a newer version is read, but never saved over
        std::fs::write(dir.join("covers.json"), r#"{"format_version":99,"list":[]}"#).unwrap();
        let (c, err) = Covers::load();
        assert!(err.is_some_and(|e| e.contains("新版")));
        assert!(c.save().is_err());
        assert!(std::fs::read_to_string(dir.join("covers.json")).unwrap().contains("99"));
        // a newer file this version can't follow is neither renamed nor saved over
        let odd = r#"{"format_version":2,"list":"a different shape"}"#;
        std::fs::write(dir.join("covers.json"), odd).unwrap();
        let (c, err) = Covers::load();
        assert!(c.list.is_empty() && err.is_some_and(|e| e.contains("讀不懂")));
        assert!(c.save().is_err());
        assert_eq!(std::fs::read_to_string(dir.join("covers.json")).unwrap(), odd);
        assert!(!std::fs::read_dir(&dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains("壞檔")));
        if let Ok(mut v) = NO_SAVE.lock() {
            v.clear();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn broken_list_is_kept_aside() {
        let _g = crate::config::TEST_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("eid_cover_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: this test sets the data folder for its own process only
        unsafe { std::env::set_var("EID_DATA_DIR", &dir) };
        std::fs::write(dir.join("covers.json"), "{ not json").unwrap();
        let (c, err) = Covers::load();
        assert!(c.list.is_empty() && err.is_some());
        assert!(!dir.join("covers.json").exists());
        assert!(std::fs::read_dir(&dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains("壞檔")));
        let mut c = c;
        c.upsert(CoverEntry { id: "99990004".into(), ..Default::default() });
        c.save().unwrap();
        assert_eq!(Covers::load().0.list.len(), 1);
        // not UTF-8, twice within one second: both kept aside, neither overwritten
        for _ in 0..2 {
            std::fs::write(dir.join("covers.json"), [0xff, 0xfe, b'x']).unwrap();
            let (c, err) = Covers::load();
            assert!(c.list.is_empty() && err.is_some());
        }
        let kept = std::fs::read_dir(&dir).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().contains("壞檔")).count();
        assert_eq!(kept, 3);
        // there but unreadable (here: a folder in its place): left alone, and saving is refused
        std::fs::create_dir_all(dir.join("clients.json")).unwrap();
        let (c, err) = Clients::load();
        assert!(c.list.is_empty() && err.is_some());
        assert!(c.save().is_err());
        assert!(dir.join("clients.json").is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn tags_move_into_note() {
        let mut c: Clients = serde_json::from_str(r#"{"list":[{"id":"99990004","short":"範例","tags":["自繳","403直扣法"],"note":"每月寄"},{"id":"99990012","tags":["自繳"]}]}"#).unwrap();
        assert!(c.migrate_tags());
        assert_eq!(c.list[0].note, "自繳、403直扣法；每月寄");
        assert_eq!(c.list[1].note, "自繳");
        let s = serde_json::to_string(&c).unwrap();
        assert!(!s.contains("tags"));
        assert!(!c.migrate_tags());
    }
    #[test]
    fn short_names() {
        assert_eq!(suggest_short("範例資訊股份有限公司"), "範例資訊");
        assert_eq!(suggest_short("範例商行"), "範例商行");
    }
}
