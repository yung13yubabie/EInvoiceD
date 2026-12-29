//! Drives the whole window headless with made-up pointer and key events, the way a person would,
//! and finds widgets by the labels egui reports for screen readers.
use super::*;
use egui::{Pos2, Rect, Vec2, accesskit};

pub(super) struct H {
    pub ctx: egui::Context,
    pub app: App,
    pub size: Vec2,
    pub nodes: Vec<(String, Rect, bool)>,
    /// clickable widgets of the last frame: label, rect, disabled
    pub clickable: Vec<(String, Rect, bool)>,
    /// labels of the widgets egui reported as clicked since the last `take_clicked`
    pub clicked: Vec<String>,
    pointer: Pos2,
}

impl H {
    pub fn new(dir: &Path, zoom: f32, size: Vec2) -> H {
        // SAFETY: the caller holds TEST_DIR_LOCK
        unsafe { std::env::set_var("EID_DATA_DIR", dir) };
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let app = App::new(&ctx, Vec::new(), "test".into(), false);
        ctx.set_zoom_factor(zoom);
        let mut h = H { ctx, app, size, nodes: Vec::new(), clickable: Vec::new(), clicked: Vec::new(), pointer: Pos2::ZERO };
        for _ in 0..3 {
            h.frame(Vec::new());
        }
        h
    }

    pub fn frame(&mut self, events: Vec<egui::Event>) {
        let input =
            egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size / self.ctx.zoom_factor())), events, time: Some(self.ctx.input(|i| i.time) + 0.05), ..Default::default() };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| app.frame_ui(ui));
        // no painter here takes the textures; dropping them unread trips a debug-build check
        out.textures_delta.clear();
        self.nodes.clear();
        self.clickable.clear();
        for e in &out.platform_output.events {
            if let egui::output::OutputEvent::Clicked(w) = e {
                self.clicked.push(w.label.clone().unwrap_or_default());
            }
        }
        if let Some(u) = out.platform_output.accesskit_update {
            for (_, n) in u.nodes {
                if let Some(b) = n.bounds() {
                    let r = Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32));
                    let l = n.label().map(|l| l.to_string()).or_else(|| n.value().map(|l| l.to_string())).or_else(|| n.placeholder().map(|l| l.to_string())).unwrap_or_default();
                    if n.supports_action(accesskit::Action::Click) && n.role() != accesskit::Role::TextInput && n.role() != accesskit::Role::MultilineTextInput {
                        self.clickable.push((l.clone(), r, n.is_disabled()));
                    }
                    if !l.is_empty() {
                        self.nodes.push((l, r, n.is_disabled()));
                    }
                }
            }
        }
    }

    pub fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(Vec::new());
        }
    }

    /// Every widget whose label contains `t`, top to bottom.
    pub fn all(&self, t: &str) -> Vec<(Rect, bool)> {
        let mut v: Vec<(Rect, bool)> = self.nodes.iter().filter(|(l, r, _)| l.contains(t) && r.area() > 0.0).map(|(_, r, d)| (*r, *d)).collect();
        v.sort_by(|a, b| a.0.top().total_cmp(&b.0.top()).then(a.0.left().total_cmp(&b.0.left())));
        v
    }

    pub fn find(&self, t: &str) -> Rect {
        match self.all(t).first() {
            Some((r, _)) => *r,
            None => panic!("no widget labelled {t:?}; have: {:?}", self.nodes.iter().map(|n| &n.0).collect::<Vec<_>>()),
        }
    }

    pub fn has(&self, t: &str) -> bool {
        !self.all(t).is_empty()
    }

    pub fn move_to(&mut self, p: Pos2) {
        self.pointer = p;
        self.frame(vec![egui::Event::PointerMoved(p)]);
    }

    fn button(&mut self, p: Pos2, b: egui::PointerButton, pressed: bool) {
        self.frame(vec![egui::Event::PointerButton { pos: p, button: b, pressed, modifiers: Default::default() }]);
    }

    pub fn click_at(&mut self, p: Pos2) {
        self.move_to(p);
        self.button(p, egui::PointerButton::Primary, true);
        self.button(p, egui::PointerButton::Primary, false);
        self.settle();
    }

    pub fn right_click_at(&mut self, p: Pos2) {
        self.move_to(p);
        self.button(p, egui::PointerButton::Secondary, true);
        self.button(p, egui::PointerButton::Secondary, false);
        self.settle();
    }

    /// Clicks the n-th widget (top to bottom) whose label contains `t`.
    pub fn click_nth(&mut self, t: &str, n: usize) {
        let all = self.all(t);
        let (r, dis) = *all.get(n).unwrap_or_else(|| panic!("only {} widgets labelled {t:?}", all.len()));
        assert!(!dis, "{t:?} is disabled");
        self.click_at(r.center());
    }

    pub fn click(&mut self, t: &str) {
        self.click_nth(t, 0);
    }

    pub fn drag(&mut self, from: Pos2, to: Pos2, steps: usize) {
        self.move_to(from);
        self.button(from, egui::PointerButton::Primary, true);
        for s in 1..=steps {
            let p = from + (to - from) * (s as f32 / steps as f32);
            self.move_to(p);
        }
        // hold at the end a while (edge scrolling happens here)
        for _ in 0..3 {
            self.move_to(to);
        }
        self.button(to, egui::PointerButton::Primary, false);
        self.settle();
    }

    pub fn key(&mut self, k: egui::Key, m: egui::Modifiers) {
        self.frame(vec![
            egui::Event::ModifiersChanged(m),
            egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: m },
            egui::Event::Key { key: k, physical_key: None, pressed: false, repeat: false, modifiers: m },
        ]);
        self.frame(vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
        self.settle();
    }

    pub fn type_text(&mut self, s: &str) {
        self.frame(vec![egui::Event::Text(s.into())]);
        self.settle();
    }

    pub fn select_all_and_delete(&mut self) {
        self.frame(vec![
            egui::Event::ModifiersChanged(egui::Modifiers::COMMAND),
            egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND },
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
        ]);
        self.frame(vec![egui::Event::Key { key: egui::Key::Backspace, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
        self.settle();
    }

    pub fn order(&self) -> Vec<String> {
        self.app.covers.list.iter().map(|e| e.id.clone()).collect()
    }
}

pub(super) fn fresh_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("eid_ui_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Five fake clients in the cover list (made-up numbers only).
fn seed_covers(dir: &Path) {
    let mut cl = crate::cover::Clients::default();
    let mut cv = crate::cover::Covers::default();
    for (i, id) in ["99990001", "99990002", "99990003", "99990004", "99990005"].iter().enumerate() {
        cl.list.push(crate::cover::Client { id: id.to_string(), short: format!("測試{}", i + 1), code: format!("T{}", i + 1), ..Default::default() });
        cv.list.push(crate::cover::CoverEntry { id: id.to_string(), period: (2026, 9), has_sales: true, ..Default::default() });
    }
    std::fs::write(dir.join("clients.json"), serde_json::to_string(&cl).unwrap()).unwrap();
    std::fs::write(dir.join("covers.json"), serde_json::to_string(&cv).unwrap()).unwrap();
}

fn ids(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| format!("9999000{s}")).collect()
}

fn covers_flow(zoom: f32, size: Vec2) {
    let dir = fresh_dir(&format!("covers_{}", (zoom * 100.0) as u32));
    seed_covers(&dir);
    let mut h = H::new(&dir, zoom, size);
    assert_eq!(h.order(), ids(&["1", "2", "3", "4", "5"]));
    h.click("封面清單");
    h.settle();
    // the second row's ↓ (each row has one, the last is disabled)
    let downs = h.all("往後（Alt+↓）");
    assert_eq!(downs.len(), 5, "one ↓ per row");
    assert!(downs[4].1, "the last row's ↓ is disabled");
    h.click_nth("往後（Alt+↓）", 1);
    assert_eq!(h.order(), ids(&["1", "3", "2", "4", "5"]), "↓ on row 2");
    h.click_nth("往前（Alt+↑）", 3);
    assert_eq!(h.order(), ids(&["1", "3", "4", "2", "5"]), "↑ on row 4");
    // 復原 puts the last move back
    h.click("復原上一步");
    assert_eq!(h.order(), ids(&["1", "3", "2", "4", "5"]), "undo");
    // delete row 1, then undo
    h.click_nth("從清單刪除", 0);
    assert_eq!(h.order(), ids(&["3", "2", "4", "5"]), "delete");
    h.click("復原上一步");
    assert_eq!(h.order(), ids(&["1", "3", "2", "4", "5"]), "undo delete");
    // tick two rows, delete both at once
    h.click_nth("勾選，可以一次刪除好幾家", 1);
    h.click_nth("勾選，可以一次刪除好幾家", 3);
    assert_eq!(h.app.ui_covers.ticked.len(), 2);
    h.click("刪除勾選的 2 家");
    assert_eq!(h.order(), ids(&["1", "2", "5"]), "ticked delete");
    h.click("復原上一步");
    assert_eq!(h.order(), ids(&["1", "3", "2", "4", "5"]));
    // drag the first row below the fourth
    let rows = h.all("往後（Alt+↓）");
    let r0 = rows[0].0;
    let r3 = rows[3].0;
    let from = Pos2::new(r0.left() - 60.0, r0.center().y);
    let to = Pos2::new(from.x, r3.center().y + 12.0);
    h.drag(from, to, 8);
    assert_eq!(h.order(), ids(&["3", "2", "4", "1", "5"]), "drag down");
    let rows = h.all("往後（Alt+↓）");
    let from = Pos2::new(rows[4].0.left() - 60.0, rows[4].0.center().y);
    let to = Pos2::new(from.x, rows[0].0.top() - 4.0);
    h.drag(from, to, 8);
    assert_eq!(h.order(), ids(&["5", "3", "2", "4", "1"]), "drag up");
    // keyboard: pick row 2 by clicking its text, Alt+↓ moves it, Delete removes, Ctrl+Z undoes
    let rows = h.all("往後（Alt+↓）");
    h.click_at(Pos2::new(rows[1].0.left() - 60.0, rows[1].0.center().y));
    assert_eq!(h.app.ui_covers.sel, 1);
    h.key(egui::Key::ArrowDown, egui::Modifiers::ALT);
    assert_eq!(h.order(), ids(&["5", "2", "3", "4", "1"]), "Alt+↓");
    h.key(egui::Key::ArrowUp, egui::Modifiers::ALT);
    assert_eq!(h.order(), ids(&["5", "3", "2", "4", "1"]), "Alt+↑");
    h.key(egui::Key::Delete, egui::Modifiers::NONE);
    assert_eq!(h.order(), ids(&["5", "2", "4", "1"]), "Delete");
    h.key(egui::Key::Z, egui::Modifiers::COMMAND);
    assert_eq!(h.order(), ids(&["5", "3", "2", "4", "1"]), "Ctrl+Z");
    // right-click menu
    let rows = h.all("往後（Alt+↓）");
    h.right_click_at(Pos2::new(rows[2].0.left() - 60.0, rows[2].0.center().y));
    h.click("移到最前");
    assert_eq!(h.order(), ids(&["2", "5", "3", "4", "1"]), "menu: to the top");
    // order survives a restart
    let before = h.order();
    drop(h);
    let mut h = H::new(&dir, zoom, size);
    assert_eq!(h.order(), before, "order after restart");
    // and matches the Word file
    let path = dir.join("封面.docx");
    crate::docx::write_covers(&path, &h.app.covers.list, &h.app.clients).unwrap();
    let xml = read_docx(&path);
    let pos: Vec<usize> = before.iter().map(|id| xml.find(&format!("測試{}", &id[7..])).expect("client in Word")).collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]), "Word order");
    // typing while a field has focus: Delete and Alt+↓ don't touch the list
    h.click("封面清單");
    h.settle();
    let sel = h.app.ui_covers.sel;
    let note = h.find("這期的備註");
    h.click_at(note.center());
    h.type_text("手寫備註");
    h.key(egui::Key::Delete, egui::Modifiers::NONE);
    h.key(egui::Key::ArrowDown, egui::Modifiers::ALT);
    assert_eq!(h.order(), before, "keys while typing");
    assert_eq!(h.app.covers.list[sel].note, "手寫備註");
    // every field on the paper can be typed in and cleared, and the cleared year/months box stays
    // empty while it has focus, then takes the default when focus leaves
    for (name, get) in [
        ("客戶簡稱", (|a: &App, s: usize| a.clients.get(&a.covers.list[s].id).map(|c| c.short.clone()).unwrap_or_default()) as fn(&App, usize) -> String),
        ("客戶代號", |a: &App, s: usize| a.clients.get(&a.covers.list[s].id).map(|c| c.code.clone()).unwrap_or_default()),
        ("客戶備註", |a: &App, s: usize| a.clients.get(&a.covers.list[s].id).map(|c| c.note.clone()).unwrap_or_default()),
        ("這期的備註", |a: &App, s: usize| a.covers.list[s].note.clone()),
        ("年度", |a: &App, s: usize| a.covers.list[s].label_year.clone()),
        ("月份期間", |a: &App, s: usize| a.covers.list[s].label_months.clone()),
    ] {
        let r = h.find(name);
        h.click_at(r.center());
        h.select_all_and_delete();
        assert_eq!(get(&h.app, sel), "", "{name} cleared");
        h.type_text("77");
        assert_eq!(get(&h.app, sel), "77", "{name} typed");
        h.select_all_and_delete();
        assert_eq!(get(&h.app, sel), "", "{name} empty while focused");
        h.key(egui::Key::Escape, egui::Modifiers::NONE);
        h.click_at(Pos2::new(5.0, h.size.y / h.ctx.zoom_factor() - 5.0)); // somewhere empty
        let v = get(&h.app, sel);
        if name == "年度" || name == "月份期間" {
            assert!(!v.is_empty(), "{name} gets its default back after leaving");
        } else {
            assert_eq!(v, "", "{name} stays empty");
        }
    }
    // the edits are saved: a restart shows them
    h.click_at(h.find("這期的備註").center());
    h.type_text("留著");
    h.key(egui::Key::Escape, egui::Modifiers::NONE);
    drop(h);
    let h = H::new(&dir, zoom, size);
    assert_eq!(h.app.covers.list[sel].note, "留著");
    let _ = std::fs::remove_dir_all(&dir);
}

fn read_docx(p: &Path) -> String {
    let f = std::fs::File::open(p).unwrap();
    let mut z = zip::ZipArchive::new(f).unwrap();
    let mut s = String::new();
    std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut s).unwrap();
    s
}

#[test]
fn covers_list_by_pointer_and_keys() {
    let _g = crate::config::TEST_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    covers_flow(1.0, Vec2::new(1366.0, 768.0));
    covers_flow(1.5, Vec2::new(1920.0, 1040.0));
}

/// Labels that open a file dialog, a folder, a web download or quit: not pressed by the sweep.
const SKIP: [&str; 8] = ["匯入", "匯出", "開啟", "選", "下載", "字型", "另存", "資料夾"];

fn seeded_app(dir: &Path, zoom: f32, size: Vec2) -> H {
    let mut h = H::new(dir, zoom, size);
    let s = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for f in ["99990004_銷項_範例.xlsx", "99990004_進項_範例.xlsx"] {
        h.app.import_path(&s.join(f));
    }
    h.settle();
    h
}

fn tabs() -> [(&'static str, Tab); 7] {
    [("銷項彙總", Tab::Sales), ("進項判斷", Tab::Purchase), ("檢核", Tab::Checks), ("封面清單", Tab::Covers), ("客戶設定", Tab::Clients), ("統編查詢", Tab::BizDb), ("判斷規則", Tab::Rules)]
}

/// Presses every button on every page, each on a fresh window, and checks that the press reaches
/// that very button (nothing lies on top of it) and nothing panics.
fn sweep(zoom: f32, size: Vec2) -> Vec<String> {
    let mut report = Vec::new();
    for (name, tab) in tabs() {
        let dir = fresh_dir(&format!("sweep_{}_{}", (zoom * 100.0) as u32, name));
        seed_covers(&dir);
        let mut h = seeded_app(&dir, zoom, size);
        h.app.tab = tab;
        h.settle();
        let screen = Rect::from_min_size(Pos2::ZERO, size / zoom);
        let list: Vec<(String, Rect, bool)> = h.clickable.clone();
        let (mut ok, mut skipped, mut hidden, mut dis, mut resizers) = (0, 0, 0, 0, 0);
        let mut fails = Vec::new();
        // label + its rank among same-labelled widgets, so a fresh window finds the same one
        let mut seen: std::collections::HashMap<String, usize> = Default::default();
        let mut sorted = list.clone();
        sorted.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()).then(a.1.left().total_cmp(&b.1.left())));
        for (label, r, d) in sorted {
            let rank = {
                let e = seen.entry(label.clone()).or_default();
                *e += 1;
                *e - 1
            };
            if d {
                dis += 1;
                continue;
            }
            // a table's column-width handle: dragged, not pressed
            if label.is_empty() && r.width() < 8.0 && r.height() > 40.0 {
                resizers += 1;
                continue;
            }
            if SKIP.iter().any(|k| label.contains(k)) {
                skipped += 1;
                continue;
            }
            if !screen.contains(r.center()) {
                hidden += 1;
                continue;
            }
            let dir2 = fresh_dir("sweep_one");
            seed_covers(&dir2);
            let mut h = seeded_app(&dir2, zoom, size);
            h.app.tab = tab;
            h.settle();
            let mut same: Vec<Rect> = h.clickable.iter().filter(|c| c.0 == label).map(|c| c.1).collect();
            same.sort_by(|a, b| a.top().total_cmp(&b.top()).then(a.left().total_cmp(&b.left())));
            let Some(target) = same.get(rank).copied() else {
                fails.push(format!("{label}: not found again"));
                continue;
            };
            h.clicked.clear();
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h.click_at(target.center())));
            if res.is_err() {
                fails.push(format!("{label}: panicked"));
            } else if !h.clicked.iter().any(|c| *c == label) {
                fails.push(format!("{label:?} at {:.0},{:.0} {:.0}x{:.0}: the press went to {:?}", target.left(), target.top(), target.width(), target.height(), h.clicked));
            } else {
                ok += 1;
            }
            let _ = std::fs::remove_dir_all(&dir2);
            let _ = r;
        }
        report.push(format!(
            "{:>4}% {name}: {ok} pressed ok, {} failed, {dis} disabled, {skipped} open a dialog (skipped), {hidden} off screen, {resizers} column-width handles",
            (zoom * 100.0) as u32,
            fails.len()
        ));
        for f in fails {
            report.push(format!("      FAIL {f}"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    report
}

#[test]
fn every_button_on_every_page() {
    let _g = crate::config::TEST_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = sweep(1.0, Vec2::new(1366.0, 768.0));
    all.extend(sweep(1.5, Vec2::new(1920.0, 1040.0)));
    for l in &all {
        eprintln!("{l}");
    }
    assert!(!all.iter().any(|l| l.contains("FAIL")), "some buttons failed");
}

#[test]
fn sales_detail_filters_and_figures() {
    let _g = crate::config::TEST_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for (zoom, size) in [(1.0, Vec2::new(1366.0, 768.0)), (1.5, Vec2::new(1920.0, 1040.0))] {
        let dir = fresh_dir(&format!("sales_{}", (zoom * 100.0) as u32));
        let mut h = seeded_app(&dir, zoom, size);
        h.app.cfg.subject = "99990004".into();
        h.app.recompute();
        h.app.tab = Tab::Sales;
        h.settle();
        let rep = h.app.sales_ds.as_ref().unwrap().sales.as_ref().unwrap();
        let full: i64 = rep.calcs.iter().filter(|c| c.included).map(|c| c.grand()).sum();
        let full_taxable_total = rep.all.all.total;
        assert!(h.has(&fmt_money(full)), "the card shows the whole file");
        // click an invoice: the pane opens; ↓ moves on; Esc closes
        h.click("XY00100001");
        assert_eq!(h.app.s_selected, Some(0));
        assert!(h.has("關閉明細"));
        h.key(egui::Key::ArrowDown, egui::Modifiers::NONE);
        assert_eq!(h.app.s_selected, Some(1));
        h.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert_eq!(h.app.s_selected, None);
        assert!(!h.has("關閉明細"));
        // 品名 filter: the figures follow at once, a line says so, the matching item is marked
        h.app.scf.set_only("品名", ["代收代付管理費".to_string()]);
        h.settle();
        assert!(h.has("清除篩選") && h.has("篩選中"), "banner");
        assert!(h.has("42,500"), "30,000 免稅 + 12,500 B2C 混合");
        assert!(!h.has(&fmt_money(full)));
        h.click("XY00100047");
        assert!(h.has("標出的是對到篩選或搜尋的品項"));
        // the cover added while filtered still gets the whole file
        h.app.tab = Tab::Covers;
        h.settle();
        h.click("加入封面");
        if h.has("人工先不算，仍然加入") {
            h.click("人工先不算，仍然加入");
        }
        let e = h.app.covers.list.iter().find(|e| e.id == "99990004").expect("cover added");
        assert_eq!(e.sales.total, full_taxable_total, "cover ignores the filter");
        assert_eq!((e.sales.zero, e.sales.exempt), (50000, 37000));
        // back to 銷項: one press clears every filter
        h.app.tab = Tab::Sales;
        h.settle();
        h.click("清除篩選");
        assert!(!h.app.scf.filtering() && h.app.s_search.is_empty());
        assert!(h.has(&fmt_money(full)));
        // the search box finds an item name too
        let r = h.find("搜尋銷項");
        h.click_at(r.center());
        // one character at a time, as a person types: the banner that appears after the first one
        // must not take the box's focus away
        for ch in ["境", "外", "系", "統"] {
            h.type_text(ch);
        }
        assert_eq!(h.app.s_search, "境外系統");
        h.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(h.has("50,000") && h.has("篩選中"), "only the 零稅率 invoice");
        // a press on 只看免稅 on the card filters, and the card keeps its other rows
        h.click("清除篩選");
        h.click("只看免稅");
        assert_eq!(h.app.s_part, Some(taxview::Part::Exempt));
        assert!(h.has("只看應稅") && h.has("只看零稅率"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn purchase_figures_follow_filters() {
    let _g = crate::config::TEST_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = fresh_dir("purchase_fig");
    let mut h = seeded_app(&dir, 1.0, Vec2::new(1366.0, 768.0));
    h.app.cfg.subject = "99990004".into();
    h.app.recompute();
    h.app.tab = Tab::Purchase;
    h.settle();
    let n_all = h.app.purchase_ds.as_ref().unwrap().judges.iter().filter(|j| j.included).count();
    assert!(h.has(&format!("全部 {n_all} 張")));
    let r = h.find("搜尋進項");
    h.click_at(r.center());
    for ch in ["影", "印", "紙"] {
        h.type_text(ch);
    }
    assert_eq!(h.app.p_search, "影印紙");
    h.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(h.has("篩選中"));
    let shown = h.app.last_idx.len();
    assert!(shown > 0 && shown < n_all);
    assert!(h.has(&format!("全部 {shown} 張")), "the tiles follow the search");
    // pressing 可扣 keeps the other tiles' counts (they leave the 判斷 filter out)
    let before: Vec<String> = h.nodes.iter().filter(|n| n.0.starts_with("⊘") || n.0.contains(" 張")).map(|n| n.0.clone()).collect();
    h.app.pcf.set_only("判斷", ["可扣".to_string()]);
    h.settle();
    let after: Vec<String> = h.nodes.iter().filter(|n| n.0.starts_with("⊘") || n.0.contains(" 張")).map(|n| n.0.clone()).collect();
    assert_eq!(before.iter().filter(|t| t.contains("不可扣")).collect::<Vec<_>>(), after.iter().filter(|t| t.contains("不可扣")).collect::<Vec<_>>());
    h.click("清除篩選");
    assert!(h.app.p_search.is_empty() && !h.app.pcf.filtering());
    assert!(h.has(&format!("全部 {n_all} 張")));
    // the money line opens, both views can be shown, and a cell of the 成本／費用 table filters
    h.click("金額統計");
    h.click("成本／費用");
    h.click("只看費用可扣");
    assert_eq!((h.app.pcf.only_one("性質"), h.app.pcf.only_one("判斷")), (Some("費用"), Some("可扣")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn undo_reverses_only_its_own_step() {
    let _g = crate::config::TEST_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = fresh_dir("undo_step");
    seed_covers(&dir);
    let mut h = seeded_app(&dir, 1.0, Vec2::new(1366.0, 768.0));
    h.app.cfg.subject = "99990004".into();
    h.app.recompute();
    h.app.tab = Tab::Covers;
    h.settle();
    // move, then type on the paper: the typing is a newer change, so 復原 goes away
    h.click_nth("往後（Alt+↓）", 0);
    assert_eq!(h.order(), ids(&["2", "1", "3", "4", "5"]));
    assert!(h.has("復原上一步"));
    let sel = h.app.ui_covers.sel;
    // the paper shows the picked client's page, three to a page; let its scrolling finish
    for _ in 0..30 {
        h.frame(Vec::new());
    }
    let fields = h.all("這期的備註");
    h.click_at(fields[sel % 3].0.center());
    h.type_text("留下");
    h.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(h.app.ui_covers.undo.is_none() && !h.has("復原上一步"), "typing clears 復原");
    // add another client, then Ctrl+Z: nothing is taken back
    h.click("加入封面");
    if h.has("人工先不算，仍然加入") {
        h.click("人工先不算，仍然加入");
    }
    assert_eq!(h.app.covers.list.len(), 6);
    h.click_at(Pos2::new(5.0, 760.0));
    h.key(egui::Key::Z, egui::Modifiers::COMMAND);
    assert_eq!(h.app.covers.list.len(), 6, "the added client stays");
    assert_eq!(h.app.covers.list[sel].note, "留下", "the typed note stays");
    // two moves: 復原 reverses only the second
    let before = h.order();
    h.click_nth("往後（Alt+↓）", 2);
    let after_first = h.order();
    h.click_nth("往前（Alt+↑）", 4);
    assert_ne!(h.order(), after_first);
    h.click("復原上一步");
    assert_eq!(h.order(), after_first, "only the last move is reversed");
    assert_ne!(h.order(), before);
    // delete two rows, then 復原: both come back where they were, with what they held
    let full = h.app.covers.list.clone();
    h.click_nth("勾選，可以一次刪除好幾家", 0);
    h.click_nth("勾選，可以一次刪除好幾家", 3);
    h.click("刪除勾選的 2 家");
    assert_eq!(h.app.covers.list.len(), 4);
    h.click("復原上一步");
    assert_eq!(h.app.covers.list, full, "the deleted rows are back in place");
    // and what is saved matches
    let saved = crate::cover::Covers::load().0;
    assert_eq!(saved.list, full);
    let _ = std::fs::remove_dir_all(&dir);
}
