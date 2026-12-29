//! 檢核 issues he has looked at and found fine ("看過沒問題").
//!
//! Each one is kept by client, file kind, issue type, invoice number and the issue's own text,
//! which carries the figures. Importing the same file again leaves it confirmed; a changed
//! amount gives a new text, so the issue comes back. Lives in checked.json in the data folder,
//! with the same care as the other lists: a broken file is kept aside and never overwritten.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Seen {
    #[serde(default)]
    pub at: String,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Checked {
    #[serde(default)]
    pub map: HashMap<String, Seen>,
    /// the last batch of changes, so one press takes it back (not saved)
    #[serde(skip)]
    pub undo: Option<(String, Vec<(String, Option<Seen>)>)>,
}

impl Checked {
    pub const FILE: &'static str = "checked.json";

    pub fn load() -> (Checked, Option<String>) {
        crate::cover::load_json(Self::FILE)
    }

    pub fn save(&self) -> Result<(), String> {
        crate::cover::save_json(Self::FILE, self)
    }

    /// The fingerprint of one issue.
    pub fn key(subject: &str, file: &str, kind: &str, number: &str, text: &str) -> String {
        format!("{subject}|{file}|{kind}|{number}|{text}")
    }

    pub fn has(&self, key: &str) -> bool {
        self.map.contains_key(key)
    }

    /// Marks (`on`) or unmarks the keys, keeping one undo step. Returns how many changed.
    pub fn set(&mut self, keys: &[String], on: bool, label: String) -> usize {
        let at = jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H:%M").to_string();
        let mut prev = Vec::new();
        for k in keys {
            if self.has(k) == on {
                continue;
            }
            prev.push((k.clone(), self.map.get(k).cloned()));
            if on {
                self.map.insert(k.clone(), Seen { at: at.clone() });
            } else {
                self.map.remove(k);
            }
        }
        let n = prev.len();
        if n > 0 {
            self.undo = Some((label, prev));
        }
        n
    }

    pub fn undo(&mut self) -> Option<String> {
        let (label, prev) = self.undo.take()?;
        for (k, v) in prev {
            match v {
                Some(v) => {
                    self.map.insert(k, v);
                }
                None => {
                    self.map.remove(&k);
                }
            }
        }
        Some(label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_and_undo() {
        let mut c = Checked::default();
        let a = Checked::key("99990001", "進項", "稅額不符", "ZZ00000001", "稅額 51 和應稅銷售額×5% 的 50 差 1");
        let b = Checked::key("99990001", "進項", "稅額不符", "ZZ00000001", "稅額 52 和應稅銷售額×5% 的 50 差 2");
        assert_eq!(c.set(std::slice::from_ref(&a), true, "1 筆".into()), 1);
        assert!(c.has(&a));
        // the same invoice with another amount is a new issue
        assert!(!c.has(&b));
        // marking again changes nothing and keeps the earlier undo step
        assert_eq!(c.set(std::slice::from_ref(&a), true, "again".into()), 0);
        assert_eq!(c.undo().as_deref(), Some("1 筆"));
        assert!(!c.has(&a));
        assert!(c.undo().is_none());
    }
}
