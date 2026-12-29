//! Invoice data as read from the 財政部 platform export (表頭 + 明細).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Sales,
    Purchase,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Sales => "銷項",
            Kind::Purchase => "進項",
        }
    }
}

/// One sheet as text: column names and rows (all cells kept as text so leading zeros survive).
#[derive(Clone, Debug, Default)]
pub struct Sheet {
    pub name: String, // the sheet's name in the source file (e.g. btb411w_xls1)
    pub headers: Vec<String>,
    pub rows: Rows,
}

/// Every cell of a sheet in one text buffer, with the end of each cell and the first cell of each row.
/// One `String` per cell cost about 50 bytes on top of the text; 30,000 invoices have nearly 3 million cells.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    text: String,
    ends: Vec<u32>,
    starts: Vec<u32>,
}

/// One row of [`Rows`].
#[derive(Clone, Copy)]
pub struct Row<'a> {
    rows: &'a Rows,
    a: usize,
    b: usize,
}

impl<'a> Row<'a> {
    pub fn len(&self) -> usize {
        self.b - self.a
    }
    pub fn get(&self, k: usize) -> Option<&'a str> {
        if k >= self.len() {
            return None;
        }
        let i = self.a + k;
        let start = if i == 0 { 0 } else { self.rows.ends[i - 1] as usize };
        Some(&self.rows.text[start..self.rows.ends[i] as usize])
    }
    pub fn iter(&self) -> impl Iterator<Item = &'a str> + 'a {
        let r = *self;
        (0..r.len()).map(move |k| r.get(k).unwrap_or(""))
    }
}

impl Rows {
    pub fn len(&self) -> usize {
        self.starts.len()
    }
    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }
    pub fn row(&self, i: usize) -> Row<'_> {
        let a = self.starts[i] as usize;
        let b = self.starts.get(i + 1).map(|x| *x as usize).unwrap_or(self.ends.len());
        Row { rows: self, a, b }
    }
    pub fn iter(&self) -> impl Iterator<Item = Row<'_>> {
        (0..self.len()).map(|i| self.row(i))
    }
    /// Adds a row. Fails only past 4 GB of text or 4 billion cells, far beyond any platform export.
    pub fn push<'s>(&mut self, cells: impl IntoIterator<Item = &'s str>) -> Result<(), String> {
        let too_big = || "檔案太大，超過 4 GB 的文字".to_string();
        self.starts.push(u32::try_from(self.ends.len()).map_err(|_| too_big())?);
        for c in cells {
            self.text.push_str(c);
            self.ends.push(u32::try_from(self.text.len()).map_err(|_| too_big())?);
        }
        Ok(())
    }
    /// The rows that `keep` accepts, in order.
    pub fn filtered(&self, mut keep: impl FnMut(Row<'_>) -> bool) -> Rows {
        let mut out = Rows::default();
        for r in self.iter() {
            if keep(r) {
                // the source already fits, so the copy does too
                let _ = out.push(r.iter());
            }
        }
        out
    }
    pub fn extend_from(&mut self, other: &Rows, mut keep: impl FnMut(Row<'_>) -> bool) -> Result<(), String> {
        for r in other.iter() {
            if keep(r) {
                self.push(r.iter())?;
            }
        }
        Ok(())
    }
    pub fn shrink_to_fit(&mut self) {
        self.text.shrink_to_fit();
        self.ends.shrink_to_fit();
        self.starts.shrink_to_fit();
    }
}

impl FromIterator<Vec<String>> for Rows {
    fn from_iter<I: IntoIterator<Item = Vec<String>>>(it: I) -> Rows {
        let mut out = Rows::default();
        for r in it {
            let _ = out.push(r.iter().map(String::as_str));
        }
        out
    }
}

impl Sheet {
    /// Index of a column, matched after removing whitespace (the export has "匯率\n").
    pub fn col(&self, name: &str) -> Option<usize> {
        let want = norm(name);
        self.headers.iter().position(|h| norm(h) == want)
    }
}

pub fn norm(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

#[derive(Clone, Debug, Default)]
pub struct Line {
    pub row: usize, // index in the 明細 sheet
    pub seq: String,
    pub name: String,
    pub qty: f64,
    pub unit: String,
    pub price: f64,
    pub amount: f64,
    pub note: String,
}

#[derive(Clone, Debug, Default)]
pub struct Invoice {
    pub row: usize, // index in the 表頭 sheet
    pub number: String,
    pub buyer_mark: String, // 買受人註記
    #[allow(dead_code)] // read from the file and kept with the invoice; nothing uses it yet
    pub format: String, // 格式代號
    pub status: String,     // 發票狀態
    pub date: String,       // 發票日期 (YYYY-MM-DD HH:MM:SS)
    pub buyer_id: String,
    pub buyer_name: String,
    pub seller_id: String,
    pub seller_name: String,
    pub sales_total: i64, // 銷售額合計
    pub taxable: i64,     // 應稅銷售額
    pub zero_rated: i64,  // 零稅銷售額
    pub exempt: i64,      // 免稅銷售額
    pub tax: i64,         // 營業稅
    pub total: i64,       // 總計
    pub tax_type: String, // 課稅別
    pub lines: Vec<Line>,
}

/// One imported file.
#[derive(Clone, Debug)]
pub struct Dataset {
    pub kind: Kind,
    pub file_name: String,
    /// file name without extension of the first imported file; exports are named after it
    pub stem: String,
    pub head: Sheet,
    pub detail: Sheet,
    pub invoices: Vec<Invoice>,
    pub warnings: Vec<String>,
}

pub fn parse_int(s: &str) -> i64 {
    let t: String = s.trim().chars().filter(|c| *c != ',').collect();
    if t.is_empty() {
        return 0;
    }
    if let Ok(v) = t.parse::<i64>() {
        return v;
    }
    t.parse::<f64>().map(|f| f.round() as i64).unwrap_or(0)
}

pub fn parse_f64(s: &str) -> f64 {
    let t: String = s.trim().chars().filter(|c| *c != ',').collect();
    t.parse::<f64>().unwrap_or(0.0)
}

/// Half-away-from-zero integer division (四捨五入).
pub fn round_div(n: i64, d: i64) -> i64 {
    debug_assert!(d > 0);
    if n >= 0 { (2 * n + d) / (2 * d) } else { -((2 * -n + d) / (2 * d)) }
}

/// 申報期 for a date like "2026-11-03 ...": (ROC year, first month of the two-month period).
pub fn period_of(date: &str) -> Option<(i32, u32)> {
    let y: i32 = date.get(0..4)?.parse().ok()?;
    let m: u32 = date.get(5..7)?.parse().ok()?;
    if !(1..=12).contains(&m) {
        return None;
    }
    Some((y - 1911, if m % 2 == 1 { m } else { m - 1 }))
}

pub fn period_label(p: (i32, u32)) -> String {
    format!("{}年{:02}-{:02}月", p.0, p.1, p.1 + 1)
}

pub fn fmt_money(v: i64) -> String {
    let s = v.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if v < 0 { format!("-{out}") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rounding() {
        // B2C split: 含稅 / 1.05 and /1.05*0.05
        assert_eq!(round_div(147000 * 100, 105), 140000);
        assert_eq!(round_div(147000 * 5, 105), 7000);
        assert_eq!(round_div(100 * 100, 105), 95); // 95.238
        assert_eq!(round_div(100 * 5, 105), 5); // 4.76
        assert_eq!(round_div(21 * 5, 210), 1); // 0.5 rounds up
        assert_eq!(round_div(-100 * 100, 105), -95);
        assert_eq!(period_of("2026-12-07 13:00:00"), Some((115, 11)));
        assert_eq!(period_label((115, 11)), "115年11-12月");
        assert_eq!(fmt_money(20073008), "20,073,008");
        assert_eq!(fmt_money(-1234), "-1,234");
        assert_eq!(parse_int("1,234"), 1234);
    }
}
