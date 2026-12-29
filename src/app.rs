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
mod checks;
mod clients;
mod colfilter;
mod covers;
mod data_pages;
mod learn;
mod purchase_page;
mod sales_page;
mod shell;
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

enum ImportMsg {
    Reading(String),
    Read(PathBuf, Result<Dataset, String>),
}

struct ImportJob {
    rx: Receiver<ImportMsg>,
    total: usize,
    done: usize,
    current: String,
    /// every file of this import, in order (to name the ones that never came back)
    names: Vec<String>,
    /// files read so far; they are applied together once all are in, so no page ever sees half an import
    got: Vec<(PathBuf, Result<Dataset, String>)>,
}

impl ImportJob {
    fn label(&self) -> String {
        if self.total > 1 { format!("正在讀取「{}」（{}／{}）", self.current, (self.done + 1).min(self.total), self.total) } else { format!("正在讀取「{}」", self.current) }
    }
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
    show_settings: bool,
    /// 判斷規則 page: a 品名 and 賣方 to try
    rule_try: (String, String),
    /// the page's own figures, shown at the right of the status bar
    status_right: String,
    /// invoice files being read in the background, and files waiting for it
    import_job: Option<ImportJob>,
    import_queue: Vec<PathBuf>,
    /// bumped whenever the data, the judgments or a manual change move; cached page views compare it
    data_gen: u64,
    finals: Vec<FinalRow>,
    rules: Rules,
    rule_text: RuleText,
    rules_conflict: bool,
    db: Option<Arc<BizDb>>,
    db_rx: Option<Receiver<DbMsg>>,
    db_progress: usize,
    db_query: String,
    /// the cover figures of the files loaded now, keyed by data_gen and 主體
    cover_now: Option<(String, Option<crate::cover::CoverEntry>)>,
    /// a text box had focus on the 進項 page last frame
    p_focus_prev: bool,
    /// the query and when it last changed, so a name search waits for a pause in typing
    db_typed: (String, Instant),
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
    p_view: purchase_page::PurchaseView,
    s_view: sales_page::SalesView,
    /// 檢核: (key, rows, the view's rows before column filters, open, confirmed) until the data, a filter or the view changes
    c_view: (String, Vec<(usize, usize)>, Vec<(usize, usize)>, usize, usize),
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
        let font_missing = crate::fonts::install(ctx, cfg.font_path.as_deref()).is_none();
        style::apply(ctx, cfg.dark);
        style::set_motion(ctx, !cfg.reduce_motion);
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
            show_settings: false,
            rule_try: Default::default(),
            status_right: String::new(),
            import_job: None,
            import_queue: Vec::new(),
            data_gen: 0,
            finals: Vec::new(),
            db: None,
            db_rx: None,
            db_progress: 0,
            db_query: String::new(),
            cover_now: None,
            p_focus_prev: false,
            db_typed: (String::new(), Instant::now()),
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
            p_view: Default::default(),
            s_view: Default::default(),
            c_view: Default::default(),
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
        // files given on the command line are read in the background, so the window opens at once
        app.import_files(files);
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
        let mut dead = false;
        loop {
            match rx.try_recv() {
                Ok(DbMsg::Progress(n)) => self.db_progress = n,
                Ok(DbMsg::Done(r, imported)) => done = Some((r, imported)),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    dead = done.is_none();
                    break;
                }
            }
        }
        if dead {
            // the reader stopped without an answer: say so, and let him try again
            self.db_rx = None;
            self.warn("統編資料庫讀取時程式出錯，沒有載入；可以再匯入一次".to_string());
            return;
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

    /// Every cached list and sum is rebuilt on the next frame.
    fn views_dirty(&mut self) {
        self.data_gen = self.data_gen.wrapping_add(1);
    }

    fn refresh_finals(&mut self) {
        self.views_dirty();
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

    /// Reads one file now (tests and the 統編資料庫 page use it); the window uses [`App::import_files`].
    fn import_path(&mut self, p: &Path) {
        if self.import_bizdb(p) {
            return;
        }
        let r = import::read_file(p, &self.subject());
        self.apply_read(p, r);
        self.recompute();
    }

    /// A .csv or .zip is the 統編資料庫 source: read it in the background. Returns false for anything else.
    fn import_bizdb(&mut self, p: &Path) -> bool {
        let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let lower = name.to_lowercase();
        if !(lower.ends_with(".csv") || lower.ends_with(".zip")) {
            return false;
        }
        if self.db_rx.is_some() {
            self.warn("統編資料庫還在讀取，等它好了再匯入");
            return true;
        }
        self.toast(format!("正在匯入統編資料庫「{name}」…"));
        self.load_db_in_background(p.to_path_buf(), true);
        self.tab = Tab::BizDb;
        true
    }

    /// Reads invoice files on a background thread, one after another; the window stays usable and the
    /// status bar shows which file is being read. Files dropped meanwhile wait their turn.
    fn import_files(&mut self, files: Vec<PathBuf>) {
        let mut xl = Vec::new();
        for f in files {
            if !self.import_bizdb(&f) {
                xl.push(f);
            }
        }
        if xl.is_empty() {
            return;
        }
        if self.import_job.is_some() {
            self.import_queue.extend(xl);
            return;
        }
        let (tx, rx) = channel();
        let subject = self.subject();
        let total = xl.len();
        let first = xl.first().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let names: Vec<String> = xl.iter().map(|f| f.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()).collect();
        std::thread::spawn(move || {
            for f in xl {
                let name = f.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                if tx.send(ImportMsg::Reading(name)).is_err() {
                    return;
                }
                // a reader library that breaks on an odd file must not take the rest of the import with it
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| import::read_file(&f, &subject))).unwrap_or_else(|_| Err("讀這個檔時程式出錯，這個檔沒有匯入".to_string()));
                if tx.send(ImportMsg::Read(f, r)).is_err() {
                    return;
                }
            }
        });
        self.import_job = Some(ImportJob { rx, total, done: 0, current: first, names, got: Vec::new() });
    }

    /// Takes what the background reader has finished, in order; recomputes once when all are in.
    fn poll_import(&mut self, ctx: &egui::Context) {
        let Some(job) = &mut self.import_job else { return };
        let mut finished = false;
        loop {
            match job.rx.try_recv() {
                Ok(ImportMsg::Reading(n)) => job.current = n,
                Ok(ImportMsg::Read(p, r)) => {
                    job.done += 1;
                    job.got.push((p, r));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    finished = true;
                    break;
                }
            }
        }
        if finished {
            let Some(job) = self.import_job.take() else { return };
            let lost: Vec<String> = job.names.iter().skip(job.done).cloned().collect();
            for (p, r) in job.got {
                self.apply_read(&p, r);
            }
            if !lost.is_empty() {
                self.warn(format!("這些檔沒有讀完，沒有匯入：{}", lost.join("、")));
            }
            self.recompute();
            let next = std::mem::take(&mut self.import_queue);
            self.import_files(next);
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// What used to follow reading a file: pick the 主體, split a mixed file, merge with what is loaded.
    /// The caller recomputes the judgments afterwards.
    fn apply_read(&mut self, p: &Path, r: Result<Dataset, String>) {
        let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let subject = self.subject();
        match r {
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
            self.import_files(files);
        }
    }

    fn set_override(&mut self, i: usize, cat: Option<Cat>, nature: Option<Nature>) {
        let before = self.finals.get(i).map(|f| f.cat);
        self.set_override_only(i, cat, nature);
        if let Some(c) = cat
            && self.cfg.learn
            && before != Some(c)
        {
            self.offer_remember(i, c, false);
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
        if self.auto_next
            && cat.is_some()
            && self.selected == Some(i)
            && let Some(p) = pos
        {
            let next = self.last_idx.get(p + 1).or_else(|| if p > 0 { self.last_idx.get(p - 1) } else { None }).copied();
            self.selected = next;
            self.scroll_to_selected = true;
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
        if self.import_job.is_some() {
            self.warn("還在讀檔，讀完再匯出");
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
        self.poll_import(&ctx);
        self.handle_input(&ctx);
        let bar = |fill| egui::Frame::new().fill(fill).inner_margin(egui::Margin::ZERO);
        let (surface, side) = (ui.visuals().window_fill, ui.visuals().faint_bg_color);
        egui::Panel::top("topbar").exact_size(style::tok::TOPBAR).frame(bar(surface)).show(ui, |ui| self.topbar(ui));
        egui::Panel::bottom("statusbar").exact_size(style::tok::STATUS).frame(bar(side)).show(ui, |ui| self.statusbar(ui));
        egui::Panel::left("nav").resizable(false).exact_size(style::tok::NAV).frame(bar(side)).show(ui, |ui| self.nav(ui));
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
        // the status bar shows what the page set last frame; a change asks for one more frame
        let status_before = std::mem::take(&mut self.status_right);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(ui.visuals().panel_fill).inner_margin(egui::Margin { left: 16, right: 16, top: 10, bottom: 0 })).show(ui, |ui| match self.tab {
            Tab::Sales => self.sales_tab(ui),
            Tab::Purchase => self.purchase_tab(ui),
            Tab::Checks => self.checks_tab(ui),
            Tab::Covers => self.covers_tab(ui),
            Tab::Clients => self.clients_tab(ui),
            Tab::BizDb => self.bizdb_tab(ui),
            Tab::Rules => self.rules_tab(ui),
        });
        if self.status_right != status_before {
            ctx.request_repaint();
        }
        self.remember_dialog(&ctx);
        self.export_done_dialog(&ctx);
        self.keys_window(&ctx);
        self.settings_window(&ctx);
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

#[cfg(test)]
mod data_file_check {
    /// EID_DATA_DIR=a copy of an older version's data folder: every file loads with no warning,
    /// an untouched copy of each is kept, and saving again writes files the same content.
    #[test]
    #[ignore]
    fn older_data_folder_loads_and_saves() {
        let Ok(dir) = std::env::var("EID_DATA_DIR") else { return };
        let dir = std::path::PathBuf::from(dir);
        let (r, w1) = crate::rules::Rules::load();
        let (m, w2) = crate::memory::Memory::load();
        let (c, w3) = crate::cover::Covers::load();
        let (k, w4) = crate::cover::Clients::load();
        let (ch, w5) = super::checked::Checked::load();
        let (mn, w6) = super::Overrides::load();
        for w in [w1, w2, w3, w4, w5, w6].into_iter().flatten() {
            panic!("warning: {w}");
        }
        let before: Vec<(String, serde_json::Value)> = ["rules", "items", "covers", "clients", "checked", "manual"]
            .iter()
            .map(|n| (n.to_string(), serde_json::from_str(&std::fs::read_to_string(dir.join(format!("{n}.json"))).unwrap()).unwrap()))
            .collect();
        r.save().unwrap();
        m.save().unwrap();
        c.save().unwrap();
        k.save().unwrap();
        ch.save().unwrap();
        mn.save().unwrap();
        for (n, old) in before {
            let mut new: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("{n}.json"))).unwrap()).unwrap();
            assert_eq!(new["format_version"], 1, "{n}");
            new.as_object_mut().unwrap().remove("format_version");
            assert_eq!(old, new, "{n}.json changed content on save");
            assert!(dir.join(format!("{n}.v0備份.json")).exists(), "{n} backup");
        }
        eprintln!("CHECK ok: rules {} memory {} covers {} clients {} checked {} manual {}", r.item_no.len(), m.list.len(), c.list.len(), k.list.len(), ch.map.len(), mn.map.len());
    }
}
