//! The window: 銷項彙總、進項判斷（可手動移動）、檢核、統編查詢、判斷規則。

use crate::bizdb::BizDb;
use crate::classify::{self, Cat, Judge, Nature};
use crate::config::{self, APP_NAME, Config};
use crate::export;
use crate::import;
use crate::model::*;
use crate::rules::{self, Rules};
use crate::sales::{self, Issue, SalesReport, Totals};
use crate::style::{self, Toast, ic};
use eframe::egui::{self, Align, Key, Layout, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

mod checked;
mod clients;
mod colfilter;
mod covers;
mod learn;
#[cfg(feature = "soak")]
mod soak;
mod taxview;
#[cfg(test)]
mod ui_tests;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Override {
    cat: Option<Cat>,
    nature: Option<Nature>,
    #[serde(default)]
    note: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Overrides {
    map: HashMap<String, Override>,
}

impl Overrides {
    const FILE: &'static str = "manual.json";
    /// A damaged manual.json is kept aside and reported, never silently replaced.
    fn load() -> (Overrides, Option<String>) {
        crate::cover::load_json(Self::FILE)
    }
    fn save(&self) -> Result<(), String> {
        crate::cover::save_json(Self::FILE, self)
    }
    fn key(subject: &str, number: &str) -> String {
        format!("{subject}|{number}")
    }
}

struct Loaded {
    ds: Dataset,
    issues: Vec<Issue>,
    /// each issue's fingerprint, to look it up among the confirmed ones
    fps: Vec<String>,
    sales: Option<SalesReport>,
    judges: Vec<Judge>,
    /// 進項: each invoice's 應稅 / 零稅率 / 免稅 amounts
    amts: Vec<sales::SalesCalc>,
}

/// Rule result plus any manual move, cached until something changes.
#[derive(Clone)]
struct FinalRow {
    cat: Cat,
    nature: Nature,
    moved: bool,
    note: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Sales,
    Purchase,
    Checks,
    Covers,
    Clients,
    BizDb,
    Rules,
}

enum DbMsg {
    Progress(usize),
    Done(Result<BizDb, String>, bool),
}

#[derive(PartialEq)]
struct RuleText {
    item_no: String,
    item_manual: String,
    item_yes: String,
    vague: String,
    seller_no: String,
    seller_manual: String,
    seller_yes: String,
    cost: String,
    threshold: String,
}

impl RuleText {
    fn from(r: &Rules) -> RuleText {
        RuleText {
            item_no: rules::to_text(&r.item_no),
            item_manual: rules::to_text(&r.item_manual),
            item_yes: rules::to_text(&r.item_yes),
            vague: r.vague.join(" "),
            seller_no: rules::to_text(&r.seller_no),
            seller_manual: rules::to_text(&r.seller_manual),
            seller_yes: rules::to_text(&r.seller_yes),
            cost: r.cost.join(" "),
            threshold: r.asset_threshold.to_string(),
        }
    }
}

pub struct App {
    cfg: Config,
    sales_ds: Option<Loaded>,
    purchase_ds: Option<Loaded>,
    overrides: Overrides,
    memory: crate::memory::Memory,
    ui_learn: learn::LearnUi,
    exported: Option<(PathBuf, Vec<PathBuf>, Instant)>,
    show_keys: bool,
    finals: Vec<FinalRow>,
    rules: Rules,
    rule_text: RuleText,
    rules_conflict: bool,
    db: Option<Arc<BizDb>>,
    db_rx: Option<Receiver<DbMsg>>,
    db_progress: usize,
    db_query: String,
    db_hits: (String, Vec<(String, String, String)>), // (query, results) so a search runs once per query
    tab: Tab,
    pcf: colfilter::ColFilters,
    scf: colfilter::ColFilters,
    ccf: colfilter::ColFilters,
    check_open: Option<(usize, usize)>,
    checked: checked::Checked,
    /// 0 = still open, 1 = confirmed, 2 = all
    check_view: u8,
    check_ticked: HashSet<(usize, usize)>,
    confirm_clear: Option<Instant>,
    p_search: String,
    p_note: String,
    p_moved_only: bool,
    p_manual_line: bool,
    auto_next: bool,
    last_idx: Vec<usize>,
    s_search: String,
    /// the 銷項 / 進項 lists show only invoices with this part (pressed on the summary card)
    s_part: Option<taxview::Part>,
    p_part: Option<taxview::Part>,
    /// the 銷項 invoice shown in the detail pane
    s_selected: Option<usize>,
    s_scroll: bool,
    selected: Option<usize>,
    ticked: HashSet<usize>,
    /// the last batch change of 性質, so one press takes the whole batch back
    nature_undo: Option<(String, Vec<(String, Option<Override>)>)>,
    toasts: Vec<Toast>,
    scroll_to_selected: bool,
    font_missing: bool,
    clients: crate::cover::Clients,
    covers: crate::cover::Covers,
    /// a file that held both 進項 and 銷項, kept so a changed 主體 can split it again
    mixed_raw: Option<Dataset>,
    ui_clients: clients::ClientsUi,
    ui_covers: clients::CoversUi,
    #[cfg(feature = "soak")]
    soak: Option<soak::Soak>,
}

/// Opens a folder in the system's file manager (Explorer on Windows).
fn open_folder(dir: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // the full path, so an explorer.exe sitting next to this program (a shared folder, a USB stick)
        // is never the one that runs; the folder is quoted by hand, because explorer splits an unquoted
        // argument at commas and Rust only adds quotes when there is a space
        let win = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let quoted = explorer_arg(&dir.display().to_string());
        return std::process::Command::new(win.join("explorer.exe")).raw_arg(quoted).spawn().map(|_| ());
    }
    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let cmd = "xdg-open";
    #[cfg(not(windows))]
    return std::process::Command::new(cmd).arg(dir).spawn().map(|_| ());
}

/// The folder as one quoted argument for explorer.exe. A trailing backslash (a drive root such as
/// D:\\) is doubled, or it would escape the closing quote.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn explorer_arg(dir: &str) -> String {
    let mut d = dir.replace('"', "");
    if d.ends_with('\\') {
        d.push('\\');
    }
    format!("\"{d}\"")
}

fn rules_path() -> PathBuf {
    config::data_dir().join("rules.json")
}
fn bizdb_path() -> PathBuf {
    config::data_dir().join("統編資料庫.bin")
}

/// A database shipped next to the exe is used until the user imports their own.
fn bundled_bizdb() -> Option<PathBuf> {
    let p = config::exe_dir()?.join("統編資料庫.bin");
    p.exists().then_some(p)
}

impl App {
    pub fn new(ctx: &egui::Context, files: Vec<PathBuf>, renderer: String, via_fallback: bool) -> App {
        let mut cfg = Config::load();
        if via_fallback {
            cfg.renderer = Some(renderer);
            cfg.save();
        }
        let font_missing = crate::fonts::install(&ctx, cfg.font_path.as_deref()).is_none();
        style::apply(&ctx, cfg.dark);
        style::set_motion(&ctx, !cfg.reduce_motion);
        if (cfg.zoom - 1.0).abs() > 0.01 && cfg.zoom > 0.3 {
            ctx.set_zoom_factor(cfg.zoom);
        }
        let (rules, rules_warn) = Rules::load();
        let (overrides, overrides_warn) = Overrides::load();
        let mut app = App {
            rule_text: RuleText::from(&rules),
            rules_conflict: rules.mark_conflict_to_manual,
            rules,
            cfg,
            sales_ds: None,
            purchase_ds: None,
            overrides,
            memory: Default::default(),
            ui_learn: Default::default(),
            exported: None,
            show_keys: false,
            finals: Vec::new(),
            db: None,
            db_rx: None,
            db_progress: 0,
            db_query: String::new(),
            db_hits: (String::new(), Vec::new()),
            tab: Tab::Sales,
            pcf: Default::default(),
            scf: Default::default(),
            ccf: Default::default(),
            check_open: None,
            checked: Default::default(),
            check_view: 0,
            check_ticked: HashSet::new(),
            confirm_clear: None,
            p_search: String::new(),
            p_note: String::new(),
            p_moved_only: false,
            p_manual_line: false,
            auto_next: true,
            last_idx: Vec::new(),
            s_search: String::new(),
            s_part: None,
            p_part: None,
            s_selected: None,
            s_scroll: false,
            selected: None,
            ticked: HashSet::new(),
            nature_undo: None,
            toasts: Vec::new(),
            scroll_to_selected: false,
            font_missing,
            clients: Default::default(),
            covers: Default::default(),
            mixed_raw: None,
            ui_clients: Default::default(),
            ui_covers: Default::default(),
            #[cfg(feature = "soak")]
            soak: soak::Soak::from_env(),
        };
        let (clients, e1) = crate::cover::Clients::load();
        let (covers, e2) = crate::cover::Covers::load();
        let (memory, e3) = crate::memory::Memory::load();
        let (checked, e4) = checked::Checked::load();
        app.checked = checked;
        app.clients = clients;
        app.covers = covers;
        app.memory = memory;
        app.ui_learn.legacy_keys = app.overrides.map.keys().cloned().collect();
        for e in [rules_warn, overrides_warn, e1, e2, e3, e4].into_iter().flatten() {
            app.warn(e);
        }
        if app.font_missing {
            app.warn("找不到中文字型，中文可能顯示成方塊。可在 exe 旁的 fonts 資料夾放一個 .ttf 或 .ttc。");
        }
        if bizdb_path().exists() {
            app.load_db_in_background(bizdb_path(), false);
        } else if let Some(p) = bundled_bizdb() {
            app.load_db_in_background(p, false);
        }
        for f in files {
            app.import_path(&f);
        }
        app
    }

    fn toast(&mut self, t: impl Into<String>) {
        self.toasts.push(Toast { text: t.into(), warn: false, born: Instant::now() });
    }
    fn warn(&mut self, t: impl Into<String>) {
        self.toasts.push(Toast { text: t.into(), warn: true, born: Instant::now() });
    }

    fn subject(&self) -> String {
        self.cfg.subject.trim().to_string()
    }

    fn load_db_in_background(&mut self, path: PathBuf, import: bool) {
        let (tx, rx) = channel();
        self.db_rx = Some(rx);
        self.db_progress = 0;
        std::thread::spawn(move || {
            let r = if import {
                let t2 = tx.clone();
                BizDb::import(&path, move |n| {
                    let _ = t2.send(DbMsg::Progress(n));
                })
            } else {
                BizDb::load(&path)
            };
            let _ = tx.send(DbMsg::Done(r, import));
        });
    }

    fn poll_db(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.db_rx else { return };
        let mut done = None;
        while let Ok(m) = rx.try_recv() {
            match m {
                DbMsg::Progress(n) => self.db_progress = n,
                DbMsg::Done(r, imported) => done = Some((r, imported)),
            }
        }
        let Some((r, imported)) = done else {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            return;
        };
        self.db_rx = None;
        match r {
            Ok(db) => {
                if imported {
                    match db.save(&bizdb_path()) {
                        Ok(()) => self.toast(format!("統編資料庫匯入完成：{} 筆", fmt_money(db.len() as i64))),
                        Err(e) => self.warn(format!("統編資料庫讀好了，但存檔失敗：{e}")),
                    }
                }
                // the old database (if any) is dropped here, not kept alongside the new one
                self.db = Some(Arc::new(db));
                self.db_hits = (String::new(), Vec::new());
                self.recompute();
            }
            Err(e) => self.warn(format!("統編資料庫：{e}")),
        }
    }

    fn recompute(&mut self) {
        self.ui_learn.hits = None;
        let subject = self.subject();
        let db = self.db.clone();
        for l in [&mut self.sales_ds, &mut self.purchase_ds].into_iter().flatten() {
            l.issues = sales::checks(&l.ds);
            let file = if l.ds.kind == Kind::Sales { "銷項" } else { "進項" };
            l.fps = l.issues.iter().map(|i| checked::Checked::key(&subject, file, i.kind, &i.number, &i.text)).collect();
            l.sales = None;
            l.judges = Vec::new();
            match l.ds.kind {
                Kind::Sales => l.sales = Some(sales::report(&l.ds, &subject)),
                Kind::Purchase => l.judges = l.ds.invoices.iter().map(|v| classify::judge_with(v, &subject, db.as_deref(), &self.rules, Some(&self.memory))).collect(),
            }
            l.amts = if l.ds.kind == Kind::Purchase { l.ds.invoices.iter().map(sales::purchase_amounts).collect() } else { Vec::new() };
        }
        self.refresh_finals();
    }

    fn refresh_finals(&mut self) {
        let subject = self.subject();
        self.finals = match &self.purchase_ds {
            None => Vec::new(),
            Some(l) => l
                .judges
                .iter()
                .zip(&l.ds.invoices)
                .map(|(j, v)| match self.overrides.map.get(&Overrides::key(&subject, &v.number)) {
                    Some(o) => FinalRow {
                        cat: o.cat.unwrap_or(j.cat),
                        nature: o.nature.unwrap_or(j.nature),
                        moved: o.cat.is_some_and(|c| c != j.cat) || o.nature.is_some_and(|n| n != j.nature),
                        note: o.note.clone(),
                    },
                    None => FinalRow { cat: j.cat, nature: j.nature, moved: false, note: String::new() },
                })
                .collect(),
        };
    }

    fn import_path(&mut self, p: &Path) {
        let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let lower = name.to_lowercase();
        if lower.ends_with(".csv") || lower.ends_with(".zip") {
            if self.db_rx.is_some() {
                self.warn("統編資料庫還在讀取，等它好了再匯入");
                return;
            }
            self.toast(format!("正在匯入統編資料庫「{name}」…"));
            self.load_db_in_background(p.to_path_buf(), true);
            self.tab = Tab::BizDb;
            return;
        }
        let subject = self.subject();
        match import::read_file(p, &subject) {
            Ok(ds) => {
                if let Some(dir) = p.parent() {
                    self.cfg.last_dir = Some(dir.to_path_buf());
                }
                let in_file = |s: &str| !s.is_empty() && ds.invoices.iter().any(|v| v.seller_id.trim() == s || v.buyer_id.trim() == s);
                let detected = import::subject_of(&ds);
                let mut subj = subject.clone();
                if subj.is_empty() {
                    // a mixed file is recognised by its dominant 統編, a single file as before
                    subj = if import::split_mixed_check(&ds, &detected) { detected.clone() } else { import::guess_subject(&ds) };
                } else if !in_file(&subj) && !detected.is_empty() {
                    // the file is another client's: start that client fresh instead of mixing two clients
                    if self.sales_ds.is_some() || self.purchase_ds.is_some() {
                        self.toast(format!("這個檔是 {detected} 的，已換成這家，前一家的發票已清掉（封面清單和客戶設定都還在）"));
                    }
                    self.sales_ds = None;
                    self.purchase_ds = None;
                    self.mixed_raw = None;
                    self.s_selected = None;
                    self.selected = None;
                    self.ticked.clear();
                    subj = detected.clone();
                }
                if subj != subject {
                    self.cfg.subject = subj.clone();
                }
                self.cfg.save();
                let raw = ds.clone();
                let parts = import::split_mixed(ds, &subj);
                let was_split = parts.len() > 1;
                self.mixed_raw = was_split.then_some(raw);
                let mut last_kind = Kind::Sales;
                for mut part in parts {
                    if !was_split {
                        part.kind = import::guess_kind(&part.file_name, &subj, &part.invoices);
                    }
                    last_kind = part.kind;
                    self.add_dataset(part, &name, was_split);
                }
                if was_split {
                    self.toast(format!("「{name}」同時有進項和銷項，已依主體 {subj} 分開"));
                }
                self.tab = if last_kind == Kind::Sales && !was_split { Tab::Sales } else { Tab::Purchase };
                self.recompute();
                self.note_client_from_data();
            }
            Err(e) => self.warn(format!("「{name}」：{e}")),
        }
    }

    /// Puts one 進項 or 銷項 dataset in its slot; a second file of the same kind is merged.
    /// A split file replaces what is there, since it is the whole period of that client.
    fn add_dataset(&mut self, ds: Dataset, name: &str, replace: bool) {
        let kind = ds.kind;
        let slot = if kind == Kind::Sales { &mut self.sales_ds } else { &mut self.purchase_ds };
        let old = if replace { None } else { slot.take() };
        let (merged, msg, warn) = match old {
            Some(old) => match import::merge(&old.ds, &ds, &self.cfg.subject) {
                Ok(m) => {
                    let msg = format!("「{name}」併入{}，共 {} 張", kind.label(), m.invoices.len());
                    (m, msg, false)
                }
                Err(e) => (ds, format!("{e}，改用新檔"), true),
            },
            None => {
                let msg = format!("匯入{}「{name}」：{} 張發票、{} 筆明細", kind.label(), ds.invoices.len(), ds.detail.rows.len());
                (ds, msg, false)
            }
        };
        *slot = Some(Loaded { ds: merged, issues: vec![], fps: vec![], sales: None, judges: vec![], amts: vec![] });
        if warn {
            self.warn(msg)
        } else {
            self.toast(msg)
        }
        if kind == Kind::Purchase {
            self.selected = None;
            self.ticked.clear();
        } else {
            self.s_selected = None;
        }
    }

    /// After the 主體 is changed by hand, a mixed file is split again by the new 統編.
    fn resplit_mixed(&mut self) {
        let Some(raw) = self.mixed_raw.clone() else {
            return;
        };
        let subj = self.subject();
        let parts = import::split_mixed(raw, &subj);
        if parts.len() < 2 {
            return;
        }
        self.sales_ds = None;
        self.purchase_ds = None;
        for p in parts {
            let name = p.file_name.clone();
            self.add_dataset(p, &name, true);
        }
        self.toast(format!("已依主體 {subj} 重新分開進項和銷項"));
    }

    fn pick_files(&mut self) {
        let mut d = rfd::FileDialog::new().add_filter("電子發票 Excel", &["xlsx", "xls"]).set_title("選擇平台下載的銷項或進項檔（可多選）");
        if let Some(dir) = &self.cfg.last_dir {
            d = d.set_directory(dir);
        }
        if let Some(files) = d.pick_files() {
            for f in files {
                self.import_path(&f);
            }
        }
    }

    fn set_override(&mut self, i: usize, cat: Option<Cat>, nature: Option<Nature>) {
        let before = self.finals.get(i).map(|f| f.cat);
        self.set_override_only(i, cat, nature);
        if let Some(c) = cat {
            if self.cfg.learn && before != Some(c) {
                self.offer_remember(i, c, false);
            }
        }
    }

    fn set_override_only(&mut self, i: usize, cat: Option<Cat>, nature: Option<Nature>) {
        self.put_override(i, cat, nature);
        self.save_overrides();
        self.refresh_finals();
    }

    /// Changes one invoice's manual override in memory only; the caller saves.
    fn put_override(&mut self, i: usize, cat: Option<Cat>, nature: Option<Nature>) {
        let Some(l) = &self.purchase_ds else { return };
        let key = Overrides::key(&self.subject(), &l.ds.invoices[i].number);
        let o = self.overrides.map.entry(key.clone()).or_default();
        if let Some(c) = cat {
            o.cat = if c == l.judges[i].cat { None } else { Some(c) };
        }
        if let Some(n) = nature {
            o.nature = if n == l.judges[i].nature { None } else { Some(n) };
        }
        if o.cat.is_none() && o.nature.is_none() && o.note.is_empty() {
            self.overrides.map.remove(&key);
        }
    }

    /// Sets 性質 on many invoices in one go (the category stays), saves once, and keeps one undo step.
    fn set_nature_batch(&mut self, ids: &[usize], n: Nature) {
        let Some(l) = &self.purchase_ds else { return };
        let subject = self.subject();
        let mut prev = Vec::with_capacity(ids.len());
        for &i in ids {
            let (Some(v), Some(j)) = (l.ds.invoices.get(i), l.judges.get(i)) else {
                continue;
            };
            let key = Overrides::key(&subject, &v.number);
            prev.push((key.clone(), self.overrides.map.get(&key).cloned()));
            let o = self.overrides.map.entry(key.clone()).or_default();
            o.nature = if n == j.nature { None } else { Some(n) };
            if o.cat.is_none() && o.nature.is_none() && o.note.is_empty() {
                self.overrides.map.remove(&key);
            }
        }
        self.save_overrides();
        self.refresh_finals();
        self.toast(format!("{} 張的性質改成{}", prev.len(), n.label()));
        self.nature_undo = Some((format!("{} 張改成{}", prev.len(), n.label()), prev));
    }

    fn undo_nature_batch(&mut self) {
        let Some((label, prev)) = self.nature_undo.take() else {
            return;
        };
        for (key, o) in prev {
            match o {
                Some(o) => {
                    self.overrides.map.insert(key, o);
                }
                None => {
                    self.overrides.map.remove(&key);
                }
            }
        }
        self.save_overrides();
        self.refresh_finals();
        self.toast(format!("已復原：{label}"));
    }

    /// Moves one invoice and, when stepping through a list, selects the next one.
    fn move_and_next(&mut self, i: usize, cat: Option<Cat>, nature: Option<Nature>) {
        let pos = self.last_idx.iter().position(|&x| x == i);
        self.set_override(i, cat, nature);
        if self.auto_next && cat.is_some() && self.selected == Some(i) {
            if let Some(p) = pos {
                let next = self.last_idx.get(p + 1).or_else(|| if p > 0 { self.last_idx.get(p - 1) } else { None }).copied();
                self.selected = next;
                self.scroll_to_selected = true;
            }
        }
    }

    fn save_overrides(&mut self) {
        if let Err(e) = self.overrides.save() {
            self.warn(format!("手動調整存不進去：{e}"));
        }
    }

    fn reset_override(&mut self, i: usize) {
        let Some(l) = &self.purchase_ds else { return };
        self.overrides.map.remove(&Overrides::key(&self.subject(), &l.ds.invoices[i].number));
        self.save_overrides();
        self.refresh_finals();
    }

    fn pick_out_dir(&self) -> Option<PathBuf> {
        let mut d = rfd::FileDialog::new().set_title("選擇匯出資料夾（檔名用原檔名加備註）");
        if let Some(dir) = &self.cfg.last_dir {
            d = d.set_directory(dir);
        }
        d.pick_folder()
    }

    fn confirm_overwrite(paths: &[PathBuf]) -> bool {
        let exist: Vec<String> = paths.iter().filter(|p| p.exists()).filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).collect();
        if exist.is_empty() {
            return true;
        }
        rfd::MessageDialog::new()
            .set_title(APP_NAME)
            .set_level(rfd::MessageLevel::Warning)
            .set_description(format!("這些檔案已經存在，要覆蓋嗎？\n\n{}", exist.join("\n")))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            == rfd::MessageDialogResult::Yes
    }

    /// Writes the export for the page in view (銷項 or 進項) into `dir`.
    /// Writes every loaded file: the 銷項 summary, and the 進項 split into 可扣 / 不可扣 /
    /// 人工判斷 (plus one combined file when asked for). Names: the uploaded name + the state.
    fn export_to(&mut self, dir: &Path, ask: bool) -> Result<Vec<PathBuf>, String> {
        let subject = self.subject();
        if self.sales_ds.is_none() && self.purchase_ds.is_none() {
            return Err("還沒有匯入發票檔".into());
        }
        let mut plan: Vec<(Option<Option<Cat>>, PathBuf)> = Vec::new(); // None = 銷項; Some(None) = combined
        if let Some(l) = &self.sales_ds {
            plan.push((None, dir.join(export::file_name(&l.ds, "申報彙總"))));
        }
        if let Some(l) = &self.purchase_ds {
            for c in Cat::ALL {
                plan.push((Some(Some(c)), dir.join(export::file_name(&l.ds, c.label()))));
            }
            if self.cfg.also_combined {
                plan.push((Some(None), dir.join(export::file_name(&l.ds, "扣抵判斷"))));
            }
        }
        if ask && !Self::confirm_overwrite(&plan.iter().map(|p| p.1.clone()).collect::<Vec<_>>()) {
            return Err(String::new());
        }
        // every file goes to a temporary name first; only when all are written are they put in place,
        // so a file open in Excel or a full disk never leaves some files new and others old
        let targets: Vec<PathBuf> = plan.iter().map(|p| p.1.clone()).collect();
        export::write_all(&targets, "Excel", |k, tmp| match plan[k].0 {
            None => {
                let l = self.sales_ds.as_ref().unwrap();
                export::export_sales(tmp, &l.ds, l.sales.as_ref().unwrap(), &subject)
            }
            Some(only) => {
                let l = self.purchase_ds.as_ref().unwrap();
                let finals: Vec<export::Final> =
                    l.judges.iter().zip(&self.finals).map(|(j, f)| export::Final { judge: j, cat: f.cat, nature: f.nature, moved: f.moved, note: f.note.clone() }).collect();
                export::export_purchases(tmp, &l.ds, &finals, &subject, only)
            }
        })?;
        Ok(plan.into_iter().map(|p| p.1).collect())
    }

    fn export(&mut self) {
        if self.sales_ds.is_none() && self.purchase_ds.is_none() {
            self.warn("還沒有匯入發票檔");
            return;
        }
        let Some(dir) = self.pick_out_dir() else {
            return;
        };
        self.cfg.last_dir = Some(dir.clone());
        self.cfg.save();
        match self.export_to(&dir, true) {
            Ok(paths) => self.exported = Some((dir, paths, Instant::now())),
            Err(e) if e.is_empty() => {}
            Err(e) => self.warn(e),
        }
    }

    /// Shortcuts and habits that are easy to miss.
    fn keys_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_keys;
        egui::Window::new(format!("{} 快捷鍵和小技巧", ic::KEYBOARD)).open(&mut open).collapsible(false).resizable(false).default_width(420.0).show(ctx, |ui| {
            egui::Grid::new("keys").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                for (k, v) in [
                    ("Ctrl + O", "匯入發票檔（也可以把 xlsx 直接拖進視窗）"),
                    ("Ctrl + E", "匯出 Excel：銷項一個檔，進項三個檔"),
                    ("↑ ↓", "進項判斷：換上一張、下一張"),
                    ("空白鍵", "進項判斷：勾選或取消勾選目前這張"),
                    ("Shift + ↑ ↓", "進項判斷：一路往上或往下連續勾選"),
                    ("1 / 2 / 3", "進項判斷：改成可扣 / 不可扣 / 人工判斷；有勾選時整批移動，沒有勾就移目前這張"),
                    ("Esc", "關掉右邊的發票明細"),
                    ("Ctrl + 滾輪、Ctrl + / -", "放大縮小畫面（左下角也可以調）"),
                    ("F1", "打開或關掉這張表"),
                ] {
                    ui.label(RichText::new(k).monospace().strong());
                    ui.label(v);
                    ui.end_row();
                }
            });
            ui.separator();
            for t in [
                "點表格標題的 ⌄ 可以篩選和排序，跟 Excel 一樣。",
                "進項判斷可以勾很多張，一次移到另一類。",
                "點一張發票，右邊可以看明細、改成本或費用、恢復規則判斷、記住品名。",
                "移到可扣或不可扣時會記住品名，判斷規則頁最上面可以查改。",
                "封面清單左邊可以拖曳換順序，右邊黃色格子可以直接打字。",
            ] {
                ui.label(format!("• {t}"));
            }
        });
        self.show_keys = open;
    }

    /// After an export: the files written and a button to open the folder.
    fn export_done_dialog(&mut self, ctx: &egui::Context) {
        let out = self.purchase_ds.as_ref().map(|l| l.judges.iter().filter(|j| !j.included).count()).unwrap_or(0);
        let Some((dir, paths, _)) = &self.exported else {
            return;
        };
        let mut close = false;
        let mut open = false;
        let modal = egui::Modal::new(egui::Id::NULL.with("export_done")).show(ctx, |ui| {
            ui.set_width(480.0);
            ui.label(RichText::new(format!("{} 匯出好了：{} 個檔", ic::CHECK_CIRCLE, paths.len())).size(17.0).strong());
            ui.label(RichText::new(dir.display().to_string()).size(12.0).weak());
            ui.add_space(6.0);
            for p in paths {
                ui.label(format!("{} {}", ic::FILE_XLS, p.file_name().unwrap_or_default().to_string_lossy()));
            }
            if out > 0 {
                ui.add_space(4.0);
                ui.label(RichText::new(format!("{} 另有 {out} 張進項不是主體的或不是開立已確認，沒有分類，放在每個進項檔的「未列入」頁。", ic::INFO)).size(12.0).weak());
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if style::primary(ui, &format!("{} 開啟資料夾", ic::FOLDER_OPEN)).clicked() {
                    open = true;
                }
                if ui.button("關閉").clicked() {
                    close = true;
                }
            });
        });
        if open {
            if let Err(e) = open_folder(dir) {
                self.warn(format!("打不開資料夾：{e}"));
            }
            close = true;
        }
        if close || modal.should_close() {
            self.exported = None;
        }
    }

    // ---------- layout ----------

    fn nav(&mut self, ui: &mut Ui) {
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new(ic::RECEIPT).size(24.0).color(style::accent(style::is_dark(ui))));
            ui.label(RichText::new(APP_NAME).size(17.0).strong());
        });
        ui.add_space(14.0);
        // the badge counts what is still open; confirmed issues leave it
        let n_issue: usize = self.sales_ds.iter().chain(self.purchase_ds.iter()).map(|l| l.fps.iter().filter(|f| !self.checked.has(f)).count()).sum();
        let n_manual = self.finals.iter().zip(self.purchase_ds.iter().flat_map(|l| l.judges.iter())).filter(|(f, j)| j.included && f.cat == Cat::Manual).count();
        let items = [
            (Tab::Sales, ic::ARROW_CIRCLE_UP, "銷項彙總", None),
            (Tab::Purchase, ic::ARROW_CIRCLE_DOWN, "進項判斷", (n_manual > 0).then(|| n_manual.to_string())),
            (Tab::Checks, ic::LIST_CHECKS, "檢核", (n_issue > 0).then(|| n_issue.to_string())),
            (Tab::Covers, ic::FILE_TEXT, "封面清單", (!self.covers.list.is_empty()).then(|| self.covers.list.len().to_string())),
            (Tab::Clients, ic::ADDRESS_BOOK, "客戶設定", None),
            (Tab::BizDb, ic::BUILDINGS, "統編查詢", None),
            (Tab::Rules, ic::SLIDERS_HORIZONTAL, "判斷規則", None),
        ];
        for (t, icon, label, badge) in items {
            if style::nav_item(ui, self.tab == t, icon, label, badge).clicked() {
                self.tab = t;
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let (icon, tip) = if self.cfg.dark { (ic::SUN, "換成淺色") } else { (ic::MOON, "換成深色") };
                if ui.button(RichText::new(icon).size(16.0)).on_hover_text(tip).clicked() {
                    self.cfg.dark = !self.cfg.dark;
                    style::apply(ui.ctx(), self.cfg.dark);
                    style::set_motion(ui.ctx(), !self.cfg.reduce_motion);
                    self.cfg.save();
                }
                let db_text = match (&self.db, &self.db_rx) {
                    (_, Some(_)) => "統編資料庫讀取中…".to_string(),
                    (Some(d), None) => format!("統編資料庫 {} 筆", fmt_money(d.len() as i64)),
                    (None, None) => "尚未匯入統編資料庫".to_string(),
                };
                ui.label(RichText::new(db_text).size(12.0).weak());
            });
            if ui.checkbox(&mut self.cfg.reduce_motion, RichText::new("少動畫").size(12.0)).on_hover_text("關掉淡入、亮一下這類動畫").changed() {
                style::set_motion(ui.ctx(), !self.cfg.reduce_motion);
                self.cfg.save();
            }
            ui.horizontal(|ui| {
                let z = ui.ctx().zoom_factor();
                ui.label(RichText::new("畫面大小").size(12.0).weak());
                if ui.small_button("－").on_hover_text("縮小（Ctrl -）").clicked() {
                    ui.ctx().set_zoom_factor((((z - 0.1) * 10.0).round() / 10.0).max(0.7));
                }
                if ui.small_button(format!("{:.0}%", z * 100.0)).on_hover_text("回到 100%").clicked() {
                    ui.ctx().set_zoom_factor(1.0);
                }
                if ui.small_button("＋").on_hover_text("放大（Ctrl +）").clicked() {
                    ui.ctx().set_zoom_factor((((z + 0.1) * 10.0).round() / 10.0).min(2.0));
                }
            });
            ui.add_space(6.0);
            let s = self.subject();
            if !s.is_empty() && !crate::tin::checksum_ok(&s) {
                ui.label(RichText::new(format!("{} 檢查碼不對", ic::WARNING)).size(12.0).color(ui.visuals().warn_fg_color));
            } else if let Some(e) = self.db.as_ref().and_then(|d| d.get(&s)) {
                ui.label(RichText::new(e.name).size(12.0).weak());
            }
            let r = ui.add(egui::TextEdit::singleline(&mut self.cfg.subject).desired_width(f32::INFINITY).hint_text("8 碼統編"));
            if r.changed() {
                self.cfg.save();
                if crate::tin::is_8_digits(self.cfg.subject.trim()) {
                    self.resplit_mixed();
                }
                self.recompute();
            }
            ui.label(RichText::new("主體統編").size(12.0).weak());
        });
    }

    fn header(&mut self, ui: &mut Ui, icon: &str, title: &str) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            style::page_title(ui, icon, title);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(RichText::new(ic::KEYBOARD)).on_hover_text("快捷鍵和小技巧（F1）").clicked() {
                    self.show_keys = !self.show_keys;
                }
                let loaded = self.sales_ds.is_some() || self.purchase_ds.is_some();
                // clearing asks once: the first press turns into 「確定清除」 for a few seconds
                let asking = self.confirm_clear.is_some_and(|t| t.elapsed().as_secs_f32() < 5.0);
                if loaded && asking {
                    if ui.button("取消").clicked() {
                        self.confirm_clear = None;
                    }
                    if ui
                        .button(RichText::new(format!("{} 確定清除", ic::TRASH)).color(ui.visuals().error_fg_color))
                        .on_hover_text("清掉已匯入的發票，要再匯入一次才會回來（手動調整、記住的品名、檢核確認都會保留）")
                        .clicked()
                    {
                        self.sales_ds = None;
                        self.purchase_ds = None;
                        self.mixed_raw = None;
                        self.s_selected = None;
                        self.finals.clear();
                        self.selected = None;
                        self.ticked.clear();
                        self.check_ticked.clear();
                        self.check_open = None;
                        self.confirm_clear = None;
                        self.toast("已清除匯入的發票");
                    }
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
                } else if loaded && ui.button(format!("{} 清除", ic::TRASH)).on_hover_text("清掉已匯入的發票（會先問一次）").clicked() {
                    self.confirm_clear = Some(Instant::now());
                }
                if ui
                    .add_enabled(loaded, egui::Button::new(format!("{} 匯出 Excel", ic::FILE_XLS)))
                    .on_hover_text("Ctrl+E　銷項一個檔，進項分可扣、不可扣、人工判斷三個檔，檔名用原檔名加狀態")
                    .clicked()
                {
                    self.export();
                }
                if style::primary(ui, &format!("{} 匯入發票檔", ic::FILE_ARROW_DOWN)).on_hover_text("Ctrl+O　也可以把 xlsx 直接拖進視窗").clicked() {
                    self.pick_files();
                }
            });
        });
        ui.add_space(6.0);
    }

    fn sales_tab(&mut self, ui: &mut Ui) {
        self.header(ui, ic::ARROW_CIRCLE_UP, "銷項彙總");
        let Some(l) = &self.sales_ds else {
            style::empty_state(ui, ic::FILE_ARROW_DOWN, "還沒有銷項資料", "按「匯入發票檔」，或把平台下載的銷項 xlsx 拖進視窗。\n檔案只在這台電腦讀取，不會上網。");
            // the way forward sits right under the message, not only in the corner
            ui.vertical_centered(|ui| {
                ui.add_space(10.0);
                if style::primary(ui, &format!("{} 匯入發票檔", ic::FILE_ARROW_DOWN)).clicked() {
                    self.pick_files();
                }
            });
            return;
        };
        let rep = l.sales.as_ref().unwrap();
        ui.label(
            RichText::new(format!("{}　共 {} 張，計入 {} 張，不計入 {} 張（作廢 {} 張）", l.ds.file_name, l.ds.invoices.len(), l.ds.invoices.len() - rep.excluded, rep.excluded, rep.voided)).weak(),
        );
        ui.add_space(6.0);
        let kind_of = |i: usize| -> &'static str {
            let c = &rep.calcs[i];
            if !c.included {
                "不計入"
            } else if c.b2c {
                "B2C"
            } else {
                "一般"
            }
        };
        let q = self.s_search.trim().to_string();
        let cf = &self.scf;
        let part = self.s_part;
        // every filter but the part picked on the card: the card and the table above follow these,
        // so a press on 零稅率 doesn't empty the other rows of the card
        let base: Vec<usize> = (0..l.ds.invoices.len())
            .filter(|&i| {
                let (v, c) = (&l.ds.invoices[i], &rep.calcs[i]);
                cf.keeps("計入", kind_of(i))
                    && cf.keeps("日期", v.date.get(..10).unwrap_or(&v.date))
                    && cf.keeps("買方名稱", &v.buyer_name)
                    && cf.keeps("課稅別", if c.included { taxview::kind_label(c) } else { "—" })
                    && cf.keeps_any("品名", v.lines.iter().map(|x| x.name.as_str()))
                    && (!cf.active("備註") || cf.keeps("備註", &colfilter::reason_kind(&c.reason)))
                    && (q.is_empty() || v.number.contains(&q) || v.buyer_id.contains(&q) || v.buyer_name.contains(&q) || v.lines.iter().any(|x| x.name.contains(&q)))
            })
            .collect();
        let mut idx: Vec<usize> = base.iter().copied().filter(|&i| part.is_none_or(|p| rep.calcs[i].included && p.has(&rep.calcs[i]))).collect();
        let filtering = cf.filtering() || !q.is_empty() || part.is_some();
        let mut sum = taxview::Sum::default();
        let mut periods: std::collections::BTreeMap<(i32, u32), sales::PeriodTotals> = Default::default();
        for &i in &base {
            let c = &rep.calcs[i];
            if c.included {
                sum.add(c);
                let t = periods.entry(period_of(&l.ds.invoices[i].date).unwrap_or((0, 0))).or_default();
                if c.b2c {
                    t.b2c.add(c)
                } else {
                    t.b2b.add(c)
                }
                t.all.add(c);
            }
        }
        let included_all = l.ds.invoices.len() - rep.excluded;
        if filtering {
            let mut what = cf.summary();
            if !q.is_empty() {
                what = if what.is_empty() { format!("搜尋：{q}") } else { format!("{what}　搜尋：{q}") };
            }
            if let Some(p) = part {
                what = if what.is_empty() { format!("只看{}", p.label()) } else { format!("{what}　只看{}", p.label()) };
            }
            let counted = idx.iter().filter(|&&i| rep.calcs[i].included).count();
            if filter_banner(ui, &format!("篩選中：上面的數字是列出的 {counted} 張（計入的共 {included_all} 張）"), &what) {
                self.scf.clear();
                self.s_search.clear();
                self.s_part = None;
            }
        }
        if let Some(p) = taxview::card(ui, "sales_card", &sum, self.s_part, filtering) {
            self.s_part = p;
        }
        ui.add_space(4.0);
        ui.label(RichText::new("B2C（買方統編全是 0）的應稅部分是含稅：÷1.05 算未稅、÷1.05×0.05 算稅額，各自四捨五入。買方統編空白或不是 8 碼的照檔案金額，列在檢核。只計「開立已確認」；免稅、零稅率整張另計，不拆稅。").size(12.0).weak());
        ui.add_space(4.0);
        let mut rows: Vec<(String, &Totals, bool)> = Vec::new();
        let mut grand = sales::PeriodTotals::default();
        for t in periods.values() {
            for (a, b) in [(&mut grand.b2b, &t.b2b), (&mut grand.b2c, &t.b2c), (&mut grand.all, &t.all)] {
                a.merge(b);
            }
        }
        for (p, t) in &periods {
            let lab = if p.0 == 0 { "日期不明".into() } else { period_label(*p) };
            rows.push((format!("{lab}　一般統編"), &t.b2b, false));
            rows.push((format!("{lab}　B2C"), &t.b2c, false));
            rows.push((format!("{lab}　小計"), &t.all, true));
        }
        if periods.len() > 1 {
            rows.push(("全部合計".into(), &grand.all, true));
        }
        // a narrow window scrolls the summary sideways instead of cutting it off
        egui::ScrollArea::horizontal().id_salt("sales_sum_scroll").show(ui, |ui| {
            egui::Frame::group(ui.style()).corner_radius(8.0).show(ui, |ui| {
                egui::Grid::new("sales_sum").striped(true).num_columns(8).min_col_width(100.0).spacing([14.0, 5.0]).show(ui, |ui| {
                    ui.label("");
                    for h in ["張數", "應稅未稅", "稅額", "應稅含稅", "零稅率", "免稅", "全部合計"] {
                        num_cell(ui, RichText::new(h).strong());
                    }
                    ui.end_row();
                    for (lab, t, bold) in &rows {
                        let txt = |s: String| {
                            if *bold { RichText::new(s).strong() } else { RichText::new(s) }
                        };
                        ui.label(txt(lab.clone()));
                        for v in [t.count as i64, t.untaxed, t.tax, t.total, t.zero_rated, t.exempt, t.grand()] {
                            num_cell(ui, txt(fmt_money(v)));
                        }
                        ui.end_row();
                    }
                });
            })
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let now = self.scf.only_one("計入").map(str::to_string);
            if ui.selectable_label(!self.scf.active("計入"), "全部").clicked() {
                self.scf.clear_col("計入");
            }
            for lab in ["一般", "B2C", "不計入"] {
                if ui.selectable_label(now.as_deref() == Some(lab), lab).clicked() {
                    self.scf.set_only("計入", [lab.to_string()]);
                }
            }
            let r = ui.add(egui::TextEdit::singleline(&mut self.s_search).id_salt("s_search").hint_text(format!("{} 號碼、統編、名稱、品名", ic::MAGNIFYING_GLASS)).desired_width(240.0));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "搜尋銷項"));
            if let Some(p) = self.s_part {
                if ui.small_button(format!("只看{} {}", p.label(), ic::X)).on_hover_text("顯示全部課稅別").clicked() {
                    self.s_part = None;
                }
            }
            if (self.scf.any() || self.s_part.is_some() || !self.s_search.is_empty()) && ui.small_button(format!("{} 清除篩選", ic::X)).clicked() {
                self.scf.clear();
                self.s_part = None;
                self.s_search.clear();
            }
        });
        if let Some((col, desc)) = self.scf.sort {
            idx.sort_by_cached_key(|&i| {
                let (v, c) = (&l.ds.invoices[i], &rep.calcs[i]);
                match col {
                    "應稅未稅" => (c.untaxed, String::new()),
                    "稅額" => (c.tax, String::new()),
                    "零稅/免稅" => (c.zero_rated + c.exempt, String::new()),
                    "合計" => (c.grand(), String::new()),
                    "課稅別" => (0, taxview::kind_label(c).to_string()),
                    "品名" => (0, v.lines.first().map(|x| x.name.clone()).unwrap_or_default()),
                    "日期" => (0, v.date.clone()),
                    "買方統編" => (0, v.buyer_id.clone()),
                    "買方名稱" => (0, v.buyer_name.clone()),
                    "計入" => (0, kind_of(i).to_string()),
                    "備註" => (0, c.reason.clone()),
                    _ => (0, v.number.clone()),
                }
            });
            if desc {
                idx.reverse();
            }
        }
        let n_all = l.ds.invoices.len();
        // keys while nothing is being typed: ↑↓ move through the list, Esc closes the detail pane
        if !idx.is_empty() && ui.ctx().memory(|m| m.focused().is_none()) {
            let (down, up, esc) = ui.input(|i| (i.key_pressed(Key::ArrowDown), i.key_pressed(Key::ArrowUp), i.key_pressed(Key::Escape)));
            let pos = self.s_selected.and_then(|s| idx.iter().position(|&i| i == s));
            if down || up {
                let next = match pos {
                    None => 0,
                    Some(p) if down => (p + 1).min(idx.len() - 1),
                    Some(p) => p.saturating_sub(1),
                };
                self.s_selected = Some(idx[next]);
                self.s_scroll = true;
            }
            if esc {
                self.s_selected = None;
            }
        }
        let selected = self.s_selected;
        let mut scroll_to = None;
        if let (Some(s), true) = (selected, self.s_scroll) {
            scroll_to = idx.iter().position(|&i| i == s);
            self.s_scroll = false;
        }
        let mut click = None;
        let scf = &mut self.scf;
        let warn = ui.visuals().warn_fg_color;
        // a narrow window (or the detail pane) scrolls the list sideways instead of hiding columns
        egui::ScrollArea::horizontal().id_salt("sales_hscroll").show(ui, |ui| {
            let mut tb = TableBuilder::new(ui)
                .id_salt("sales_table_v9")
                .striped(true)
                .resizable(true)
                .sense(egui::Sense::click())
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::auto().at_least(100.0))
                .column(Column::auto().at_least(90.0))
                .column(Column::auto().at_least(90.0))
                .column(Column::initial(200.0).clip(true))
                .column(Column::initial(160.0).clip(true))
                .column(Column::auto().at_least(70.0))
                .column(Column::auto().at_least(70.0))
                .columns(Column::auto().at_least(90.0), 4)
                .column(Column::remainder().clip(true));
            if let Some(r) = scroll_to {
                tb = tb.scroll_to_row(r, Some(Align::Center));
            }
            tb.header(28.0, |mut h| {
                let vals_item = || colfilter::item_names(l.ds.invoices.iter());
                let vals_tax = || colfilter::count((0..n_all).map(|i| if rep.calcs[i].included { taxview::kind_label(&rep.calcs[i]) } else { "—" }.to_string()));
                let vals_date = || colfilter::count_sorted((0..n_all).map(|i| l.ds.invoices[i].date.get(..10).unwrap_or(&l.ds.invoices[i].date).to_string()));
                let vals_name = || colfilter::count((0..n_all).map(|i| l.ds.invoices[i].buyer_name.clone()));
                let vals_kind = || colfilter::count((0..n_all).map(|i| kind_of(i).to_string()));
                let vals_note = || colfilter::count((0..n_all).map(|i| colfilter::reason_kind(&rep.calcs[i].reason)));
                let cols: [(&'static str, Option<&dyn Fn() -> Vec<(String, usize)>>); 12] = [
                    ("發票號碼", None),
                    ("日期", Some(&vals_date)),
                    ("買方統編", None),
                    ("買方名稱", Some(&vals_name)),
                    ("品名", Some(&vals_item)),
                    ("計入", Some(&vals_kind)),
                    ("課稅別", Some(&vals_tax)),
                    ("應稅未稅", None),
                    ("稅額", None),
                    ("零稅/免稅", None),
                    ("合計", None),
                    ("備註", Some(&vals_note)),
                ];
                for (c, v) in cols {
                    h.col(|ui| scf.header(ui, c, v));
                }
            })
            .body(|body| {
                body.rows(24.0, idx.len(), |mut row| {
                    let i = idx[row.index()];
                    let (v, c) = (&l.ds.invoices[i], &rep.calcs[i]);
                    row.set_selected(selected == Some(i));
                    row.col(|ui| {
                        ui.monospace(&v.number);
                    });
                    row.col(|ui| {
                        ui.label(v.date.get(..10).unwrap_or(&v.date));
                    });
                    row.col(|ui| {
                        ui.monospace(&v.buyer_id);
                    });
                    row.col(|ui| {
                        ui.label(&v.buyer_name);
                    });
                    row.col(|ui| {
                        let first = v.lines.first().map(|x| x.name.as_str()).unwrap_or("");
                        let t = if v.lines.len() > 1 { format!("{first}　等 {} 項", v.lines.len()) } else { first.to_string() };
                        ui.add(egui::Label::new(t).truncate().selectable(false));
                    });
                    row.col(|ui| {
                        if c.included {
                            ui.label(if c.b2c { "B2C" } else { "一般" });
                        } else {
                            ui.label(RichText::new(format!("{} 不計入", ic::PROHIBIT)).color(warn));
                        }
                    });
                    row.col(|ui| {
                        if c.included {
                            ui.label(taxview::kind_label(c));
                        }
                    });
                    for (k, x) in [c.untaxed, c.tax, c.zero_rated + c.exempt, c.grand()].into_iter().enumerate() {
                        row.col(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                // 零稅/免稅 stays blank when there is none, so the few that have it stand out
                                if c.included && !(k == 2 && x == 0) {
                                    ui.label(fmt_money(x));
                                }
                            });
                        });
                    }
                    row.col(|ui| {
                        ui.label(RichText::new(&c.reason).weak());
                    });
                    if row.response().clicked() {
                        click = Some(i);
                    }
                });
            });
        });
        if let Some(i) = click {
            self.s_selected = if self.s_selected == Some(i) { None } else { Some(i) };
        }
    }

    /// The 銷項 invoice picked in the list: how it was counted, then the file's figures and every
    /// item; items that match the 品名 filter or the search are marked.
    fn sales_detail(&mut self, ui: &mut Ui, i: usize) {
        let Some(l) = &self.sales_ds else { return };
        let Some(rep) = l.sales.as_ref() else { return };
        let (Some(v), Some(c)) = (l.ds.invoices.get(i), rep.calcs.get(i)) else {
            return;
        };
        let mut close = false;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&v.number).size(17.0).strong().monospace());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = style::named(ui.button(ic::X).on_hover_text("關閉（Esc）"), "關閉明細").clicked();
            });
        });
        ui.label(RichText::new("↑↓ 換張，Esc 關閉").size(12.0).weak());
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt("sdetail").show(ui, |ui| {
            egui::Frame::group(ui.style()).corner_radius(8.0).show(ui, |ui| {
                if c.included {
                    let who = if c.b2c {
                        "B2C"
                    } else if c.odd_buyer {
                        "買方統編空白或不是 8 碼"
                    } else {
                        "一般統編"
                    };
                    ui.label(RichText::new(format!("計入　{who}　課稅別 {}", taxview::kind_label(c))).strong());
                    egui::Grid::new("s_calc").num_columns(2).spacing([14.0, 2.0]).show(ui, |ui| {
                        for (k, x) in [("應稅未稅", c.untaxed), ("稅額", c.tax), ("應稅含稅", c.total), ("零稅率", c.zero_rated), ("免稅", c.exempt), ("全部合計", c.grand())] {
                            if (k == "零稅率" || k == "免稅") && x == 0 {
                                continue;
                            }
                            ui.label(RichText::new(k).weak());
                            num_cell_w(ui, RichText::new(fmt_money(x)), 90.0);
                            ui.end_row();
                        }
                    });
                } else {
                    ui.label(RichText::new(format!("{} 不計入", ic::PROHIBIT)).color(ui.visuals().warn_fg_color).strong());
                }
                if !c.reason.is_empty() {
                    ui.label(RichText::new(&c.reason).weak());
                }
            });
            ui.add_space(6.0);
            let q = self.s_search.trim().to_string();
            let cf = &self.scf;
            let mark = |name: &str| (cf.active("品名") && cf.keeps("品名", name)) || (!q.is_empty() && name.contains(&q));
            invoice_detail(ui, v, Kind::Sales, "sdet", &mark);
        });
        if close {
            self.s_selected = None;
        }
    }

    fn purchase_tab(&mut self, ui: &mut Ui) {
        self.header(ui, ic::ARROW_CIRCLE_DOWN, "進項判斷");
        if self.purchase_ds.is_none() {
            style::empty_state(ui, ic::FILE_ARROW_DOWN, "還沒有進項資料", "按「匯入發票檔」，或把平台下載的進項 xlsx 拖進視窗。\n檔案只在這台電腦讀取，不會上網。");
            // the way forward sits right under the message, not only in the corner
            ui.vertical_centered(|ui| {
                ui.add_space(10.0);
                if style::primary(ui, &format!("{} 匯入發票檔", ic::FILE_ARROW_DOWN)).clicked() {
                    self.pick_files();
                }
            });
            return;
        }
        self.legacy_banner(ui);
        let dark = style::is_dark(ui);
        let l = self.purchase_ds.as_ref().unwrap();
        let included: Vec<usize> = (0..l.judges.len()).filter(|&i| l.judges[i].included).collect();
        let out = l.judges.len() - included.len();
        ui.label(
            RichText::new(format!(
                "{}　主體 {} 的進項 {} 張{}",
                l.ds.file_name,
                self.subject(),
                included.len(),
                if out > 0 { format!("，另有 {out} 張不是主體的或不是開立已確認，不列入") } else { String::new() }
            ))
            .weak(),
        );
        if self.db.is_none() && self.db_rx.is_none() {
            ui.label(RichText::new(format!("{} 還沒匯入統編資料庫：品名模糊時只能看賣方名稱，人工判斷會比較多。", ic::INFO)).color(ui.visuals().warn_fg_color));
        }
        ui.add_space(6.0);
        // the figures follow the filters; each group of figures leaves out the filter it sets itself
        // (the tiles leave out 判斷, the 課稅別 card the part picked on it, the 成本／費用 table 性質 and
        // 判斷), so pressing one never empties the others
        let q = self.p_search.trim().to_string();
        let note_q = self.p_note.trim().to_string();
        let mut clear_all = false;
        let (base_tiles, base_money, base_nature, mut idx, filtering) = {
            let cf = &self.pcf;
            let keep = |i: usize, skip_cat: bool, skip_nat: bool, skip_part: bool| -> bool {
                let (v, f, j) = (&l.ds.invoices[i], &self.finals[i], &l.judges[i]);
                (skip_cat || cf.keeps("判斷", f.cat.label()))
                    && (skip_nat || cf.keeps("性質", f.nature.label()))
                    && cf.keeps("賣方", &v.seller_name)
                    && cf.keeps("日期", v.date.get(..10).unwrap_or(&v.date))
                    && cf.keeps_any("品名", v.lines.iter().map(|x| x.name.as_str()))
                    && (!cf.active("備註") || cf.keeps("備註", &colfilter::reason_kind(&j.reason)))
                    && cf.keeps("課稅別", taxview::kind_label(&l.amts[i]))
                    && (skip_part || self.p_part.is_none_or(|p| p.has(&l.amts[i])))
                    && (!self.p_moved_only || f.moved)
                    && (!self.p_manual_line || j.lines.iter().any(|x| x.cat == Some(Cat::Manual)))
                    // 備註 matches the invoice's reason or any item's reason (all words must appear)
                    && (note_q.is_empty() || note_q.split_whitespace().all(|w| j.reason.contains(w) || j.lines.iter().any(|x| x.reason.contains(w)) || j.account.contains(w)))
                    && (q.is_empty() || v.number.contains(&q) || v.seller_name.contains(&q) || v.seller_id.contains(&q) || v.lines.iter().any(|x| x.name.contains(&q)))
            };
            let pick = |a, b, c| -> Vec<usize> { included.iter().copied().filter(|&i| keep(i, a, b, c)).collect() };
            let filtering = cf.filtering() || !q.is_empty() || !note_q.is_empty() || self.p_moved_only || self.p_manual_line || self.p_part.is_some();
            (pick(true, false, false), pick(false, false, true), pick(true, true, false), pick(false, false, false), filtering)
        };
        if filtering {
            let mut what = self.pcf.summary();
            for (on, t) in [
                (!q.is_empty(), format!("搜尋：{q}")),
                (!note_q.is_empty(), format!("備註：{note_q}")),
                (self.p_moved_only, "只看手動改過".to_string()),
                (self.p_manual_line, "只看有人工品項".to_string()),
                (self.p_part.is_some(), format!("只看{}", self.p_part.map(|p| p.label()).unwrap_or(""))),
            ] {
                if on {
                    what = if what.is_empty() { t } else { format!("{what}　{t}") };
                }
            }
            if filter_banner(ui, &format!("篩選中：上面的數字是列出的 {} 張（共 {} 張）", idx.len(), included.len()), &what) {
                clear_all = true;
            }
        }
        let mut new_filter = None;
        let w = ((ui.available_width() - 3.0 * 8.0 - 8.0) / 4.0).clamp(120.0, 240.0);
        ui.horizontal_wrapped(|ui| {
            let all_tax: i64 = base_tiles.iter().map(|&i| l.ds.invoices[i].tax).sum();
            if style::tile(ui, w, "全部", &format!("{} 張", base_tiles.len()), &format!("稅額 {}", fmt_money(all_tax)), None, Some(!self.pcf.active("判斷"))).clicked() {
                new_filter = Some(None);
            }
            for c in Cat::ALL {
                let ids: Vec<usize> = base_tiles.iter().copied().filter(|&i| self.finals[i].cat == c).collect();
                let tax: i64 = ids.iter().map(|&i| l.ds.invoices[i].tax).sum();
                let cap = format!("{} {}", style::cat_icon(c), c.label());
                if style::tile(ui, w, &cap, &format!("{} 張", ids.len()), &format!("稅額 {}", fmt_money(tax)), Some(style::cat_color(c, dark)), Some(self.pcf.only_one("判斷") == Some(c.label())))
                    .clicked()
                {
                    new_filter = Some(Some(c));
                }
            }
        });
        match new_filter {
            Some(None) => self.pcf.clear_col("判斷"),
            Some(Some(c)) => self.pcf.set_only("判斷", [c.label().to_string()]),
            None => {}
        }
        if clear_all {
            // field by field: the dataset is still borrowed here
            self.pcf.clear();
            self.p_part = None;
            self.p_search.clear();
            self.p_note.clear();
            self.p_moved_only = false;
            self.p_manual_line = false;
        }
        ui.add_space(4.0);
        // filters: search (號碼、賣方、品名), 備註, 性質, moved only, has a 人工 item
        ui.horizontal_wrapped(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.p_search).id_salt("p_search").hint_text(format!("{} 號碼、賣方、品名", ic::MAGNIFYING_GLASS)).desired_width(190.0));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "搜尋進項"));
            ui.add(egui::TextEdit::singleline(&mut self.p_note).id_salt("p_note").hint_text(format!("{} 備註內容，例如 停車、餐飲", ic::NOTE)).desired_width(190.0));
            ui.checkbox(&mut self.p_moved_only, "只看手動改過");
            ui.checkbox(&mut self.p_manual_line, "只看有人工品項");
        });
        if let Some((col, desc)) = self.pcf.sort {
            let key = |i: usize| -> (i64, String) {
                let (v, f) = (&l.ds.invoices[i], &self.finals[i]);
                match col {
                    "銷售額" => (v.sales_total, String::new()),
                    "稅額" => (v.tax, String::new()),
                    "判斷" => (f.cat as i64, String::new()),
                    "性質" => (0, f.nature.label().to_string()),
                    "賣方" => (0, v.seller_name.clone()),
                    "品名" => (0, v.lines.first().map(|x| x.name.clone()).unwrap_or_default()),
                    "備註" => (0, l.judges[i].reason.clone()),
                    "日期" => (0, v.date.clone()),
                    _ => (0, v.number.clone()),
                }
            };
            idx.sort_by_cached_key(|&i| key(i));
            if desc {
                idx.reverse();
            }
        }
        self.last_idx.clone_from(&idx);
        // 金額: one line always (應稅未稅 by 成本 / 費用 / 固定資產, and 零稅率 / 免稅 when there are
        // any); opened, one of two tables: 課稅別 or 成本／費用 by class. Closed by default, so the list
        // keeps its room on a small screen.
        let mut part_press = None;
        let mut nature_press = None;
        let mut whole = taxview::Sum::default();
        let mut by_nature = [0i64; 3];
        for &i in &base_money {
            whole.add(&l.amts[i]);
            by_nature[Nature::ALL.iter().position(|&n| n == self.finals[i].nature).unwrap_or(0)] += l.amts[i].untaxed;
        }
        let mut view = self.cfg.money_view;
        ui.horizontal_wrapped(|ui| {
            let open = view != 0;
            let caret = if open { ic::CARET_DOWN } else { ic::CARET_RIGHT };
            if style::named(
                ui.add(egui::Button::new(RichText::new(format!("{caret} 金額統計")).strong()).frame(false)).on_hover_text(if open { "收起來" } else { "看課稅別、成本和費用的表" }),
                "金額統計",
            )
            .clicked()
            {
                view = if open { 0 } else { 1 };
            }
            let weak = ui.visuals().weak_text_color();
            let mut t = format!("應稅未稅 {}　", fmt_money(whole.t.untaxed));
            for (k, n) in Nature::ALL.iter().enumerate() {
                t.push_str(&format!("{} {}　", n.label(), fmt_money(by_nature[k])));
            }
            if whole.t.zero_count > 0 {
                t.push_str(&format!("零稅率 {}　", fmt_money(whole.t.zero_rated)));
            }
            if whole.t.exempt_count > 0 {
                t.push_str(&format!("免稅 {}　", fmt_money(whole.t.exempt)));
            }
            t.push_str(&format!("全部合計 {}", fmt_money(whole.t.grand())));
            ui.label(RichText::new(t).color(weak));
            if open {
                ui.separator();
                for (v, lab) in [(1, "課稅別"), (2, "成本／費用")] {
                    if ui.selectable_label(view == v, lab).clicked() {
                        view = v;
                    }
                }
            }
        });
        if view != self.cfg.money_view {
            self.cfg.money_view = view;
            self.cfg.save();
        }
        if view != 0 {
            if view == 1 {
                part_press = taxview::card(ui, "purchase_card", &whole, self.p_part, filtering);
            } else {
                nature_press = nature_table(ui, &base_nature, &l.amts, &self.finals, &self.pcf, dark);
            }
        }
        if let Some(p) = part_press {
            self.p_part = p;
        }
        if let Some((n, c)) = nature_press {
            match n {
                Some(n) => self.pcf.set_only("性質", [n.label().to_string()]),
                None => self.pcf.clear_col("性質"),
            }
            match c {
                Some(c) => self.pcf.set_only("判斷", [c.label().to_string()]),
                None => self.pcf.clear_col("判斷"),
            }
        }
        let fs = self.pcf.summary();
        ui.add(
            egui::Label::new(
                RichText::new(if fs.is_empty() {
                    format!("列出 {} 張　鍵盤：↑↓ 換張、空白鍵勾選、1 / 2 / 3 移動，全部快捷鍵按 F1", idx.len())
                } else {
                    format!("列出 {} 張　篩選：{fs}", idx.len())
                })
                .size(12.0)
                .weak(),
            )
            .truncate(),
        );
        if idx.is_empty() && !included.is_empty() {
            // filters or the search left nothing: say so and offer the way back
            let mut clear = false;
            ui.vertical_centered(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("沒有符合的發票").size(16.0).strong());
                ui.label(RichText::new("換個搜尋字，或把篩選清掉。").weak());
                ui.add_space(6.0);
                clear = ui.button(format!("{} 清除篩選和搜尋", ic::X)).clicked();
            });
            if clear {
                self.clear_purchase_filters();
            }
            return;
        }
        let mut bulk: Option<Cat> = None;
        let mut bulk_nature: Option<Nature> = None;
        let mut undo_nature = false;
        ui.horizontal_wrapped(|ui| {
            let n = self.ticked.iter().filter(|i| idx.contains(i)).count();
            if ui.small_button("全選").on_hover_text("勾選目前列出的全部發票").clicked() {
                self.ticked.extend(idx.iter().copied());
            }
            if ui.small_button("取消").clicked() {
                self.ticked.clear();
            }
            ui.label(format!("已勾 {n} 張，移到"));
            for c in Cat::ALL {
                let t = RichText::new(format!("{} {}", style::cat_icon(c), c.label())).color(style::cat_color(c, dark));
                if ui.add_enabled(n > 0, egui::Button::new(t)).clicked() {
                    bulk = Some(c);
                }
            }
            ui.separator();
            ui.label("性質改成");
            for nt in Nature::ALL {
                if ui.add_enabled(n > 0, egui::Button::new(nt.label())).on_hover_text("只改性質，可扣、不可扣、人工判斷不變").clicked() {
                    bulk_nature = Some(nt);
                }
            }
            if let Some((label, _)) = &self.nature_undo {
                if ui.button(format!("{} 復原", ic::ARROW_COUNTER_CLOCKWISE)).on_hover_text(format!("把剛才的「{label}」整批改回去")).clicked() {
                    undo_nature = true;
                }
            }
            ui.separator();
            ui.checkbox(&mut self.auto_next, "移動後跳下一張");
            if ui.checkbox(&mut self.cfg.learn, "移動時記住品名").on_hover_text("移到可扣或不可扣時，把品名記在這家客戶底下，下次直接套用").changed() {
                self.cfg.save();
            }
            if ui.checkbox(&mut self.cfg.also_combined, "另外匯出一個合併檔").on_hover_text("可扣、不可扣、人工判斷三個檔一定會匯出；勾了再多一個三類合在一起的檔").changed()
            {
                self.cfg.save();
            }
        });
        let mut click: Option<usize> = None;
        let mut tick_change: Vec<(usize, bool)> = Vec::new();
        let finals = &self.finals;
        let selected = self.selected;
        let ticked = &self.ticked;
        let mut scroll_to = None;
        if let (Some(s), true) = (selected, self.scroll_to_selected) {
            scroll_to = idx.iter().position(|&i| i == s);
            self.scroll_to_selected = false;
        }
        let narrow = selected.is_some() || ui.available_width() < 1100.0;
        egui::ScrollArea::horizontal().id_salt("purchase_hscroll").show(ui, |ui| {
            let mut tb = TableBuilder::new(ui)
                .id_salt("purchase_table_v8")
                .striped(true)
                .resizable(true)
                .sense(egui::Sense::click())
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::exact(26.0))
                .column(Column::auto().at_least(100.0))
                // 判斷 sits next to the number, so it stays in view with the detail pane open
                .column(Column::auto().at_least(96.0))
                .column(Column::auto().at_least(84.0))
                .column(Column::initial(if narrow { 120.0 } else { 170.0 }).at_least(80.0).clip(true))
                .column(Column::initial(if narrow { 120.0 } else { 170.0 }).at_least(80.0).clip(true))
                .columns(Column::auto().at_least(80.0), 2)
                .column(Column::auto().at_least(64.0))
                .column(Column::remainder().clip(true));
            if let Some(r) = scroll_to {
                tb = tb.scroll_to_row(r, Some(Align::Center));
            }
            let pcf = &mut self.pcf;
            let inc = &included;
            tb.header(28.0, |mut h| {
                h.col(|_| {});
                let vals_date = || colfilter::count_sorted(inc.iter().map(|&i| l.ds.invoices[i].date.get(..10).unwrap_or(&l.ds.invoices[i].date).to_string()));
                let vals_seller = || colfilter::count(inc.iter().map(|&i| l.ds.invoices[i].seller_name.clone()));
                let vals_cat = || colfilter::count(inc.iter().map(|&i| finals[i].cat.label().to_string()));
                let vals_nat = || colfilter::count(inc.iter().map(|&i| finals[i].nature.label().to_string()));
                let vals_note = || colfilter::count(inc.iter().map(|&i| colfilter::reason_kind(&l.judges[i].reason)));
                let vals_item = || colfilter::item_names(inc.iter().map(|&i| &l.ds.invoices[i]));
                let cols: [(&'static str, Option<&dyn Fn() -> Vec<(String, usize)>>); 9] = [
                    ("發票號碼", None),
                    ("判斷", Some(&vals_cat)),
                    ("日期", Some(&vals_date)),
                    ("賣方", Some(&vals_seller)),
                    ("品名", Some(&vals_item)),
                    ("銷售額", None),
                    ("稅額", None),
                    ("性質", Some(&vals_nat)),
                    ("備註", Some(&vals_note)),
                ];
                for (c, v) in cols {
                    h.col(|ui| pcf.header(ui, c, v));
                }
            })
            .body(|body| {
                body.rows(26.0, idx.len(), |mut row| {
                    let i = idx[row.index()];
                    let v = &l.ds.invoices[i];
                    let j = &l.judges[i];
                    let f = &finals[i];
                    row.set_selected(selected == Some(i));
                    row.col(|ui| {
                        let mut t = ticked.contains(&i);
                        if ui.checkbox(&mut t, "").changed() {
                            tick_change.push((i, t));
                        }
                    });
                    row.col(|ui| {
                        ui.monospace(&v.number);
                    });
                    row.col(|ui| {
                        style::cat_chip(ui, f.cat, f.moved);
                    });
                    row.col(|ui| {
                        ui.label(v.date.get(..10).unwrap_or(&v.date));
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(&v.seller_name).truncate()).on_hover_text(format!("{} {}", v.seller_id, v.seller_name));
                    });
                    row.col(|ui| {
                        // the item that decided the invoice, when there is one; else the first real item
                        let first = j.deciding.first().and_then(|&k| v.lines.get(k)).or_else(|| v.lines.iter().find(|x| x.amount > 0.0)).or(v.lines.first()).map(|x| x.name.as_str()).unwrap_or("");
                        if v.lines.len() > 1 {
                            ui.add(egui::Label::new(format!("{first}　等 {} 項", v.lines.len())).truncate()).on_hover_text(v.lines.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join("\n"));
                        } else {
                            ui.add(egui::Label::new(first).truncate()).on_hover_text(first);
                        }
                    });
                    for x in [v.sales_total, v.tax] {
                        row.col(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(fmt_money(x)));
                        });
                    }
                    row.col(|ui| {
                        ui.label(f.nature.label());
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(RichText::new(&j.reason).weak()).truncate()).on_hover_text(&j.reason);
                    });
                    if row.response().clicked() {
                        click = Some(i);
                    }
                });
            });
        });
        for (i, t) in tick_change {
            if t {
                self.ticked.insert(i);
            } else {
                self.ticked.remove(&i);
            }
        }
        if let Some(i) = click {
            self.selected = if self.selected == Some(i) { None } else { Some(i) };
        }
        if let Some(nt) = bulk_nature {
            let ids: Vec<usize> = self.ticked.iter().copied().filter(|i| idx.contains(i)).collect();
            self.set_nature_batch(&ids, nt);
        }
        if undo_nature {
            self.undo_nature_batch();
        }
        if let Some(c) = bulk {
            let ids: Vec<usize> = self.ticked.iter().copied().filter(|i| idx.contains(i)).collect();
            self.bulk_move(&ids, c);
            self.ticked.clear();
        }
        // keyboard: ↑↓ walk the list, Space ticks, Shift+↑↓ ticks a run,
        // 1/2/3 move the ticked invoices (or the current one when none is ticked), Esc closes the pane
        let typing = ui.ctx().memory(|m| m.focused().is_some());
        if !typing && !idx.is_empty() {
            let (up, down, esc, space, shift, k1, k2, k3) = ui.input(|i| {
                (
                    i.key_pressed(Key::ArrowUp),
                    i.key_pressed(Key::ArrowDown),
                    i.key_pressed(Key::Escape),
                    i.key_pressed(Key::Space),
                    i.modifiers.shift,
                    i.key_pressed(Key::Num1),
                    i.key_pressed(Key::Num2),
                    i.key_pressed(Key::Num3),
                )
            });
            let pos = self.selected.and_then(|s| idx.iter().position(|&i| i == s));
            if down || up {
                let next = match pos {
                    None => 0,
                    Some(p) if down => (p + 1).min(idx.len() - 1),
                    Some(p) => p.saturating_sub(1),
                };
                if shift {
                    if let Some(p) = pos {
                        self.ticked.insert(idx[p]);
                    }
                    self.ticked.insert(idx[next]);
                }
                self.selected = Some(idx[next]);
                self.scroll_to_selected = true;
            }
            if space {
                if let Some(s) = self.selected {
                    if !self.ticked.remove(&s) {
                        self.ticked.insert(s);
                    }
                }
            }
            if esc {
                self.selected = None;
            }
            let ticked_here: Vec<usize> = idx.iter().copied().filter(|i| self.ticked.contains(i)).collect();
            for (k, c) in [(k1, Cat::Yes), (k2, Cat::No), (k3, Cat::Manual)] {
                if !k {
                    continue;
                }
                if !ticked_here.is_empty() {
                    // the toast says how many moved
                    self.bulk_move(&ticked_here, c);
                    self.ticked.clear();
                } else if let Some(s) = self.selected {
                    self.move_and_next(s, Some(c), None);
                }
            }
        }
    }

    fn clear_purchase_filters(&mut self) {
        self.pcf.clear();
        self.p_part = None;
        self.p_search.clear();
        self.p_note.clear();
        self.p_moved_only = false;
        self.p_manual_line = false;
    }

    fn purchase_detail(&mut self, ui: &mut Ui, i: usize) {
        let dark = style::is_dark(ui);
        let Some(l) = &self.purchase_ds else { return };
        let Some(f) = self.finals.get(i).cloned() else {
            return;
        };
        let v = &l.ds.invoices[i];
        let j = &l.judges[i];
        let mut set_cat = None;
        let mut set_nat = None;
        let mut reset = false;
        let mut remember = false;
        let mut close = false;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&v.number).size(17.0).strong().monospace());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button(ic::X).on_hover_text("關閉（Esc）").clicked() {
                    close = true;
                }
            });
        });
        egui::ScrollArea::vertical().id_salt("pdetail_scroll").show(ui, |ui| {
            ui.label(RichText::new(format!("{}　{}", v.date, v.seller_name)).weak());
            ui.label(RichText::new(format!("賣方統編 {}", v.seller_id)).weak());
            if let Some(e) = self.db.as_ref().and_then(|d| d.get(&v.seller_id)) {
                let inds: Vec<String> = e.industries.iter().map(|(c, n)| format!("{c} {n}")).collect();
                ui.label(RichText::new(format!("{} 營業項目：{}", ic::BUILDINGS, if inds.is_empty() { "（無）".into() } else { inds.join("、") })).weak());
            }
            if !v.buyer_mark.is_empty() {
                ui.label(RichText::new(format!("{} 平台註記：{}", ic::TAG, v.buyer_mark)).italics());
            }
            ui.add_space(4.0);
            egui::Grid::new("pdetail_amt").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
                for (k, x) in [("銷售額", v.sales_total), ("稅額", v.tax), ("總計", v.total)] {
                    ui.label(RichText::new(k).weak());
                    ui.label(RichText::new(fmt_money(x)).strong());
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            ui.label(RichText::new("規則判斷").size(12.0).weak());
            ui.horizontal_wrapped(|ui| {
                style::cat_chip(ui, j.cat, false);
                ui.label(&j.reason);
            });
            ui.add_space(8.0);
            ui.label(RichText::new("移到（鍵盤 1 / 2 / 3）").size(12.0).weak());
            ui.horizontal(|ui| {
                for c in Cat::ALL {
                    let t = RichText::new(format!("{} {}", style::cat_icon(c), c.label())).color(style::cat_color(c, dark)).strong();
                    if ui.add(egui::Button::selectable(f.cat == c, t)).clicked() {
                        set_cat = Some(c);
                    }
                }
            });
            ui.label(RichText::new("性質").size(12.0).weak());
            ui.horizontal(|ui| {
                for n in Nature::ALL {
                    if ui.selectable_label(f.nature == n, n.label()).clicked() {
                        set_nat = Some(n);
                    }
                }
            });
            ui.horizontal(|ui| {
                if f.moved && ui.button(format!("{} 恢復規則判斷", ic::ARROW_COUNTER_CLOCKWISE)).clicked() {
                    reset = true;
                }
                if f.cat != Cat::Manual && ui.button(format!("{} 記住品名…", ic::BRAIN)).on_hover_text(format!("把這張的品名記成「{}」，只用在這家客戶", f.cat.label())).clicked()
                {
                    remember = true;
                }
            });
            if !j.account.is_empty() {
                ui.label(RichText::new(format!("建議科目：{}", j.account)).weak());
            }
            ui.add_space(8.0);
            ui.separator();
            // only an invoice with several items needs the deciding ones pointed out
            let deciding: &[usize] = if v.lines.len() > 1 { &j.deciding } else { &[] };
            ui.label(
                RichText::new(if deciding.is_empty() {
                    format!("明細 {} 項", v.lines.len())
                } else {
                    format!("明細 {} 項，決定結果的 {} 項排在最前面", v.lines.len(), deciding.len())
                })
                .size(12.0)
                .weak(),
            );
            // the items that decided the result first, then the rest in the file's order
            let order: Vec<usize> = deciding.iter().copied().chain((0..v.lines.len()).filter(|k| !deciding.contains(k))).collect();
            for k in order {
                let (x, lj) = (&v.lines[k], &j.lines[k]);
                let decides = deciding.contains(&k);
                let edge = if decides { egui::Stroke::new(1.5, style::cat_color(j.cat, dark)) } else { egui::Stroke::NONE };
                egui::Frame::new().fill(ui.visuals().faint_bg_color).stroke(edge).corner_radius(6.0).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(format!("{}.", x.seq)).weak());
                        ui.label(RichText::new(&x.name).strong());
                        if decides {
                            ui.label(RichText::new(format!("決定這張是{}", j.cat.label())).size(11.5).color(style::cat_color(j.cat, dark)));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{} × {} = {}", trim_num(x.qty), trim_num(x.price), trim_num(x.amount))).weak());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| match lj.cat {
                            Some(c) => {
                                style::cat_chip(ui, c, false);
                            }
                            None => {
                                ui.label(RichText::new("不判斷").weak());
                            }
                        });
                    });
                    ui.label(RichText::new(&lj.reason).size(12.0).weak());
                });
                ui.add_space(2.0);
            }
        });
        if close {
            self.selected = None;
        }
        if reset {
            self.reset_override(i);
        }
        if remember {
            self.offer_remember(i, f.cat, true);
        }
        if set_cat.is_some() || set_nat.is_some() {
            self.move_and_next(i, set_cat, set_nat);
        }
    }

    fn checks_tab(&mut self, ui: &mut Ui) {
        self.header(ui, ic::LIST_CHECKS, "檢核");
        if self.sales_ds.is_none() && self.purchase_ds.is_none() {
            style::empty_state(ui, ic::LIST_CHECKS, "還沒有資料可以檢核", "匯入銷項或進項檔後，這裡會列出金額、稅額、明細和號碼的問題。");
            // the way forward sits right under the message, not only in the corner
            ui.vertical_centered(|ui| {
                ui.add_space(10.0);
                if style::primary(ui, &format!("{} 匯入發票檔", ic::FILE_ARROW_DOWN)).clicked() {
                    self.pick_files();
                }
            });
            return;
        }
        let dark = style::is_dark(ui);
        let ok_col = style::cat_color(Cat::Yes, dark);
        // every issue of both files as (file slot 0 = 銷項 / 1 = 進項, issue index)
        let sets: [Option<&Loaded>; 2] = [self.sales_ds.as_ref(), self.purchase_ds.as_ref()];
        for l in sets.iter().flatten() {
            if l.issues.is_empty() {
                ui.label(RichText::new(format!("{} {}　{}：金額、稅額、明細加總、號碼都沒有發現問題", ic::CHECK_CIRCLE, l.ds.kind.label(), l.ds.file_name)).color(ok_col));
            }
        }
        let every: Vec<(usize, usize)> = sets.iter().enumerate().flat_map(|(s, l)| (0..l.map_or(0, |l| l.issues.len())).map(move |k| (s, k))).collect();
        if every.is_empty() {
            return;
        }
        let checked = &self.checked;
        let fp = |&(s, k): &(usize, usize)| sets[s].unwrap().fps[k].as_str();
        let done = |x: &(usize, usize)| checked.has(fp(x));
        let n_done = every.iter().filter(|x| done(x)).count();
        let n_open = every.len() - n_done;
        let mut view = self.check_view;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut view, 0, RichText::new(format!("{} 還沒看 {n_open}", ic::WARNING)).size(14.0));
            ui.selectable_value(&mut view, 1, RichText::new(format!("{} 看過沒問題 {n_done}", ic::CHECK)).size(14.0));
            ui.selectable_value(&mut view, 2, RichText::new(format!("全部 {}", every.len())).size(14.0));
        });
        if view == 0 && n_open == 0 {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("{} 每一筆都看過了，沒有要處理的。要回頭看，點「看過沒問題」。", ic::CHECK_CIRCLE)).color(ok_col));
        }
        let all: Vec<(usize, usize)> = every.iter().copied().filter(|x| view == 2 || (view == 1) == done(x)).collect();
        let issue = |&(s, k): &(usize, usize)| &sets[s].unwrap().issues[k];
        let inv = |s: usize, k: usize| issue(&(s, k)).idx.map(|i| &sets[s].unwrap().ds.invoices[i]);
        let other = |s: usize, k: usize| inv(s, k).map(|v| if s == 0 { format!("{} {}", v.buyer_id, v.buyer_name) } else { format!("{} {}", v.seller_id, v.seller_name) }).unwrap_or_default();
        let file_lab = |s: usize| if s == 0 { "銷項" } else { "進項" }.to_string();
        let finals = &self.finals;
        // the invoice's category now, for 進項 issues
        let cat_of = |s: usize, k: usize| {
            if s == 1 { issue(&(s, k)).idx.and_then(|i| finals.get(i)).map(|f| f.cat) } else { None }
        };
        let cat_lab = |s: usize, k: usize| cat_of(s, k).map(|c| c.label().to_string()).unwrap_or_default();
        let cf = &self.ccf;
        let mut rows: Vec<(usize, usize)> = all
            .iter()
            .copied()
            .filter(|&(s, k)| cf.keeps("檔案", &file_lab(s)) && cf.keeps("類別", issue(&(s, k)).kind) && cf.keeps("分類", &cat_lab(s, k)) && cf.keeps("對方", &other(s, k)))
            .collect();
        if let Some((col, desc)) = self.ccf.sort {
            rows.sort_by_cached_key(|&(s, k)| {
                let v = inv(s, k);
                match col {
                    "銷售額" => (v.map_or(0, |v| v.sales_total), String::new()),
                    "稅額" => (v.map_or(0, |v| v.tax), String::new()),
                    "總計" => (v.map_or(0, |v| v.total), String::new()),
                    "日期" => (0, v.map(|v| v.date.clone()).unwrap_or_default()),
                    "類別" => (0, issue(&(s, k)).kind.to_string()),
                    "分類" => (0, cat_lab(s, k)),
                    "對方" => (0, other(s, k)),
                    _ => (0, issue(&(s, k)).number.clone()),
                }
            });
            if desc {
                rows.reverse();
            }
        }
        // what is ticked among the rows on screen
        let ticked: Vec<(usize, usize)> = rows.iter().copied().filter(|x| self.check_ticked.contains(x)).collect();
        let t_open: Vec<String> = ticked.iter().filter(|x| !done(x)).map(|x| fp(x).to_string()).collect();
        let t_done: Vec<String> = ticked.iter().filter(|x| done(x)).map(|x| fp(x).to_string()).collect();
        let t_inv: Vec<usize> = {
            let mut v: Vec<usize> = ticked.iter().filter(|&&(s, _)| s == 1).filter_map(|x| issue(x).idx).collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let mut confirm: Option<(Vec<String>, bool)> = None;
        let mut undo = false;
        let mut tick_all: Option<bool> = None;
        let mut bulk: Option<Cat> = None;
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("全選").on_hover_text("勾選列出的每一筆").clicked() {
                tick_all = Some(true);
            }
            if ui.small_button("取消").clicked() {
                tick_all = Some(false);
            }
            ui.label(format!("已勾 {} 筆", ticked.len()));
            if ui
                .add_enabled(!t_open.is_empty(), egui::Button::new(format!("{} 看過沒問題", ic::CHECK)))
                .on_hover_text("這幾筆不再算在要處理的問題裡，下次匯入同一張也不會再跳出；金額變了才會")
                .clicked()
            {
                confirm = Some((t_open.clone(), true));
            }
            if ui.add_enabled(!t_done.is_empty(), egui::Button::new("改回還沒看")).clicked() {
                confirm = Some((t_done.clone(), false));
            }
            if let Some((label, _)) = &checked.undo {
                if ui.button(format!("{} 復原", ic::ARROW_COUNTER_CLOCKWISE)).on_hover_text(format!("把剛才的「{label}」改回去")).clicked() {
                    undo = true;
                }
            }
            if !t_inv.is_empty() {
                ui.separator();
                ui.label(format!("勾到的進項 {} 張移到", t_inv.len()));
                for c in Cat::ALL {
                    let t = RichText::new(format!("{} {}", style::cat_icon(c), c.label())).color(style::cat_color(c, dark));
                    if ui.button(t).on_hover_text("跟進項判斷頁的移動一樣").clicked() {
                        bulk = Some(c);
                    }
                }
            }
        });
        let fs = self.ccf.summary();
        ui.label(RichText::new(format!("列出 {} 筆{}　點一列看明細", rows.len(), if fs.is_empty() { String::new() } else { format!("（篩選：{fs}）") })).size(12.0).weak());
        let open = self.check_open;
        let mut click = None;
        let mut tick_change: Vec<((usize, usize), bool)> = Vec::new();
        let tset = &self.check_ticked;
        let ccf = &mut self.ccf;
        let weak = ui.visuals().weak_text_color();
        let table_h = if open.is_some() { (ui.available_height() * 0.45).max(160.0) } else { ui.available_height() };
        egui::ScrollArea::horizontal().id_salt("checks_hscroll").show(ui, |ui| {
            TableBuilder::new(ui)
                .id_salt("checks_table_v8")
                .striped(true)
                .resizable(true)
                .sense(egui::Sense::click())
                .max_scroll_height(table_h)
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::exact(26.0))
                .column(Column::auto().at_least(56.0))
                .column(Column::auto().at_least(100.0))
                .column(Column::auto().at_least(110.0))
                // 說明 right after the number, so the reason stays in view on a narrow screen
                .column(Column::initial(320.0).at_least(160.0).clip(true))
                .column(Column::auto().at_least(96.0))
                .column(Column::auto().at_least(84.0))
                .column(Column::initial(160.0).at_least(90.0).clip(true))
                .columns(Column::auto().at_least(80.0), 3)
                .header(28.0, |mut h| {
                    h.col(|_| {});
                    let vals_file = || colfilter::count(all.iter().map(|&(s, _)| file_lab(s)));
                    let vals_kind = || colfilter::count(all.iter().map(|x| issue(x).kind.to_string()));
                    let vals_cat = || colfilter::count(all.iter().map(|&(s, k)| cat_lab(s, k)));
                    let vals_other = || colfilter::count(all.iter().map(|&(s, k)| other(s, k)));
                    let cols: [(&'static str, Option<&dyn Fn() -> Vec<(String, usize)>>); 10] = [
                        ("檔案", Some(&vals_file)),
                        ("類別", Some(&vals_kind)),
                        ("發票號碼", None),
                        ("說明", None),
                        ("分類", Some(&vals_cat)),
                        ("日期", None),
                        ("對方", Some(&vals_other)),
                        ("銷售額", None),
                        ("稅額", None),
                        ("總計", None),
                    ];
                    for (c, v) in cols {
                        h.col(|ui| ccf.header(ui, c, v));
                    }
                })
                .body(|body| {
                    body.rows(26.0, rows.len(), |mut row| {
                        let x = rows[row.index()];
                        let (s, k) = x;
                        let is = issue(&x);
                        let v = inv(s, k);
                        let ok = done(&x);
                        row.set_selected(open == Some(x));
                        row.col(|ui| {
                            let mut t = tset.contains(&x);
                            if ui.checkbox(&mut t, "").changed() {
                                tick_change.push((x, t));
                            }
                        });
                        row.col(|ui| {
                            ui.label(file_lab(s));
                        });
                        row.col(|ui| {
                            if ok {
                                ui.label(RichText::new(format!("{} {}", ic::CHECK, is.kind)).color(weak)).on_hover_text("看過沒問題");
                            } else {
                                ui.label(RichText::new(format!("{} {}", ic::WARNING, is.kind)).color(ui.visuals().warn_fg_color));
                            }
                        });
                        row.col(|ui| {
                            ui.monospace(&is.number);
                        });
                        row.col(|ui| {
                            ui.add(egui::Label::new(&is.text).truncate()).on_hover_text(&is.text);
                        });
                        row.col(|ui| {
                            if let Some(c) = cat_of(s, k) {
                                style::cat_chip(ui, c, false);
                            }
                        });
                        row.col(|ui| {
                            // a gap has no invoice of its own: show the date of the one before it
                            let d = v.or_else(|| is.rel.first().map(|&i| &sets[s].unwrap().ds.invoices[i])).map(|v| v.date.get(..10).unwrap_or(&v.date)).unwrap_or("");
                            ui.label(d);
                        });
                        row.col(|ui| {
                            ui.add(egui::Label::new(other(s, k)).truncate());
                        });
                        for m in [v.map(|v| v.sales_total), v.map(|v| v.tax), v.map(|v| v.total)] {
                            row.col(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(m.map(fmt_money).unwrap_or_default()));
                            });
                        }
                        if row.response().clicked() {
                            click = Some(x);
                        }
                    });
                });
        });
        let rows_now = rows.clone();
        for (x, t) in tick_change {
            if t {
                self.check_ticked.insert(x);
            } else {
                self.check_ticked.remove(&x);
            }
        }
        match tick_all {
            Some(true) => self.check_ticked.extend(rows_now.iter().copied()),
            Some(false) => self.check_ticked.clear(),
            None => {}
        }
        view_change(&mut self.check_view, view, &mut self.check_ticked);
        if let Some((keys, on)) = confirm {
            self.confirm_checks(&keys, on);
            self.check_ticked.clear();
        }
        if undo {
            if let Some(label) = self.checked.undo() {
                self.save_checked();
                self.toast(format!("已復原：{label}"));
            }
        }
        if let Some(c) = bulk {
            self.bulk_move(&t_inv, c);
            self.check_ticked.clear();
        }
        if let Some(c) = click {
            self.check_open = if self.check_open == Some(c) { None } else { Some(c) };
        }
        let Some((s, k)) = self.check_open else {
            return;
        };
        let Some(l) = [self.sales_ds.as_ref(), self.purchase_ds.as_ref()][s] else {
            self.check_open = None;
            return;
        };
        let Some(is) = l.issues.get(k).cloned() else {
            self.check_open = None;
            return;
        };
        let key = l.fps[k].clone();
        let ok = self.checked.has(&key);
        let cur = if s == 1 { is.idx.and_then(|i| self.finals.get(i)).map(|f| f.cat) } else { None };
        let mut set_ok: Option<bool> = None;
        let mut move_to: Option<Cat> = None;
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{} {}", is.kind, is.number)).size(16.0).strong());
            if ok {
                ui.label(RichText::new(format!("{} 看過沒問題", ic::CHECK)).color(ok_col));
                if ui.button("改回還沒看").clicked() {
                    set_ok = Some(false);
                }
            } else if style::primary(ui, &format!("{} 看過沒問題", ic::CHECK)).on_hover_text("不再算在要處理的問題裡；金額變了會再出現").clicked() {
                set_ok = Some(true);
            }
            if let Some(c0) = cur {
                ui.separator();
                ui.label("這張現在是");
                style::cat_chip(ui, c0, false);
                ui.label("移到");
                for c in Cat::ALL {
                    let t = RichText::new(format!("{} {}", style::cat_icon(c), c.label())).color(style::cat_color(c, dark));
                    if ui.add(egui::Button::selectable(c == c0, t)).on_hover_text("跟進項判斷頁的移動一樣").clicked() && c != c0 {
                        move_to = Some(c);
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button(ic::X).on_hover_text("關閉明細").clicked() {
                    self.check_open = None;
                }
            });
        });
        ui.label(&is.text);
        let ds_kind = l.ds.kind;
        let show: Vec<(usize, Invoice)> = is.idx.into_iter().chain(is.rel.iter().copied()).map(|i| (i, l.ds.invoices[i].clone())).collect();
        egui::ScrollArea::vertical().id_salt("check_detail").show(ui, |ui| {
            if show.is_empty() {
                ui.label(RichText::new("這一項是整個檔案的提醒，沒有對應單一發票。").weak());
            }
            for (n, (_, v)) in show.iter().enumerate() {
                ui.add_space(6.0);
                if !is.rel.is_empty() {
                    ui.label(RichText::new(if v.number.as_str() < is.number.as_str() { "缺號前一張" } else { "缺號後一張" }).weak());
                }
                invoice_detail(ui, v, ds_kind, &format!("chk{s}_{k}_{n}"), &|_| false);
            }
        });
        if let Some(on) = set_ok {
            self.confirm_checks(&[key], on);
        }
        if let (Some(c), Some(i)) = (move_to, is.idx) {
            self.set_override(i, Some(c), None);
            self.toast(format!("{} 移到{}", is.number, c.label()));
        }
    }

    /// 看過沒問題 (on) or back to open, saved at once with one undo step.
    fn confirm_checks(&mut self, keys: &[String], on: bool) {
        let label = format!("{} 筆{}", keys.len(), if on { "看過沒問題" } else { "改回還沒看" });
        let n = self.checked.set(keys, on, label.clone());
        if n > 0 {
            self.save_checked();
            self.toast(label);
        }
    }

    fn save_checked(&mut self) {
        if let Err(e) = self.checked.save() {
            self.warn(format!("檢核確認存不進去：{e}"));
        }
    }

    /// Moves many 進項 invoices at once, the same way as on 進項判斷, and offers to remember the names.
    fn bulk_move(&mut self, ids: &[usize], c: Cat) {
        let before: Vec<Option<Cat>> = ids.iter().map(|&i| self.finals.get(i).map(|f| f.cat)).collect();
        for &i in ids {
            self.put_override(i, Some(c), None);
        }
        // one save for the whole batch, not one per invoice
        self.save_overrides();
        self.refresh_finals();
        self.toast(format!("{} 張移到{}", ids.len(), c.label()));
        if self.cfg.learn {
            let moved: Vec<usize> = ids.iter().zip(&before).filter(|(_, b)| **b != Some(c)).map(|(&i, _)| i).collect();
            self.offer_remember_bulk(&moved, c);
        }
    }

    fn bizdb_tab(&mut self, ui: &mut Ui) {
        self.header(ui, ic::BUILDINGS, "統編查詢");
        match (&self.db, &self.db_rx) {
            (_, Some(_)) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("讀取中… {} 筆", fmt_money(self.db_progress as i64)));
                });
            }
            (Some(d), None) => {
                ui.label(format!("已有 {} 筆公司與行號。來源：{}", fmt_money(d.len() as i64), d.source));
            }
            (None, None) => {}
        }
        if self.db.is_none() && self.db_rx.is_none() {
            // nothing to search yet: say what it is for and how to get it, with the one button
            style::empty_state(ui, ic::BUILDINGS, "還沒有統編資料庫", "匯入一次財政部的稅籍登記檔，之後離線就能用統編或名稱查公司，進項判斷也會參考賣方的營業項目。");
        }
        ui.label("資料來源是財政部財政資訊中心的「全國營業(稅籍)登記資料集」，政府資料開放平臺可以免費下載 CSV 或 ZIP。在能上網的電腦下載後帶過來匯入一次，之後完全離線查詢；想更新時再匯入新檔。");
        if ui.add_enabled(self.db_rx.is_none(), egui::Button::new(format!("{} 匯入稅籍登記 CSV / ZIP", ic::DATABASE))).clicked() {
            let mut d = rfd::FileDialog::new().add_filter("稅籍登記資料", &["csv", "zip"]);
            if let Some(dir) = &self.cfg.last_dir {
                d = d.set_directory(dir);
            }
            if let Some(p) = d.pick_file() {
                self.import_path(&p);
            }
        }
        let shown = if bizdb_path().exists() { bizdb_path() } else { bundled_bizdb().unwrap_or_else(bizdb_path) };
        ui.label(RichText::new(format!("資料庫檔：{}", shown.display())).size(12.0).weak());
        let Some(db) = self.db.clone() else { return };
        ui.separator();
        ui.add(egui::TextEdit::singleline(&mut self.db_query).id_salt("db_query").hint_text(format!("{} 統編或名稱", ic::MAGNIFYING_GLASS)).desired_width(320.0));
        let q = self.db_query.trim().to_string();
        if self.db_hits.0 != q {
            // search once per new query, not every frame
            let hits = db.search(&q, 200).into_iter().map(|e| (e.id.clone(), e.name.to_string(), e.industries.iter().map(|(c, n)| format!("{c} {n}")).collect::<Vec<_>>().join("、"))).collect();
            self.db_hits = (q.clone(), hits);
        }
        if !q.is_empty() {
            let n = self.db_hits.1.len();
            ui.label(RichText::new(format!("{n} 筆{}", if n >= 200 { "（只列前 200 筆）" } else { "" })).weak());
        }
        let hits = &self.db_hits.1;
        TableBuilder::new(ui)
            .id_salt("db_table")
            .striped(true)
            .resizable(true)
            .column(Column::auto().at_least(90.0))
            .column(Column::initial(300.0).clip(true))
            .column(Column::remainder().clip(true))
            .header(26.0, |mut h| {
                for t in ["統編", "名稱", "營業項目"] {
                    h.col(|ui| {
                        ui.strong(t);
                    });
                }
            })
            .body(|body| {
                body.rows(24.0, hits.len(), |mut row| {
                    let (id, name, inds) = &hits[row.index()];
                    row.col(|ui| {
                        ui.monospace(id);
                    });
                    row.col(|ui| {
                        ui.label(name);
                    });
                    row.col(|ui| {
                        ui.label(inds);
                    });
                });
            });
    }

    fn rules_tab(&mut self, ui: &mut Ui) {
        self.header(ui, ic::SLIDERS_HORIZONTAL, "判斷規則");
        let mut apply = false;
        let mut reset = false;
        ui.horizontal(|ui| {
            if style::primary(ui, &format!("{} 套用並存檔", ic::FLOPPY_DISK)).clicked() {
                apply = true;
            }
            if ui.button(format!("{} 恢復預設規則", ic::ARROW_COUNTER_CLOCKWISE)).clicked() {
                reset = true;
            }
            if self.rule_text != RuleText::from(&self.rules) || self.rules_conflict != self.rules.mark_conflict_to_manual {
                ui.label(RichText::new(format!("{} 有修改還沒存，按「套用並存檔」才會生效", ic::WARNING)).color(ui.visuals().warn_fg_color));
            } else {
                ui.label(RichText::new(format!("存在 {}", rules_path().display())).size(12.0).weak());
            }
        });
        ui.label(RichText::new("每行一條：關鍵字 | 原因 | 建議科目。順序：記住的品名 → 品名不可扣 → 品名人工 → 品名可扣 → 查賣方行業（不可扣 → 人工 → 可扣）→ 都沒對到就人工判斷。").size(12.0).weak());
        self.learned_section(ui);
        ui.add_space(6.0);
        egui::ScrollArea::vertical().id_salt("rules_scroll").show(ui, |ui| {
            let t = &mut self.rule_text;
            let area = |ui: &mut Ui, title: &str, s: &mut String, rows: usize| {
                let n = s.lines().filter(|l| !l.trim().is_empty()).count();
                let words = s.split_whitespace().count();
                let shown = if title.contains("空格分開") { format!("{title}　{words} 個字") } else { format!("{title}　{n} 條") };
                egui::CollapsingHeader::new(shown).id_salt(title).show(ui, |ui| {
                    ui.add(egui::TextEdit::multiline(s).desired_rows(rows).desired_width(f32::INFINITY).code_editor());
                });
            };
            area(ui, "品名：不可扣", &mut t.item_no, 12);
            area(ui, "品名：人工判斷", &mut t.item_manual, 6);
            area(ui, "品名：可扣", &mut t.item_yes, 12);
            area(ui, "品名太模糊的字（空格分開）", &mut t.vague, 2);
            area(ui, "賣方行業或名稱：不可扣", &mut t.seller_no, 8);
            area(ui, "賣方行業或名稱：人工判斷", &mut t.seller_manual, 6);
            area(ui, "賣方行業或名稱：可扣", &mut t.seller_yes, 8);
            area(ui, "算成本的品名字（空格分開，其餘算費用）", &mut t.cost, 2);
            ui.horizontal(|ui| {
                ui.label("單一品項未稅金額達");
                ui.add(egui::TextEdit::singleline(&mut t.threshold).desired_width(80.0));
                ui.label("元，標成可能是固定資產（勞務、租金等服務不算）");
            });
            ui.checkbox(&mut self.rules_conflict, "平台已註記「得抵扣」但規則判不可扣時，改列人工判斷（取消勾選就直接列不可扣）");
        });
        if reset {
            self.rules = Rules::default();
            self.rule_text = RuleText::from(&self.rules);
            self.rules_conflict = self.rules.mark_conflict_to_manual;
            if let Err(e) = self.rules.save() {
                self.warn(format!("判斷規則存不進去：{e}"));
            }
            self.recompute();
            self.toast("已恢復預設規則");
        }
        if apply {
            let t = &self.rule_text;
            let words = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
            self.rules = Rules {
                item_no: rules::from_text(&t.item_no),
                item_manual: rules::from_text(&t.item_manual),
                item_yes: rules::from_text(&t.item_yes),
                vague: words(&t.vague),
                seller_no: rules::from_text(&t.seller_no),
                seller_manual: rules::from_text(&t.seller_manual),
                seller_yes: rules::from_text(&t.seller_yes),
                cost: words(&t.cost),
                asset_threshold: t.threshold.trim().parse().unwrap_or(80_000),
                mark_conflict_to_manual: self.rules_conflict,
            };
            match self.rules.save() {
                Ok(()) => self.toast("規則已套用並存檔"),
                Err(e) => self.warn(format!("規則已套用，但存檔失敗：{e}")),
            }
            self.recompute();
        }
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            let p = f.path().to_path_buf();
            if !p.as_os_str().is_empty() {
                self.import_path(&p);
            }
        }
        let (open, exp, help) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::COMMAND, Key::O), i.consume_key(egui::Modifiers::COMMAND, Key::E), i.consume_key(egui::Modifiers::NONE, Key::F1)));
        if help {
            self.show_keys = !self.show_keys;
        }
        if open {
            self.pick_files();
        }
        if exp {
            self.export();
        }
    }

    fn drop_overlay(&self, ctx: &egui::Context) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if !hovering {
            return;
        }
        let screen = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("eid-drop")));
        let dark = ctx.global_style().visuals.dark_mode;
        let acc = style::accent(dark);
        painter.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(if dark { 140 } else { 70 }));
        let r = egui::Rect::from_center_size(screen.center(), egui::vec2(420.0, 150.0));
        painter.rect(r, 14.0, ctx.global_style().visuals.window_fill, egui::Stroke::new(2.0, acc), egui::StrokeKind::Inside);
        painter.text(r.center() - egui::vec2(0.0, 22.0), egui::Align2::CENTER_CENTER, ic::FILE_ARROW_DOWN, egui::FontId::proportional(34.0), acc);
        painter.text(r.center() + egui::vec2(0.0, 24.0), egui::Align2::CENTER_CENTER, "放開以匯入發票檔或統編資料", egui::FontId::proportional(17.0), ctx.global_style().visuals.text_color());
    }
}

/// The line that says a filter is on: what the figures are of, what is filtered, and a button
/// that clears every filter. Returns true when it is pressed.
fn filter_banner(ui: &mut Ui, head: &str, what: &str) -> bool {
    let acc = style::accent(style::is_dark(ui));
    let mut clear = false;
    egui::Frame::new().fill(acc.gamma_multiply(0.10)).corner_radius(8.0).inner_margin(egui::Margin::symmetric(10, 5)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} {head}", ic::FUNNEL)).color(acc).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                clear = ui.button(format!("{} 清除篩選", ic::X)).on_hover_text("顯示全部發票，上面的數字回到全部").clicked();
                if !what.is_empty() {
                    ui.add(egui::Label::new(RichText::new(what).size(12.5).weak()).truncate()).on_hover_text(what);
                }
            });
        });
    });
    ui.add_space(4.0);
    clear
}

/// 進項 應稅未稅 by 性質 (rows) and 判斷 (columns), with counts; any cell can be pressed to filter
/// the list to it. The 合計 row equals the 課稅別 card's 應稅未稅. 零稅率 and 免稅 get a column of
/// their own when there are any.
fn nature_table(ui: &mut Ui, included: &[usize], amts: &[sales::SalesCalc], finals: &[FinalRow], cf: &colfilter::ColFilters, dark: bool) -> Option<(Option<Nature>, Option<Cat>)> {
    let mut press = None;
    let mut cell = [[(0usize, 0i64); 4]; 4]; // [nature or 合計][cat or 合計]
    let mut other = [(0usize, 0i64); 4]; // 零稅率 + 免稅 per nature
    for &i in included {
        let a = &amts[i];
        let n = Nature::ALL.iter().position(|&x| x == finals[i].nature).unwrap_or(0);
        let c = Cat::ALL.iter().position(|&x| x == finals[i].cat).unwrap_or(0);
        let taxable = taxview::Part::Taxable.has(a) as usize;
        for (r, k) in [(n, c), (n, 3), (3, c), (3, 3)] {
            cell[r][k].0 += taxable;
            cell[r][k].1 += a.untaxed;
        }
        if a.zero_rated != 0 || a.exempt != 0 {
            for r in [n, 3] {
                other[r].0 += 1;
                other[r].1 += a.zero_rated + a.exempt;
            }
        }
    }
    let show_other = other[3].0 > 0;
    let weak = ui.visuals().weak_text_color();
    let now_n = cf.only_one("性質").map(str::to_string);
    let now_c = cf.only_one("判斷").map(str::to_string);
    egui::Frame::group(ui.style()).corner_radius(10.0).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.label(RichText::new("成本、費用、固定資產的應稅未稅").strong());
        ui.label(RichText::new("未稅＝應稅銷售額，不含稅額；零稅率、免稅另列。按一格只看那些發票。").size(12.0).color(weak));
        ui.add_space(2.0);
        egui::Grid::new("nature_table").num_columns(if show_other { 6 } else { 5 }).spacing([12.0, 2.0]).show(ui, |ui| {
            ui.label("");
            for c in Cat::ALL {
                num_cell(ui, RichText::new(c.label()).size(12.0).color(style::cat_color(c, dark)));
            }
            num_cell(ui, RichText::new("合計").size(12.0).color(weak));
            if show_other {
                num_cell(ui, RichText::new("零稅率＋免稅").size(12.0).color(weak));
            }
            ui.end_row();
            for r in 0..4 {
                let nature = Nature::ALL.get(r).copied();
                let name = nature.map(|n| n.label()).unwrap_or("合計");
                ui.label(if nature.is_some() { RichText::new(name) } else { RichText::new(name).strong() });
                for k in 0..4 {
                    let cat = Cat::ALL.get(k).copied();
                    let (n, v) = cell[r][k];
                    let on = now_n.as_deref() == nature.map(|x| x.label()) && now_c.as_deref() == cat.map(|x| x.label()) && (nature.is_some() || cat.is_some());
                    // an empty cell is a quiet dash, so the figures that exist stand out
                    let t = if n == 0 && v == 0 {
                        RichText::new("—").color(weak)
                    } else {
                        let text = format!("{}　{} 張", fmt_money(v), n);
                        if nature.is_none() || cat.is_none() { RichText::new(text).strong() } else { RichText::new(text) }
                    };
                    let label = format!("{}{}", name, cat.map(|c| c.label()).unwrap_or("合計"));
                    let resp = ui.allocate_ui_with_layout(egui::vec2(128.0, 20.0), Layout::right_to_left(Align::Center), |ui| ui.selectable_label(on, t)).inner;
                    if style::named(resp.on_hover_text(format!("只看{}", label)), &format!("只看{label}")).clicked() {
                        press = Some(if on { (None, None) } else { (nature, cat) });
                    }
                }
                if show_other {
                    let (n, v) = other[r];
                    num_cell(ui, RichText::new(if n > 0 { format!("{}　{} 張", fmt_money(v), n) } else { "—".into() }).color(weak));
                }
                ui.end_row();
            }
        });
    });
    press
}

fn num_cell(ui: &mut Ui, t: RichText) {
    num_cell_w(ui, t, 100.0);
}

/// A right-aligned cell at least `min` wide, wider when the text needs it (never overlapping).
fn num_cell_w(ui: &mut Ui, t: RichText, min: f32) {
    let g = egui::WidgetText::from(t.clone()).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body);
    let w = (g.size().x + 2.0).max(min);
    ui.allocate_ui_with_layout(egui::vec2(w, 20.0), Layout::right_to_left(Align::Center), |ui| ui.label(t));
}

fn trim_num(x: f64) -> String {
    if x.fract() == 0.0 { fmt_money(x as i64) } else { format!("{x}") }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame_ui(ui);
    }
}

impl App {
    /// One frame of the whole window; tests drive it directly with made-up input.
    pub fn frame_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        #[cfg(feature = "soak")]
        self.soak_step(&ctx);
        if ctx.input(|i| i.viewport().close_requested()) {
            let (inner, maxed) = ctx.input(|i| (i.viewport().inner_rect, i.viewport().maximized.unwrap_or(false)));
            self.cfg.window_maximized = maxed;
            if let (Some(r), false) = (inner, maxed) {
                let z = ctx.zoom_factor();
                if r.width() * z >= 640.0 && r.height() * z >= 400.0 {
                    self.cfg.window_size = Some([r.width() * z, r.height() * z]);
                }
            }
            self.cfg.zoom = ctx.zoom_factor();
            self.cfg.save();
        }
        self.poll_db(&ctx);
        self.handle_input(&ctx);
        egui::Panel::left("nav").resizable(false).exact_size(208.0).show(ui, |ui| self.nav(ui));
        // the invoice detail pane sits on the right while an invoice is selected
        let sel = if self.tab == Tab::Purchase && self.purchase_ds.is_some() { self.selected } else { None };
        let mut open = sel.is_some();
        egui::Panel::right("pdetail").resizable(true).default_size(400.0).size_range(320.0..=720.0).show_collapsible(ui, &mut open, |ui| {
            if let Some(i) = sel {
                self.purchase_detail(ui, i);
            }
        });
        let ssel = if self.tab == Tab::Sales && self.sales_ds.is_some() { self.s_selected } else { None };
        let mut sopen = ssel.is_some();
        egui::Panel::right("sdetail_panel").resizable(true).default_size(420.0).size_range(320.0..=720.0).show_collapsible(ui, &mut sopen, |ui| {
            if let Some(i) = ssel {
                self.sales_detail(ui, i);
            }
        });
        egui::CentralPanel::default_margins().show(ui, |ui| match self.tab {
            Tab::Sales => self.sales_tab(ui),
            Tab::Purchase => self.purchase_tab(ui),
            Tab::Checks => self.checks_tab(ui),
            Tab::Covers => self.covers_tab(ui),
            Tab::Clients => self.clients_tab(ui),
            Tab::BizDb => self.bizdb_tab(ui),
            Tab::Rules => self.rules_tab(ui),
        });
        self.remember_dialog(&ctx);
        self.export_done_dialog(&ctx);
        self.keys_window(&ctx);
        style::show_toasts(&ctx, &mut self.toasts);
        self.drop_overlay(&ctx);
    }
}

/// An invoice's header fields, the sums the checks compare, and its 明細 lines.
fn invoice_detail(ui: &mut Ui, v: &crate::model::Invoice, kind: Kind, salt: &str, mark: &dyn Fn(&str) -> bool) {
    let b2c = crate::tin::is_b2c_buyer(&v.buyer_id);
    // two pairs to a row when there is room, else one, so a narrow pane doesn't widen itself
    let two = ui.available_width() > 600.0;
    egui::Grid::new(format!("{salt}_head")).num_columns(4).spacing([14.0, 3.0]).show(ui, |ui| {
        let kv = |ui: &mut Ui, k: &str, val: String| {
            ui.label(RichText::new(k).weak());
            ui.label(val);
            if !two {
                ui.end_row();
            }
        };
        kv(ui, "發票號碼", v.number.clone());
        kv(ui, "狀態", v.status.clone());
        if two {
            ui.end_row();
        }
        kv(ui, "日期", v.date.clone());
        kv(ui, "買受人註記", v.buyer_mark.clone());
        if two {
            ui.end_row();
        }
        kv(ui, "買方", format!("{} {}", v.buyer_id, v.buyer_name));
        kv(ui, "賣方", format!("{} {}", v.seller_id, v.seller_name));
        if two {
            ui.end_row();
        }
        kv(ui, "應稅銷售額", fmt_money(v.taxable));
        kv(ui, "零稅 / 免稅", format!("{} / {}", fmt_money(v.zero_rated), fmt_money(v.exempt)));
        if two {
            ui.end_row();
        }
        kv(ui, "銷售額合計", fmt_money(v.sales_total));
        kv(ui, "應稅+零稅+免稅", fmt_money(v.taxable + v.zero_rated + v.exempt));
        if two {
            ui.end_row();
        }
        kv(ui, "營業稅", fmt_money(v.tax));
        kv(ui, "應稅×5%", if b2c && kind == Kind::Sales { "B2C 含稅，不比對".into() } else { fmt_money(crate::model::round_div(v.taxable * 5, 100)) });
        if two {
            ui.end_row();
        }
        kv(ui, "總計", fmt_money(v.total));
        kv(ui, "銷售額+稅額", fmt_money(v.sales_total + v.tax));
        if two {
            ui.end_row();
        }
    });
    if v.lines.is_empty() {
        ui.label(RichText::new("沒有明細").weak());
        return;
    }
    ui.add_space(4.0);
    let mut run = 0.0;
    let acc = style::accent(style::is_dark(ui));
    let any_unit = v.lines.iter().any(|x| !x.unit.trim().is_empty());
    let any_note = v.lines.iter().any(|x| !x.note.trim().is_empty());
    let any_mark = v.lines.iter().any(|x| mark(&x.name));
    egui::Grid::new(format!("{salt}_lines")).striped(true).num_columns(8).spacing([12.0, 3.0]).show(ui, |ui| {
        let mut heads = vec!["#", "品名", "數量"];
        if any_unit {
            heads.push("單位");
        }
        heads.extend(["單價", "金額", "累計"]);
        if any_note {
            heads.push("備註");
        }
        for h in heads {
            ui.label(RichText::new(h).strong());
        }
        ui.end_row();
        for (n, x) in v.lines.iter().enumerate() {
            run += x.amount;
            let hit = mark(&x.name);
            ui.label(if hit { RichText::new(format!("{} {}", ic::ARROW_RIGHT, n + 1)).color(acc).strong() } else { RichText::new((n + 1).to_string()) });
            let name = RichText::new(colfilter::short(&x.name, 40));
            ui.label(if hit { name.color(acc).strong() } else { name }).on_hover_text(&x.name);
            ui.label(trim_num(x.qty));
            if any_unit {
                ui.label(&x.unit);
            }
            ui.label(trim_num(x.price));
            ui.label(trim_num(x.amount));
            ui.label(trim_num(run));
            if any_note {
                ui.label(colfilter::short(&x.note, 24)).on_hover_text(&x.note);
            }
            ui.end_row();
        }
    });
    if any_mark {
        ui.label(RichText::new(format!("{} 標出的是對到篩選或搜尋的品項", ic::ARROW_RIGHT)).size(12.0).color(acc));
    }
    ui.label(RichText::new(format!("明細加總 {}，銷售額合計 {}，總計 {}", trim_num(run), fmt_money(v.sales_total), fmt_money(v.total))).weak());
}

/// Switching between 還沒看 / 看過沒問題 / 全部 drops the ticks, so nothing hidden stays ticked.
fn view_change(cur: &mut u8, new: u8, ticked: &mut HashSet<(usize, usize)>) {
    if *cur != new {
        *cur = new;
        ticked.clear();
    }
}

#[cfg(test)]
mod explorer_tests {
    use super::explorer_arg;
    #[test]
    fn quoting() {
        assert_eq!(explorer_arg(r"D:\"), r#""D:\\""#);
        assert_eq!(explorer_arg(r"C:\報表\甲,乙 資料夾"), r#""C:\報表\甲,乙 資料夾""#);
        assert_eq!(explorer_arg(r"\\server\share\"), r#""\\server\share\\""#);
        assert_eq!(explorer_arg(r#"C:\a"b"#), r#""C:\ab""#);
    }
}
