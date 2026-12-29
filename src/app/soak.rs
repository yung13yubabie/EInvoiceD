//! Soak test (only built with `--features soak`): the app drives itself through
//! hours' worth of everyday actions and logs memory use, to catch leaks.
//! EID_SOAK_SECS = how long to run, EID_SOAK_LOG = log file,
//! EID_SOAK_FILES = invoice files to re-import (separated by ';').

use super::*;
use std::io::Write;

pub(super) struct Soak {
    start: Instant,
    last_log: Instant,
    frame: u64,
    rng: u64,
    secs: u64,
    log: std::fs::File,
    files: Vec<PathBuf>,
    out: PathBuf,
    actions: u64,
}

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/statm").ok().and_then(|s| s.split_whitespace().nth(1).and_then(|p| p.parse::<u64>().ok())).map(|pages| pages * 4).unwrap_or(0)
}

impl Soak {
    pub(super) fn from_env() -> Option<Soak> {
        let secs = std::env::var("EID_SOAK_SECS").ok()?.parse().ok()?;
        let path = std::env::var("EID_SOAK_LOG").unwrap_or_else(|_| "soak.log".into());
        let log = std::fs::File::create(path).ok()?;
        let files = std::env::var("EID_SOAK_FILES").unwrap_or_default().split(';').filter(|s| !s.is_empty()).map(PathBuf::from).collect();
        let out = std::env::temp_dir().join("eid-soak-out");
        let _ = std::fs::create_dir_all(&out);
        Some(Soak { start: Instant::now(), last_log: Instant::now(), frame: 0, rng: 0x9E37_79B9_7F4A_7C15, secs, log, files, out, actions: 0 })
    }
    fn next(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }
}

impl App {
    pub(super) fn soak_step(&mut self, ctx: &egui::Context) {
        let Some(mut s) = self.soak.take() else { return };
        s.frame += 1;
        ctx.request_repaint();
        if s.frame % 2 == 0 {
            s.actions += 1;
            let n = self.finals.len();
            match s.next() % 32 {
                0 | 1 => self.tab = Tab::Sales,
                2..=5 => self.tab = Tab::Purchase,
                6 => self.tab = Tab::Checks,
                7 => {
                    self.tab = Tab::BizDb;
                    self.db_query = ["範例", "9999", "咖啡", "", "百貨"][(s.next() % 5) as usize].to_string();
                }
                8 => self.tab = Tab::Rules,
                9..=12 if n > 0 => {
                    self.tab = Tab::Purchase;
                    self.selected = Some((s.next() % n as u64) as usize);
                }
                13 | 14 if n > 0 => {
                    let i = (s.next() % n as u64) as usize;
                    let c = Cat::ALL[(s.next() % 3) as usize];
                    self.set_override(i, Some(c), None);
                }
                15 if n > 0 => {
                    let i = (s.next() % n as u64) as usize;
                    self.reset_override(i);
                }
                16 if n > 0 => {
                    for _ in 0..5 {
                        self.ticked.insert((s.next() % n as u64) as usize);
                    }
                }
                17 => match [None, Some(Cat::Yes), Some(Cat::No), Some(Cat::Manual)][(s.next() % 4) as usize] {
                    None => self.pcf.clear_col("判斷"),
                    Some(c) => self.pcf.set_only("判斷", [c.label().to_string()]),
                },
                18 => match s.next() % 4 {
                    0 => self.scf.clear(),
                    n => self.scf.set_only("計入", [["一般", "B2C", "不計入"][n as usize - 1].to_string()]),
                },
                19 if s.actions % 40 == 0 => {
                    // re-import the same files: must not grow anything
                    let f = s.files.clone();
                    for p in f {
                        self.import_path(&p);
                    }
                }
                20 if s.actions % 60 == 0 => {
                    let out = s.out.clone();
                    let _ = self.export_to(&out, false);
                }
                21 if s.actions % 200 == 0 => {
                    self.cfg.dark = !self.cfg.dark;
                    style::apply(ctx, self.cfg.dark);
                }
                22 => self.toast("soak"),
                23 if s.actions % 100 == 0 => self.recompute(),
                24 => self.tab = Tab::Covers,
                25 => self.tab = Tab::Clients,
                26 if s.actions % 30 == 0 => {
                    // add the loaded client to the cover list again: same client and period replace
                    if let Some(e) = self.current_cover() {
                        self.covers.upsert(e);
                        let _ = self.covers.save();
                    }
                }
                27 if s.actions % 50 == 0 => {
                    self.note_client_from_data();
                    if self.covers.list.len() > 1 {
                        self.covers.list.swap(0, 1);
                    }
                }
                28 | 29 => {
                    // answer the which-items dialog: tick everything or let it go
                    if let Some(a) = &mut self.ui_learn.ask {
                        for x in &mut a.items {
                            x.1 = true;
                        }
                        let a = self.ui_learn.ask.take().unwrap();
                        if s.next() % 2 == 0 {
                            self.apply_remember(a.items.into_iter().map(|x| x.0).collect(), a.cat, "調整");
                        }
                    }
                }
                30 if s.actions % 20 == 0 => {
                    if let Some(prev) = self.ui_learn.undo.pop() {
                        self.memory.list = prev;
                        self.memory.reindex();
                        self.rejudge_after_memory(None);
                    }
                }
                31 if s.actions % 25 == 0 && !self.memory.list.is_empty() => {
                    let i = (s.next() % self.memory.list.len() as u64) as usize;
                    self.memory.remove(i);
                    self.rejudge_after_memory(None);
                }
                _ => {}
            }
        }
        let elapsed = s.start.elapsed().as_secs();
        if s.last_log.elapsed().as_secs() >= 10 || s.frame == 1 {
            s.last_log = Instant::now();
            let _ = writeln!(
                s.log,
                "t={elapsed}s frame={} actions={} rss_kb={} toasts={} overrides={} covers={} clients={} memory={} undo={}",
                s.frame,
                s.actions,
                rss_kb(),
                self.toasts.len(),
                self.overrides.map.len(),
                self.covers.list.len(),
                self.clients.list.len(),
                self.memory.list.len(),
                self.ui_learn.undo.len()
            );
            let _ = s.log.flush();
        }
        if elapsed >= s.secs {
            let _ = writeln!(s.log, "done");
            let _ = s.log.flush();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.soak = Some(s);
    }
}
