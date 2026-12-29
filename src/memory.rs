//! 記住的品名：he moved an invoice between 可扣 and 不可扣, so the item names are kept and
//! decide those items the next time they come in, ahead of the built-in rules.
//! Lives in items.json in the data folder (電子發票工作台資料 next to the exe, or
//! %APPDATA%\EInvoiceDesk when that isn't writable). It holds client 統編 and item names, so
//! it stays on this computer: never in the repo, the samples or the zip.

use crate::classify::Cat;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const FILE: &str = "items.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Learned {
    /// normalised name used for matching
    #[serde(default)]
    pub key: String,
    /// the name as it was first seen, for showing
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub cat: Option<Cat>,
    /// the client (主體統編) this was taught for; it applies only to that client
    #[serde(default)]
    pub client: String,
    #[serde(default)]
    pub at: String,
    /// the answer before the latest change, when it changed
    #[serde(default)]
    pub prev: Option<Cat>,
    /// 調整 (a move) or 舊紀錄 (turned from an earlier move)
    #[serde(default)]
    pub from: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Memory {
    pub list: Vec<Learned>,
    #[serde(skip)]
    index: HashMap<(String, String), usize>,
}

impl Clone for Memory {
    fn clone(&self) -> Self {
        let mut m = Memory { list: self.list.clone(), index: HashMap::new() };
        m.reindex();
        m
    }
}

#[derive(Debug, PartialEq)]
pub enum Change {
    New,
    Same,
    Changed(Option<Cat>),
}

/// Name used for matching: no spaces or punctuation, full-width folded to half-width,
/// ASCII lower-cased, and dates, times and long numbers (order numbers, parking times)
/// taken out. Two names match only when what is left is exactly the same, so 清潔費
/// never catches 清潔慕斯.
pub fn key_of(name: &str) -> String {
    let folded: String = name
        .chars()
        .map(|c| match c {
            '\u{3000}' => ' ',
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .flat_map(|c| c.to_lowercase())
        .collect();
    // drop runs of digits that read as dates (2026/12/01, 115.12.01), times (08:30) or long numbers
    let chars: Vec<char> = folded.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let mut j = i;
            let mut digits = 0;
            let mut seps = 0;
            while j < chars.len() && (chars[j].is_ascii_digit() || (matches!(chars[j], '/' | '-' | ':' | '.') && j + 1 < chars.len() && chars[j + 1].is_ascii_digit())) {
                if chars[j].is_ascii_digit() {
                    digits += 1;
                } else {
                    seps += 1;
                }
                j += 1;
            }
            let run: String = chars[i..j].iter().collect();
            let date_or_time = seps >= 1 && (run.contains(':') || run.contains('/') || seps >= 2);
            if !(date_or_time || digits >= 4) {
                out.push_str(&run);
            }
            i = j;
            continue;
        }
        let c = chars[i];
        if !(c.is_whitespace() || c.is_ascii_punctuation() || "，。、；：「」『』（）【】《》〈〉～－—…·＊".contains(c)) {
            out.push(c);
        }
        i += 1;
    }
    out
}

impl Memory {
    pub fn load() -> (Memory, Option<String>) {
        let (mut m, w): (Memory, _) = crate::cover::load_json(FILE);
        for x in &mut m.list {
            x.key = key_of(if x.name.is_empty() { &x.key } else { &x.name });
        }
        m.list.retain(|x| !x.key.is_empty() && !x.client.is_empty() && matches!(x.cat, Some(Cat::Yes) | Some(Cat::No)));
        // a name taught twice for one client (hand-edited file): the later one counts
        let mut seen = std::collections::HashSet::new();
        let mut keep: Vec<Learned> = Vec::new();
        for x in m.list.into_iter().rev() {
            if seen.insert((x.key.clone(), x.client.clone())) {
                keep.push(x);
            }
        }
        keep.reverse();
        m.list = keep;
        m.reindex();
        (m, w)
    }
    pub fn save(&self) -> Result<(), String> {
        crate::cover::save_json(FILE, self)
    }
    pub fn reindex(&mut self) {
        self.index = self.list.iter().enumerate().map(|(i, x)| ((x.key.clone(), x.client.clone()), i)).collect();
    }
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
    /// The answer for this name, taught for this client.
    pub fn lookup(&self, name: &str, client: &str) -> Option<&Learned> {
        if self.list.is_empty() || client.is_empty() {
            return None;
        }
        let k = key_of(name);
        if k.is_empty() {
            return None;
        }
        self.index.get(&(k, client.to_string())).map(|&i| &self.list[i])
    }
    pub fn count_for(&self, client: &str) -> usize {
        self.list.iter().filter(|x| x.client == client).count()
    }
    pub fn remember(&mut self, name: &str, cat: Cat, client: &str, from: &str) -> Change {
        let key = key_of(name);
        if key.is_empty() || client.is_empty() || cat == Cat::Manual {
            return Change::Same;
        }
        let at = jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H:%M").to_string();
        match self.index.get(&(key.clone(), client.to_string())) {
            Some(&i) => {
                let e = &mut self.list[i];
                if e.cat == Some(cat) {
                    return Change::Same;
                }
                let old = e.cat;
                e.prev = old;
                e.cat = Some(cat);
                e.at = at;
                e.from = from.into();
                Change::Changed(old)
            }
            None => {
                self.list.push(Learned { key: key.clone(), name: name.trim().to_string(), cat: Some(cat), client: client.into(), at, prev: None, from: from.into() });
                self.index.insert((key, client.to_string()), self.list.len() - 1);
                Change::New
            }
        }
    }
    pub fn remove(&mut self, i: usize) {
        if i < self.list.len() {
            self.list.remove(i);
            self.reindex();
        }
    }
}

/// Names too vague to remember without a second look (一批, 商品, a bare number…).
pub fn too_vague(name: &str, r: &crate::rules::Rules) -> bool {
    let k = key_of(name);
    k.chars().count() <= 1 || k.chars().all(|c| c.is_ascii_alphanumeric()) && k.chars().count() <= 3 || r.vague.iter().any(|w| !w.is_empty() && (k == *w || name.trim() == w.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(key_of("停車費 2026/12/01 08:30-10:15"), "停車費");
        assert_eq!(key_of("停車費115.12.03"), "停車費");
        assert_eq!(key_of("ＡＢＣ　影印紙"), "abc影印紙");
        assert_eq!(key_of("A4 影印紙 500張"), "a4影印紙500張");
        assert_eq!(key_of("訂單 20261201123456 運費"), "訂單運費");
        assert_ne!(key_of("清潔費"), key_of("清潔慕斯"));
        assert_eq!(key_of("--"), "");
    }

    #[test]
    fn per_client_and_latest_counts() {
        let mut m = Memory::default();
        assert_eq!(m.remember("咖啡豆 1kg", Cat::No, "99990002", "調整"), Change::New);
        assert_eq!(m.remember("咖啡豆 1kg", Cat::Yes, "99990010", "調整"), Change::New);
        assert_eq!(m.lookup("咖啡豆  1kg", "99990002").unwrap().cat, Some(Cat::No));
        assert_eq!(m.lookup("咖啡豆1KG", "99990010").unwrap().cat, Some(Cat::Yes));
        assert!(m.lookup("咖啡豆 1kg", "99990029").is_none());
        assert!(m.lookup("咖啡豆 1kg", "").is_none());
        assert_eq!(m.remember("咖啡豆1kg", Cat::Yes, "99990002", "調整"), Change::Changed(Some(Cat::No)));
        assert_eq!(m.list.len(), 2);
        assert_eq!(m.list[0].prev, Some(Cat::No));
        assert_eq!(m.remember("咖啡豆1kg", Cat::Yes, "99990002", "調整"), Change::Same);
        assert_eq!(m.remember("影印紙", Cat::Yes, "", "調整"), Change::Same);
        assert_eq!(m.remember("一批", Cat::Manual, "99990002", "調整"), Change::Same);
        m.remove(0);
        assert!(m.lookup("咖啡豆1kg", "99990002").is_none());
        assert_eq!(m.lookup("咖啡豆1kg", "99990010").unwrap().cat, Some(Cat::Yes));
        assert_eq!(m.count_for("99990010"), 1);
    }

    #[test]
    fn vague_names() {
        let r = crate::rules::Rules::default();
        assert!(too_vague("一批", &r));
        assert!(too_vague("商品", &r));
        assert!(too_vague("A1", &r));
        assert!(!too_vague("影印紙", &r));
        assert!(!too_vague("停車費 08:30", &r));
    }
}
