//! The desktop compositor.
//!
//!  ┌ top bar: mark · live chips · clock ───────────────────────────┐
//!  │  wallpaper                                                    │
//!  │   ┌ window ─────────────○○┐  ┌ window ──────────○○┐           │
//!  │   │ surface (own canvas)  │  │                    │           │
//!  │   └───────────────────────┘  └────────────────────┘           │
//!  │                 ┌ dock: Juku · Browser · Files ...    ┐       │
//!  └───────────────────────────────────────────────────────────────┘
//!
//! Every window renders into its own canvas; the compositor stacks them on
//! a cached wallpaper and presents one frame. The mouse cursor is drawn
//! straight onto the framebuffer, so moving it costs two small rectangle
//! copies instead of a frame.

use super::apps::{breach::Breach, farm::Farm, fish::Lake, browser::Browser, calc::Calc, circuits::Circuits, editor::Editor, files::Files, learning::Learning, monitor::Monitor, paint::Paint, settings::Settings, sheet::Sheet};
use super::theme::*;
use super::{shell, Console, Entry, FileDrag, Surface};
use crate::gfx::{mix, rgb, Canvas, Color, Screen, Size};
use crate::hw::keyboard::{Key, KeyEvent};
use crate::hw::machine;
use crate::hw::mouse::MouseEvent;
use crate::sys::telemetry;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

const TOP: i32 = 40;
const DOCK_H: i32 = 64;
const TITLE_H: i32 = 30;
const MIN_W: i32 = 240;
const MIN_H: i32 = 160;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AppId {
    Console,
    Monitor,
    Calc,
    Files,
    Notes,
    Paint,
    Sheets,
    Circuits,
    Settings,
    Browser,
    Learning,
    Breach,
    Farm,
    Fish,
}

const DOCK: [(AppId, &str); 14] = [(AppId::Console, "Juku"), (AppId::Browser, "Browser"), (AppId::Files, "Files"), (AppId::Notes, "Notes"), (AppId::Sheets, "Sheets"), (AppId::Paint, "Paint"), (AppId::Calc, "Calculator"), (AppId::Circuits, "Circuits (game)"), (AppId::Monitor, "Monitor"), (AppId::Learning, "Learning Center"), (AppId::Settings, "Settings"), (AppId::Breach, "Core Breach (game)"), (AppId::Farm, "Alexi talu (game)"), (AppId::Fish, "Alexi kalapüük (game)")];

/// Requests from apps to the desktop (open another app, ...).
pub enum DeskReq {
    OpenEditor { vol: usize, path: Option<String>, text: String },
    NewNote { vol: usize, dir: String },
    OpenFiles,
    /// a new Files window showing this folder
    OpenFilesAt { vol: usize, path: String },
    FilesChanged,
    OpenImage { vol: usize, path: String, data: Vec<u8> },
    OpenSheet { vol: usize, path: String, data: Vec<u8> },
    OpenApp(AppId),
    /// something changed in the background (a page finished loading)
    Redraw,
    OpenUrl(String),
    /// a left click at a screen point (the `tap` command)
    Tap(i32, i32),
    /// a left-button drag between two screen points (the `drag` command)
    DragTo(i32, i32, i32, i32),
}

static REQUESTS: crate::sys::sync::IrqLock<Vec<DeskReq>> = crate::sys::sync::IrqLock::new(Vec::new());

/// Pointer speed 1 (slow) ..= 5 (fast); 2 is the default.
static MOUSE_SPEED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(2);

pub fn set_mouse_speed(v: u32) {
    MOUSE_SPEED.store(v.clamp(1, 5), core::sync::atomic::Ordering::Relaxed);
}

pub fn mouse_speed() -> u32 {
    MOUSE_SPEED.load(core::sync::atomic::Ordering::Relaxed)
}

pub fn request(r: DeskReq) {
    REQUESTS.lock().push(r);
}

enum Content {
    Console,
    App(Box<dyn Surface>),
}

struct Win {
    id: u32,
    app: AppId,
    content: Content,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    canvas: Canvas,
    max: bool,
    restore: (i32, i32, i32, i32),
}

impl Win {
    fn client(&self) -> (i32, i32, i32, i32) {
        (self.x + 1, self.y + TITLE_H, self.w - 2, self.h - TITLE_H - 1)
    }
}

enum Drag {
    Client,
    Move { dx: i32, dy: i32 },
    Resize { ox: i32, oy: i32, w: i32, h: i32 },
    /// a desktop icon pressed at (ox, oy)
    DeskIcon { ox: i32, oy: i32, idx: usize },
}

/// The desktop shows this folder's contents as icons.
const DESK_VOL: usize = 0;
const DESK_DIR: &str = "/Desktop";
const CELL_W: i32 = 88;
const CELL_H: i32 = 84;

pub struct App {
    pub console: Console,
    screen: Screen,
    frame: Canvas,
    wall: Canvas,
    wins: Vec<Win>, // z-order: last is on top and has focus
    pub dirty: bool,
    cursor: (i32, i32),
    buttons: u8,
    drag: Option<Drag>,
    cursor_on_fb: Option<(i32, i32)>,
    hover_dock: Option<usize>,
    last_click: (u64, i32, i32),
    menu: Option<Menu>,
    next_id: u32,
    /// files being dragged (from a window or a desktop icon)
    dnd: Option<FileDrag>,
    desk_items: Vec<crate::fs::Entry>,
    desk_loaded: bool,
    desk_sel: Option<usize>,
}

#[derive(Clone, Copy)]
enum MenuTarget {
    Sep,
    Win(u32, u32),
    Open(AppId),
    Close(u32),
    Max(u32),
    Reboot,
    Shutdown,
    NewNote,
    DeskOpen(usize),
    DeskFolder,
}

struct Menu {
    x: i32,
    y: i32,
    w: i32,
    items: Vec<(String, MenuTarget)>,
    hover: Option<usize>,
}

const MENU_ROW: i32 = 26;

fn wallpaper(w: i32, h: i32) -> Canvas {
    let mut c = Canvas::new(w as u32, h as u32);
    let top = rgb(0x14, 0x17, 0x2a);
    let bottom = rgb(0x07, 0x09, 0x10);
    for y in 0..h {
        let col = mix(top, bottom, (y * 255 / h.max(1)) as u32);
        c.fill(0, y, w, 1, col);
    }
    // a soft green glow behind the Juku / AI-OS mark
    let k = (h as f32 * 0.30 / 180.0).clamp(0.7, 2.4);
    let mark_h = (180.0 * k) as i32;
    let (cx, top_y) = (w / 2, (h - mark_h) / 2 - h / 16);
    let gy = top_y + (40.0 * k) as i32;
    for r in (0..h / 2).step_by(6) {
        let a = (r * 255 / (h / 2).max(1)) as u32;
        let col = mix(top, rgb(0x14, 0x2c, 0x2e), (a * a / 255).min(255));
        c.circle(cx, gy, (h / 2 - r) / 2, col);
    }
    crate::gfx::logo::full(&mut c, cx, top_y, k, 170);
    c
}

/// 12x19 arrow: '#' outline, '.' fill.
const ARROW: [&str; 19] = [
    "#           ",
    "##          ",
    "#.#         ",
    "#..#        ",
    "#...#       ",
    "#....#      ",
    "#.....#     ",
    "#......#    ",
    "#.......#   ",
    "#........#  ",
    "#.........# ",
    "#......#####",
    "#...#..#    ",
    "#..# #..#   ",
    "#.#  #..#   ",
    "##    #..#  ",
    "#     #..#  ",
    "       ##   ",
    "            ",
];

impl App {
    pub fn new(screen: Screen) -> Self {
        let (w, h) = (screen.info.width as i32, screen.info.height as i32);
        let mut a = App {
            console: Console::new(),
            frame: Canvas::new(w as u32, h as u32),
            wall: wallpaper(w, h),
            screen,
            wins: Vec::new(),
            dirty: true,
            cursor: (w / 2, h / 2),
            buttons: 0,
            drag: None,
            cursor_on_fb: None,
            hover_dock: None,
            last_click: (0, 0, 0),
            menu: None,
            next_id: 0,
            dnd: None,
            desk_items: Vec::new(),
            desk_loaded: false,
            desk_sel: None,
        };
        a.open(AppId::Console);
        if w >= 1000 {
            a.open(AppId::Monitor);
            a.raise(0);
        }
        a
    }

    fn area(&self) -> (i32, i32, i32, i32) {
        (0, TOP, self.frame.w, self.frame.h - TOP - DOCK_H)
    }

    fn default_rect(&self, app: AppId) -> (i32, i32, i32, i32) {
        let (_, ay, aw, ah) = self.area();
        let side = aw >= 1000;
        match app {
            AppId::Console => {
                let w = if side { aw * 62 / 100 } else { aw - 32 };
                (16, ay + 10, w, ah - 20)
            }
            AppId::Monitor => {
                let x = if side { 16 + aw * 62 / 100 + 12 } else { aw / 2 - 210 };
                (x, ay + 10, (aw - x - 16).max(360), ah - 20)
            }
            AppId::Calc => (aw / 2 - 160, ay + 40, 320, (ah - 60).min(480)),
            AppId::Files => (aw / 2 - 330, ay + 24, 660.min(aw - 40), (ah - 48).min(520)),
            AppId::Notes => (aw / 2 - 300, ay + 36, 640.min(aw - 40), (ah - 60).min(540)),
            AppId::Paint => ((aw - 900.min(aw - 24)) / 2, ay + 12, 900.min(aw - 24), (ah - 24).min(640)),
            AppId::Sheets => ((aw - 860.min(aw - 24)) / 2, ay + 20, 860.min(aw - 24), (ah - 40).min(600)),
            AppId::Circuits => (aw / 2 - 300, ay + 16, 600, (ah - 32).min(620)),
            AppId::Settings => (aw / 2 - 380, ay + 30, 760.min(aw - 24), (ah - 60).min(500)),
            AppId::Browser => ((aw - 1100.min(aw - 24)) / 2, ay + 8, 1100.min(aw - 24), ah - 16),
            AppId::Learning => ((aw - 900.min(aw - 24)) / 2, ay + 8, 900.min(aw - 24), ah - 16),
            AppId::Breach => ((aw - 960.min(aw - 24)) / 2, ay + 8, 960.min(aw - 24), (ah - 16).min(680)),
            AppId::Farm => ((aw - 1000.min(aw - 24)) / 2, ay + 8, 1000.min(aw - 24), (ah - 16).min(700)),
            AppId::Fish => ((aw - 1040.min(aw - 24)) / 2, ay + 8, 1040.min(aw - 24), (ah - 16).min(720)),
        }
    }

    /// Open an app, or bring its window to the front (Notes always opens
    /// a new window).
    pub fn open(&mut self, app: AppId) {
        if !matches!(app, AppId::Notes | AppId::Paint | AppId::Sheets | AppId::Browser) {
            if let Some(i) = self.wins.iter().position(|w| w.app == app) {
                self.raise(i);
                return;
            }
        }
        let content = match app {
            AppId::Console => Content::Console,
            AppId::Monitor => Content::App(Box::new(Monitor)),
            AppId::Calc => Content::App(Box::new(Calc::new())),
            AppId::Files => Content::App(Box::new(Files::new())),
            AppId::Notes => Content::App(Box::new(Editor::new(0, None, ""))),
            AppId::Sheets => Content::App(Box::new(Sheet::new())),
            AppId::Circuits => Content::App(Box::new(Circuits::new())),
            AppId::Settings => Content::App(Box::new(Settings::new())),
            AppId::Browser => Content::App(Box::new(Browser::new())),
            AppId::Learning => Content::App(Box::new(Learning::new())),
            AppId::Breach => Content::App(Box::new(Breach::new())),
            AppId::Farm => Content::App(Box::new(Farm::new())),
            AppId::Fish => Content::App(Box::new(Lake::new())),
            AppId::Paint => {
                let (_, _, w, h) = self.default_rect(AppId::Paint);
                Content::App(Box::new(Paint::new(w - 2 - 76 - 20, h - TITLE_H - 1 - 26 - 18)))
            }
        };
        self.open_with(app, content);
    }

    fn open_with(&mut self, app: AppId, content: Content) {
        let (mut x, mut y, w, h) = self.default_rect(app);
        // cascade windows of the same kind
        let same = self.wins.iter().filter(|w| w.app == app).count() as i32;
        x += same * 28;
        y += same * 28;
        self.next_id += 1;
        self.wins.push(Win { id: self.next_id, app, content, x, y, w, h, canvas: Canvas::new((w - 2) as u32, (h - TITLE_H - 1) as u32), max: false, restore: (x, y, w, h) });
        self.dirty = true;
    }

    fn raise(&mut self, i: usize) {
        if i + 1 != self.wins.len() {
            let w = self.wins.remove(i);
            self.wins.push(w);
        }
        self.dirty = true;
    }

    fn close(&mut self, i: usize) {
        self.wins.remove(i);
        self.drag = None;
        self.dirty = true;
    }

    fn set_rect(&mut self, i: usize, x: i32, y: i32, w: i32, h: i32) {
        let (_, ay, aw, ah) = self.area();
        let w = w.clamp(MIN_W, aw);
        let h = h.clamp(MIN_H, ah + DOCK_H);
        let x = x.clamp(-w + 80, aw - 80);
        let y = y.clamp(ay, ay + ah + DOCK_H - TITLE_H);
        let win = &mut self.wins[i];
        let resized = w != win.w || h != win.h;
        (win.x, win.y, win.w, win.h) = (x, y, w, h);
        if resized {
            win.canvas = Canvas::new((w - 2) as u32, (h - TITLE_H - 1) as u32);
        }
        self.dirty = true;
    }

    fn toggle_max(&mut self, i: usize) {
        let (ax, ay, aw, ah) = self.area();
        if self.wins[i].max {
            let (x, y, w, h) = self.wins[i].restore;
            self.wins[i].max = false;
            self.set_rect(i, x, y, w, h);
        } else {
            let wn = &self.wins[i];
            self.wins[i].restore = (wn.x, wn.y, wn.w, wn.h);
            self.wins[i].max = true;
            self.set_rect(i, ax, ay, aw, ah);
        }
    }

    pub fn show_console(&mut self) {
        self.open(AppId::Console);
    }

    /// Apply requests apps made (called from the main loop).
    pub fn service(&mut self) {
        let reqs: Vec<DeskReq> = core::mem::take(&mut *REQUESTS.lock());
        for r in reqs {
            match r {
                DeskReq::OpenEditor { vol, path, text } => {
                    // already open? bring it forward
                    let t = Editor::new(vol, path.clone(), &text);
                    let title = t.title();
                    if let Some(i) = self.wins.iter().position(|w| matches!(&w.content, Content::App(a) if a.title() == title)) {
                        self.raise(i);
                    } else {
                        self.open_with(AppId::Notes, Content::App(Box::new(t)));
                    }
                }
                DeskReq::NewNote { vol, dir } => {
                    let mut e = Editor::new(vol, None, "");
                    e.dir = dir;
                    self.open_with(AppId::Notes, Content::App(Box::new(e)));
                }
                DeskReq::OpenFiles => self.open(AppId::Files),
                DeskReq::OpenFilesAt { vol, path } => self.open_with(AppId::Files, Content::App(Box::new(Files::at(vol, &path)))),
                DeskReq::OpenApp(a) => self.open(a),
                DeskReq::Redraw => {}
                DeskReq::Tap(x, y) => {
                    let (sw, sh) = (self.frame.w, self.frame.h);
                    self.cursor = (x.clamp(0, sw - 1), y.clamp(0, sh - 1));
                    let ev = |b: u8| crate::hw::mouse::MouseEvent { dx: 0, dy: 0, wheel: 0, buttons: b };
                    crate::hw::mouse::EVENTS.push(ev(1));
                    crate::hw::mouse::EVENTS.push(ev(0));
                }
                DeskReq::DragTo(x0, y0, x1, y1) => {
                    let (sw, sh) = (self.frame.w, self.frame.h);
                    self.cursor = (x0.clamp(0, sw - 1), y0.clamp(0, sh - 1));
                    let ev = |dx: i32, dy: i32, b: u8| crate::hw::mouse::MouseEvent { dx, dy, wheel: 0, buttons: b };
                    crate::hw::mouse::EVENTS.push(ev(0, 0, 1));
                    // steps small enough to skip pointer acceleration
                    let sp = mouse_speed() as i32;
                    let (mut cx, mut cy) = (x0, y0);
                    while (cx, cy) != (x1, y1) {
                        let dx = (x1 - cx).clamp(-6 * sp / 2, 6 * sp / 2);
                        let dy = (y1 - cy).clamp(-6 * sp / 2, 6 * sp / 2);
                        let (mx, my) = (dx * 2 / sp, dy * 2 / sp);
                        if mx == 0 && my == 0 {
                            break;
                        }
                        crate::hw::mouse::EVENTS.push(ev(mx, my, 1));
                        cx += mx * sp / 2;
                        cy += my * sp / 2;
                    }
                    crate::hw::mouse::EVENTS.push(ev(0, 0, 0));
                }
                DeskReq::OpenUrl(u) => {
                    let mut b = Browser::new();
                    b.navigate(&u);
                    self.open_with(AppId::Browser, Content::App(Box::new(b)));
                }
                DeskReq::OpenSheet { vol, path, data } => self.open_with(AppId::Sheets, Content::App(Box::new(Sheet::open_csv(vol, path, &data)))),
                DeskReq::OpenImage { vol, path, data } => match Paint::open(vol, path, &data) {
                    Ok(p) => self.open_with(AppId::Paint, Content::App(Box::new(p))),
                    Err(e) => self.console.push(Entry::new(super::Kind::Warn, "Paint", vec![e])),
                },
                DeskReq::FilesChanged => {
                    self.desk_loaded = false;
                    for w in self.wins.iter_mut() {
                        if let Content::App(a) = &mut w.content {
                            a.files_changed();
                        }
                    }
                }
            }
            self.dirty = true;
        }
    }

    // ------------------------------------------------ console pass-through

    pub fn push(&mut self, e: Entry) {
        self.console.push(e);
        self.dirty = true;
    }
    pub fn submit(&mut self, line: &str) -> Option<shell::Outcome> {
        self.dirty = true;
        self.console.submit(line)
    }
    pub fn run_pending(&mut self) {
        self.console.run_pending();
        self.dirty = true;
    }
    pub fn pending(&self) -> bool {
        self.console.pending.is_some()
    }
    pub fn set_live(&mut self, e: Option<Entry>) {
        self.console.live = e;
        self.console.dirty = true;
        self.dirty = true;
    }
    /// The window in front wants frames continuously (a game).
    pub fn animating(&self) -> bool {
        match self.wins.last().map(|w| &w.content) {
            Some(Content::App(a)) => a.animating(),
            _ => false,
        }
    }
    pub fn tick_caret(&mut self) {
        if self.wins.last().map(|w| w.app == AppId::Console).unwrap_or(false) {
            self.console.tick_caret();
            self.dirty = true;
        }
    }

    // ------------------------------------------------------------ input

    pub fn key(&mut self, ev: KeyEvent) -> Option<shell::Outcome> {
        self.dirty = true;
        if self.menu.is_some() {
            if ev.key == Key::Esc {
                self.menu = None;
            }
            return None;
        }
        if ev.alt && ev.key == Key::Tab {
            if self.wins.len() > 1 {
                let w = self.wins.remove(0);
                self.wins.push(w);
            }
            return None;
        }
        if ev.ctrl && ev.key == Key::Char('m') {
            if let Some(i) = self.wins.len().checked_sub(1) {
                self.toggle_max(i);
            }
            return None;
        }
        let Some(top) = self.wins.last_mut() else {
            self.open(AppId::Console);
            return self.console.key(ev);
        };
        match &mut top.content {
            Content::Console => self.console.key(ev),
            Content::App(a) => a.key(ev),
        }
    }

    fn hit_window(&self, x: i32, y: i32) -> Option<usize> {
        self.wins.iter().rposition(|w| x >= w.x && x < w.x + w.w && y >= w.y && y < w.y + w.h)
    }

    fn dock_rects(&self) -> Vec<(i32, i32, i32, i32)> {
        let n = DOCK.len() as i32;
        let tile = 48;
        let gap = 12;
        let total = n * tile + (n - 1) * gap + 28;
        let x0 = (self.frame.w - total) / 2 + 14;
        let y = self.frame.h - DOCK_H + 8;
        (0..n).map(|i| (x0 + i * (tile + gap), y, tile, tile)).collect()
    }

    /// Mouse input; returns a command if a surface produced one.
    /// The window in front holds the mouse (a game's mouse look).
    fn grabbed(&self) -> bool {
        self.menu.is_none()
            && match self.wins.last().map(|w| &w.content) {
                Some(Content::App(a)) => a.grabs_pointer(),
                _ => false,
            }
    }

    pub fn pointer(&mut self, ev: MouseEvent) -> Option<shell::Outcome> {
        if self.grabbed() {
            self.buttons = ev.buttons;
            if let Some(Content::App(a)) = self.wins.last_mut().map(|w| &mut w.content) {
                a.pointer_motion(ev.dx, ev.dy, ev.wheel, ev.buttons);
            }
            return None;
        }
        let (sw, sh) = (self.frame.w, self.frame.h);
        // light acceleration
        // speed 2 = the original feel; 1 slower, 3..5 faster
        let sp = mouse_speed() as i32;
        let acc = |d: i32| {
            let d = if d.abs() > 6 { d * 2 } else { d };
            d * sp / 2 + if sp == 1 { 0 } else { 0 }
        };
        let (ox, oy) = self.cursor;
        self.cursor = ((ox + acc(ev.dx)).clamp(0, sw - 1), (oy + acc(ev.dy)).clamp(0, sh - 1));
        let (x, y) = self.cursor;
        let pressed = ev.buttons & !self.buttons;
        let released = self.buttons & !ev.buttons;
        self.buttons = ev.buttons;
        let mut out = None;

        if let Some(Drag::DeskIcon { ox, oy, idx }) = self.drag {
            if self.dnd.is_none() && (x - ox).abs() + (y - oy).abs() > 6 {
                if let Some(e) = self.desk_items.get(idx) {
                    self.dnd = Some(FileDrag { vol: DESK_VOL, paths: vec![format!("{}/{}", DESK_DIR, e.name)] });
                }
            }
            if self.dnd.is_some() {
                self.dirty = true;
            }
        } else if let Some(d) = &self.drag {
            if let Some(i) = self.wins.len().checked_sub(1) {
                match *d {
                    Drag::Move { dx, dy } => {
                        let (w, h) = (self.wins[i].w, self.wins[i].h);
                        self.wins[i].max = false;
                        self.set_rect(i, x - dx, y - dy, w, h);
                    }
                    Drag::Resize { ox, oy, w, h } => {
                        let (wx, wy) = (self.wins[i].x, self.wins[i].y);
                        self.wins[i].max = false;
                        self.set_rect(i, wx, wy, w + x - ox, h + y - oy);
                    }
                    Drag::DeskIcon { .. } => {}
                    Drag::Client => {
                        if ev.dx != 0 || ev.dy != 0 {
                            let (cx, cy, _, _) = self.wins[i].client();
                            if let Content::App(a) = &mut self.wins[i].content {
                                a.drag(x - cx, y - cy);
                                self.dnd = a.drag_payload();
                            }
                            self.dirty = true;
                        }
                    }
                }
            }
        }
        if released & 1 != 0 {
            let dnd = self.dnd.take();
            let mut source = None;
            if let (Some(Drag::Client), Some(i)) = (&self.drag, self.wins.len().checked_sub(1)) {
                let (cx, cy, _, _) = self.wins[i].client();
                source = Some(self.wins[i].id);
                if let Content::App(a) = &mut self.wins[i].content {
                    out = a.release(x - cx, y - cy);
                }
                self.dirty = true;
            }
            self.drag = None;
            if let Some(d) = dnd {
                self.drop_files(d, source, x, y);
                self.dirty = true;
            }
        }
        // dock hover tooltip
        let hover = self.dock_rects().iter().position(|r| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3);
        if hover != self.hover_dock {
            self.hover_dock = hover;
            self.dirty = true;
        }
        // an open menu takes the pointer
        if let Some(m) = &mut self.menu {
            let mh = m.items.len() as i32 * MENU_ROW + 8;
            let inside = x >= m.x && x < m.x + m.w && y >= m.y && y < m.y + mh;
            let h = if inside {
                let i = ((y - m.y - 4).max(0) / MENU_ROW) as usize;
                if i < m.items.len() && !matches!(m.items[i].1, MenuTarget::Sep) {
                    Some(i)
                } else {
                    None
                }
            } else {
                None
            };
            if h != m.hover {
                m.hover = h;
                self.dirty = true;
            }
            if pressed != 0 {
                let target = h.map(|i| m.items[i].1);
                self.menu = None;
                self.dirty = true;
                if let Some(t) = target {
                    return self.run_menu(t);
                }
            } else if !self.dirty {
                self.move_cursor();
            }
            return None;
        }
        // top bar: app menu on the logo, power menu on the right
        if pressed & 1 != 0 && y < TOP {
            if x < 150 {
                self.open_menu(8, TOP - 2, self.apps_menu());
            } else if x >= sw - 44 {
                let items = vec![
                    (String::from("Settings"), MenuTarget::Open(AppId::Settings)),
                    (String::new(), MenuTarget::Sep),
                    (String::from("Restart"), MenuTarget::Reboot),
                    (String::from("Shut down"), MenuTarget::Shutdown),
                ];
                self.open_menu(sw - 190, TOP - 2, items);
            }
            return None;
        }
        if pressed & 2 != 0 && hover.is_none() {
            let items = self.right_click_menu(x, y);
            if !items.is_empty() {
                self.open_menu(x, y, items);
            }
            if self.hit_window(x, y).is_some() {
                let i = self.hit_window(x, y).unwrap();
                self.raise(i);
            }
            return None;
        }
        if pressed != 0 {
            if let Some(d) = hover {
                if pressed & 1 != 0 {
                    if DOCK[d].0 == AppId::Files && self.wins.last().map(|w| w.app) == Some(AppId::Files) {
                        // Files is in front already: another window
                        self.open_with(AppId::Files, Content::App(Box::new(Files::new())));
                    } else {
                        self.open(DOCK[d].0);
                    }
                }
            } else if self.hit_window(x, y).is_none() && y >= TOP && pressed & 1 != 0 {
                self.desk_click(x, y);
            } else if let Some(i) = self.hit_window(x, y) {
                self.raise(i);
                let i = self.wins.len() - 1;
                let w = &self.wins[i];
                let (lx, ly) = (x - w.x, y - w.y);
                if ly < TITLE_H && pressed & 1 != 0 {
                    let close_x = w.w - 20;
                    let max_x = w.w - 44;
                    if (lx - close_x).abs() <= 8 {
                        self.close(i);
                    } else if (lx - max_x).abs() <= 8 {
                        self.toggle_max(i);
                    } else {
                        let now = crate::time::uptime_ms();
                        let (t, px, py) = self.last_click;
                        if now - t < 400 && (px - x).abs() < 4 && (py - y).abs() < 4 {
                            self.toggle_max(i);
                        } else {
                            self.drag = Some(Drag::Move { dx: lx, dy: ly });
                        }
                        self.last_click = (now, x, y);
                    }
                } else if lx >= w.w - 14 && ly >= w.h - 14 && pressed & 1 != 0 {
                    self.drag = Some(Drag::Resize { ox: x, oy: y, w: w.w, h: w.h });
                } else {
                    let (cx, cy, _, _) = w.client();
                    let b = if pressed & 1 != 0 { 1 } else if pressed & 2 != 0 { 2 } else { 3 };
                    out = match &mut self.wins[i].content {
                        Content::Console => None,
                        Content::App(a) => a.click(x - cx, y - cy, b),
                    };
                    if b == 1 {
                        self.drag = Some(Drag::Client);
                    }
                }
                self.dirty = true;
            }
        }
        if ev.wheel != 0 {
            if let Some(i) = self.hit_window(x, y) {
                match &mut self.wins[i].content {
                    Content::Console => self.console.wheel(ev.wheel * 3),
                    Content::App(a) => a.wheel(ev.wheel * 3),
                }
                self.dirty = true;
            }
        }
        if !self.dirty {
            self.move_cursor();
        }
        out
    }

    fn apps_menu(&self) -> Vec<(String, MenuTarget)> {
        let mut v: Vec<(String, MenuTarget)> = DOCK.iter().map(|(a, n)| (String::from(*n), MenuTarget::Open(*a))).collect();
        v.push((String::new(), MenuTarget::Sep));
        v.push((String::from("Settings"), MenuTarget::Open(AppId::Settings)));
        v
    }

    fn open_menu(&mut self, x: i32, y: i32, items: Vec<(String, MenuTarget)>) {
        let w = items.iter().map(|i| Canvas::text_width(&i.0, Size::S16)).max().unwrap_or(80) + 40;
        let h = items.len() as i32 * MENU_ROW + 8;
        let x = x.min(self.frame.w - w - 4).max(2);
        let y = y.min(self.frame.h - h - 4).max(2);
        self.menu = Some(Menu { x, y, w, items, hover: None });
        self.dirty = true;
    }

    fn right_click_menu(&mut self, x: i32, y: i32) -> Vec<(String, MenuTarget)> {
        let Some(i) = self.hit_window(x, y) else {
            // the desktop itself
            if let Some(k) = self.desk_hit(x, y) {
                self.desk_sel = Some(k);
                return vec![
                    (String::from("Open"), MenuTarget::DeskOpen(k)),
                    (String::from("Show in Files"), MenuTarget::DeskFolder),
                ];
            }
            return vec![
                (String::from("Desktop folder"), MenuTarget::DeskFolder),
                (String::from("New note"), MenuTarget::NewNote),
                (String::from("Files"), MenuTarget::Open(AppId::Files)),
                (String::from("Settings"), MenuTarget::Open(AppId::Settings)),
                (String::new(), MenuTarget::Sep),
                (String::from("Restart"), MenuTarget::Reboot),
                (String::from("Shut down"), MenuTarget::Shutdown),
            ];
        };
        let w = &mut self.wins[i];
        let id = w.id;
        if y - w.y < TITLE_H {
            return vec![
                (String::from(if w.max { "Restore size" } else { "Maximize" }), MenuTarget::Max(id)),
                (String::from("Close"), MenuTarget::Close(id)),
            ];
        }
        let (cx, cy, _, _) = w.client();
        match &mut w.content {
            Content::Console => vec![
                (String::from("Paste"), MenuTarget::Win(id, 1)),
                (String::from("Copy last answer"), MenuTarget::Win(id, 2)),
                (String::from("Clear"), MenuTarget::Win(id, 3)),
            ],
            Content::App(a) => a.context_menu(x - cx, y - cy).into_iter().map(|(l, a)| if l.is_empty() { (l, MenuTarget::Sep) } else { (l, MenuTarget::Win(id, a)) }).collect(),
        }
    }

    fn run_menu(&mut self, t: MenuTarget) -> Option<shell::Outcome> {
        self.dirty = true;
        match t {
            MenuTarget::Sep => None,
            MenuTarget::Open(a) => {
                self.open(a);
                None
            }
            MenuTarget::NewNote => {
                self.open(AppId::Notes);
                None
            }
            MenuTarget::DeskOpen(k) => {
                self.desk_open(k);
                None
            }
            MenuTarget::DeskFolder => {
                let _ = crate::fs::mkdir(DESK_VOL, DESK_DIR);
                self.open_with(AppId::Files, Content::App(Box::new(Files::at(DESK_VOL, DESK_DIR))));
                None
            }
            MenuTarget::Reboot => Some(shell::Outcome::Reboot),
            MenuTarget::Shutdown => Some(shell::Outcome::Shutdown),
            MenuTarget::Close(id) => {
                if let Some(i) = self.wins.iter().position(|w| w.id == id) {
                    self.close(i);
                }
                None
            }
            MenuTarget::Max(id) => {
                if let Some(i) = self.wins.iter().position(|w| w.id == id) {
                    self.toggle_max(i);
                }
                None
            }
            MenuTarget::Win(id, a) => {
                let i = self.wins.iter().position(|w| w.id == id)?;
                match &mut self.wins[i].content {
                    Content::Console => {
                        match a {
                            1 => {
                                if let Some(t) = super::clip::text() {
                                    self.console.paste(&t);
                                }
                            }
                            2 => {
                                if let Some(t) = self.console.last_answer() {
                                    super::clip::set_text(t);
                                }
                            }
                            _ => self.console.clear(),
                        }
                        None
                    }
                    Content::App(app) => app.menu_action(a),
                }
            }
        }
    }

    fn draw_menu(&mut self) {
        let Some(m) = &self.menu else { return };
        let cv = &mut self.frame;
        let h = m.items.len() as i32 * MENU_ROW + 8;
        cv.round_rect(m.x + 3, m.y + 4, m.w, h, 10, rgb(0x04, 0x05, 0x09));
        cv.round_rect(m.x - 1, m.y - 1, m.w + 2, h + 2, 10, mix(BORDER, ACCENT, 60));
        cv.round_rect(m.x, m.y, m.w, h, 9, PANEL_HI);
        for (i, (label, t)) in m.items.iter().enumerate() {
            let y = m.y + 4 + i as i32 * MENU_ROW;
            if matches!(t, MenuTarget::Sep) {
                cv.fill(m.x + 10, y + MENU_ROW / 2, m.w - 20, 1, BORDER);
                continue;
            }
            if m.hover == Some(i) {
                cv.round_rect(m.x + 4, y, m.w - 8, MENU_ROW, 6, mix(PANEL_HI, ACCENT, 90));
            }
            let danger = matches!(t, MenuTarget::Shutdown | MenuTarget::Reboot) || label.starts_with("Delete");
            cv.text(m.x + 16, y + 5, label, if danger { WARN } else { TEXT }, Size::S16, false);
        }
    }

    // ------------------------------------------------- desktop icons, drag

    fn desk_refresh(&mut self) {
        if !self.desk_loaded {
            self.desk_items = crate::fs::list(DESK_VOL, DESK_DIR).map(|v| v.into_iter().filter(|e| !e.name.starts_with('.')).collect()).unwrap_or_default();
            self.desk_loaded = true;
            self.desk_sel = self.desk_sel.filter(|&k| k < self.desk_items.len());
        }
    }

    /// Icon cells, in columns from the top-right corner.
    fn desk_rects(&self) -> Vec<(i32, i32)> {
        let (_, ay, aw, ah) = self.area();
        let per_col = ((ah - 16) / CELL_H).max(1) as usize;
        (0..self.desk_items.len()).map(|k| (aw - 12 - CELL_W * (1 + (k / per_col) as i32), ay + 10 + CELL_H * (k % per_col) as i32)).collect()
    }

    fn desk_hit(&self, x: i32, y: i32) -> Option<usize> {
        self.desk_rects().iter().position(|&(cx, cy)| x >= cx && x < cx + CELL_W && y >= cy && y < cy + CELL_H)
    }

    fn desk_click(&mut self, x: i32, y: i32) {
        self.dirty = true;
        let Some(k) = self.desk_hit(x, y) else {
            self.desk_sel = None;
            return;
        };
        let now = crate::time::uptime_ms();
        let (t, px, py) = self.last_click;
        self.last_click = (now, x, y);
        if self.desk_sel == Some(k) && now - t < 450 && (px - x).abs() < 6 && (py - y).abs() < 6 {
            self.desk_open(k);
            return;
        }
        self.desk_sel = Some(k);
        self.drag = Some(Drag::DeskIcon { ox: x, oy: y, idx: k });
    }

    fn desk_open(&mut self, k: usize) {
        let Some(e) = self.desk_items.get(k).cloned() else { return };
        let path = format!("{}/{}", DESK_DIR, e.name);
        if e.dir {
            self.open_with(AppId::Files, Content::App(Box::new(Files::at(DESK_VOL, &path))));
        } else if let Err(er) = super::apps::files::open_file(DESK_VOL, path, &e.name, e.size as u64) {
            self.console.push(Entry::new(super::Kind::Warn, "Desktop", vec![er]));
        }
    }

    /// Files dropped at a screen point: on another window, a desktop
    /// folder icon, or the desktop (its folder). Always a move.
    fn drop_files(&mut self, d: FileDrag, source: Option<u32>, x: i32, y: i32) {
        if let Some(j) = self.hit_window(x, y) {
            if Some(self.wins[j].id) == source {
                return; // the source window handled its own drop
            }
            let (cx, cy, _, _) = self.wins[j].client();
            let took = match &mut self.wins[j].content {
                Content::App(a) => a.drop_files(&d, x - cx, y - cy),
                Content::Console => false,
            };
            if took {
                self.raise(j);
            }
            return;
        }
        if y < TOP || y >= self.frame.h - DOCK_H + 4 {
            return;
        }
        let dir = match self.desk_hit(x, y).and_then(|k| self.desk_items.get(k)) {
            Some(e) if e.dir && !(d.vol == DESK_VOL && d.paths.iter().any(|p| p.rsplit('/').next() == Some(e.name.as_str()) && p.starts_with(DESK_DIR))) => format!("{}/{}", DESK_DIR, e.name),
            _ => String::from(DESK_DIR),
        };
        // icons dragged around the desktop itself stay where they are
        if d.vol == DESK_VOL && d.paths.iter().all(|p| p.rsplit_once('/').map(|x| x.0) == Some(dir.as_str())) {
            return;
        }
        let _ = crate::fs::mkdir(DESK_VOL, DESK_DIR);
        let (n, err) = super::apps::files::transfer(d.vol, &d.paths, DESK_VOL, &dir, true);
        if let Some(e) = err {
            self.console.push(Entry::new(super::Kind::Warn, "could not move to the desktop", vec![e]));
        }
        if n > 0 {
            request(DeskReq::FilesChanged);
        }
        self.desk_loaded = false;
    }

    fn draw_desktop(&mut self) {
        self.desk_refresh();
        let rects = self.desk_rects();
        let dragging: Option<usize> = match (&self.drag, &self.dnd) {
            (Some(Drag::DeskIcon { idx, .. }), Some(_)) => Some(*idx),
            _ => None,
        };
        let target = if self.dnd.is_some() && self.hit_window(self.cursor.0, self.cursor.1).is_none() { self.desk_hit(self.cursor.0, self.cursor.1) } else { None };
        let cv = &mut self.frame;
        for (k, e) in self.desk_items.iter().enumerate() {
            let (x, y) = rects[k];
            let (cx, iy) = (x + CELL_W / 2, y + 6);
            if self.desk_sel == Some(k) || (target == Some(k) && e.dir) {
                cv.round_rect(x + 4, y + 2, CELL_W - 8, CELL_H - 4, 10, mix(BG, if target == Some(k) { GOOD } else { ACCENT }, 70));
            }
            let fade = dragging == Some(k);
            if e.dir {
                let c = if fade { DIM } else { WARN };
                cv.round_rect(cx - 20, iy + 6, 40, 30, 4, c);
                cv.round_rect(cx - 20, iy + 2, 16, 8, 2, c);
                cv.round_rect(cx - 20, iy + 11, 40, 25, 4, mix(c, TEXT, 60));
            } else {
                let c = if fade { DIM } else { TEXT };
                cv.round_rect(cx - 15, iy, 30, 38, 3, c);
                for l in 0..4 {
                    cv.fill(cx - 10, iy + 9 + l * 6, if l == 3 { 12 } else { 20 }, 2, BORDER);
                }
            }
            let mut name: String = e.name.clone();
            while Canvas::text_width(&name, Size::S16) > CELL_W - 8 && name.chars().count() > 3 {
                name.pop();
                if !name.ends_with('…') {
                    name.pop();
                    name.push('…');
                }
            }
            let tw = Canvas::text_width(&name, Size::S16);
            cv.text(cx - tw / 2 + 1, iy + 47, &name, rgb(0, 0, 0), Size::S16, false);
            cv.text(cx - tw / 2, iy + 46, &name, TEXT, Size::S16, false);
        }
    }

    /// The label that follows the pointer while files are dragged.
    fn draw_ghost(&mut self) {
        let Some(d) = &self.dnd else { return };
        let label = if d.paths.len() == 1 { format!("move {}", d.paths[0].rsplit('/').next().unwrap_or("")) } else { format!("move {} items", d.paths.len()) };
        let (x, y) = (self.cursor.0 + 16, self.cursor.1 + 18);
        let tw = Canvas::text_width(&label, Size::S16) + 16;
        let cv = &mut self.frame;
        cv.round_rect(x, y, tw, 24, 8, mix(PANEL_HI, ACCENT, 70));
        cv.text(x + 8, y + 4, &label, TEXT, Size::S16, false);
    }

    // ------------------------------------------------------------ drawing

    fn draw_top(&mut self) {
        let w = self.frame.w;
        let cv = &mut self.frame;
        cv.vgradient(0, 0, w, TOP, BG_TOP, BG);
        cv.fill(0, TOP - 1, w, 1, BORDER);
        crate::gfx::logo::icon(cv, PAD_X - 2, TOP / 2 - crate::gfx::logo::icon_h(22) / 2, 22, crate::gfx::logo::GREEN, 255);
        let x = cv.text(PAD_X + 24, 10, "AI-OS", TEXT, Size::S20, true);
        let _ = cv.text(x + 10, 13, env!("CARGO_PKG_VERSION"), DIM, Size::S16, false);
        let s = telemetry::last();
        let m = machine();
        let mut chips: Vec<(String, Color)> = vec![
            (format!("CPU {}%", s.load_pct), if s.load_pct > 80 { WARN } else { TEXT }),
            (format!("MEM {}/{} MB", s.mem_used >> 20, m.mem.total_usable >> 20), TEXT),
        ];
        if s.eff_mhz > 0 {
            chips.push((format!("{} MHz", s.eff_mhz), TEXT));
        }
        if let Some(t) = s.temp_c {
            chips.push((format!("{}°C", t), if t > 85 { BAD } else if t > 70 { WARN } else { TEXT }));
        }
        if let Some(wt) = s.pkg_watts_x10 {
            chips.push((format!("{}.{} W", wt / 10, wt % 10), TEXT));
        }
        let (ai_txt, ai_col) = crate::ai::chip();
        chips.push((ai_txt, ai_col));
        let mut cx = 170;
        let (_, mo, dd, hh, mm, _) = crate::time::civil(crate::time::local_now());
        let clock = format!("{}. {}  {:02}:{:02}", dd, ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"][(mo as usize + 11) % 12], hh, mm);
        let cw = Canvas::text_width(&clock, Size::S16) + 44;
        for (t, c) in chips {
            let tw = Canvas::text_width(&t, Size::S16) + 20;
            if cx + tw > w - cw - 30 {
                break;
            }
            cv.round_rect(cx, 8, tw, 24, 12, PANEL_HI);
            cv.text(cx + 10, 12, &t, c, Size::S16, false);
            cx += tw + 8;
        }
        cv.text(w - PAD_X - cw, 12, &clock, TEXT, Size::S16, false);
        // power button
        let (px, py) = (w - 26, TOP / 2);
        cv.circle(px, py, 9, if self.menu.is_some() { ACCENT } else { DIM });
        cv.circle(px, py, 7, BG_TOP);
        cv.fill(px - 4, py - 11, 8, 6, BG_TOP);
        cv.fill(px - 1, py - 10, 2, 9, if self.menu.is_some() { ACCENT } else { DIM });
    }

    fn draw_dock(&mut self) {
        let rects = self.dock_rects();
        let (fx, fy) = (rects[0].0 - 14, rects[0].1 - 8);
        let fw = rects.last().map(|r| r.0 + r.2 + 14).unwrap_or(0) - fx;
        let focused = self.wins.last().map(|w| w.app);
        let open: Vec<AppId> = self.wins.iter().map(|w| w.app).collect();
        let cv = &mut self.frame;
        cv.round_rect(fx - 1, fy - 1, fw + 2, DOCK_H - 4, 16, BORDER);
        cv.round_rect(fx, fy, fw, DOCK_H - 6, 15, mix(PANEL, BG, 80));
        for (i, (app, _)) in DOCK.iter().enumerate() {
            let (x, y, w, h) = rects[i];
            let hov = self.hover_dock == Some(i);
            let bg = if hov { PANEL_HI } else { PANEL };
            cv.round_rect(x, y, w, h, 12, bg);
            let (cx, cy) = (x + w / 2, y + h / 2);
            match app {
                AppId::Console => {
                    let s = 34;
                    crate::gfx::logo::icon(cv, cx - s / 2, cy - crate::gfx::logo::icon_h(s) / 2, s, crate::gfx::logo::GREEN, 255);
                }
                AppId::Monitor => {
                    for (k, bh) in [10, 18, 13, 24].iter().enumerate() {
                        cv.round_rect(x + 10 + k as i32 * 8, y + h - 10 - bh, 5, *bh, 2, if k == 3 { GOOD } else { ACCENT });
                    }
                }
                AppId::Files => {
                    cv.round_rect(x + 9, y + 15, w - 18, h - 26, 4, WARN);
                    cv.round_rect(x + 9, y + 12, 14, 6, 2, WARN);
                    cv.round_rect(x + 9, y + 19, w - 18, h - 30, 4, mix(WARN, TEXT, 60));
                }
                AppId::Notes => {
                    cv.round_rect(x + 13, y + 8, w - 26, h - 16, 3, TEXT);
                    for k in 0..4 {
                        cv.fill(x + 17, y + 14 + k * 6, if k == 3 { 10 } else { w - 34 }, 2, if k == 0 { AI } else { DIM });
                    }
                }
                AppId::Browser => {
                    cv.circle(cx, cy, 15, ACCENT);
                    cv.circle(cx, cy, 13, mix(ACCENT, BG, 150));
                    cv.fill(cx - 13, cy - 1, 26, 2, ACCENT);
                    cv.fill(cx - 1, cy - 13, 2, 26, ACCENT);
                    for (dx, r) in [(0, 6), (0, 10)] {
                        let _ = dx;
                        cv.fill(cx - r, cy - 7, 2 * r, 1, ACCENT);
                        cv.fill(cx - r, cy + 6, 2 * r, 1, ACCENT);
                    }
                }
                AppId::Settings => {
                    cv.circle(cx, cy, 13, DIM);
                    for k in 0..8 {
                        let (dx, dy) = [(0, -15), (11, -11), (15, 0), (11, 11), (0, 15), (-11, 11), (-15, 0), (-11, -11)][k];
                        cv.circle(cx + dx, cy + dy, 3, DIM);
                    }
                    cv.circle(cx, cy, 6, PANEL);
                }
                AppId::Circuits => {
                    let c = rgb(0x7d, 0xcf, 0xff);
                    cv.fill(x + 10, y + h / 2 - 2, w - 20, 4, c);
                    cv.fill(x + w / 2 - 2, y + 10, 4, h / 2 - 8, c);
                    cv.circle(x + 12, y + h / 2, 5, GOOD);
                    cv.circle(x + w - 12, y + h / 2, 5, GOOD);
                    cv.diamond(x + w / 2, y + h / 2, 9, AI);
                }
                AppId::Sheets => {
                    cv.round_rect(x + 10, y + 10, w - 20, h - 20, 4, mix(TEXT, GOOD, 60));
                    for k in 0..3 {
                        cv.fill(x + 10, y + 19 + k * 8, w - 20, 1, BG);
                    }
                    cv.fill(x + 21, y + 10, 1, h - 20, BG);
                    cv.fill(x + 10, y + 10, w - 20, 9, GOOD);
                }
                AppId::Paint => {
                    cv.round_rect(x + 9, y + 11, w - 18, h - 22, 13, mix(TEXT, WARN, 40));
                    for (k, c) in [BAD, GOOD, ACCENT, AI].iter().enumerate() {
                        cv.circle(x + 17 + (k as i32 % 2) * 9, y + 19 + (k as i32 / 2) * 9, 3, *c);
                    }
                    cv.circle(x + w - 17, y + h - 17, 5, BG);
                }
                AppId::Breach => {
                    // a crosshair over a red-lit corridor
                    cv.round_rect(x + 8, y + 8, w - 16, h - 16, 6, rgb(0x3a, 0x12, 0x10));
                    cv.fill(x + 12, y + h / 2 + 2, w - 24, h / 2 - 14, rgb(0x5a, 0x22, 0x18));
                    let (cx, cy) = (x + w / 2, y + h / 2);
                    let c = rgb(0xff, 0x6a, 0x30);
                    cv.circle(cx, cy, 10, c);
                    cv.circle(cx, cy, 8, rgb(0x3a, 0x12, 0x10));
                    cv.fill(cx - 15, cy - 1, 11, 2, c);
                    cv.fill(cx + 5, cy - 1, 11, 2, c);
                    cv.fill(cx - 1, cy - 15, 2, 11, c);
                    cv.fill(cx - 1, cy + 5, 2, 11, c);
                }
                AppId::Fish => {
                    // a fish jumping out of a lake at sunset, a rod above
                    cv.round_rect(x + 8, y + 8, w - 16, h - 16, 6, rgb(0xf0, 0x9a, 0x58));
                    cv.fill(x + 10, y + h / 2 + 4, w - 20, h / 2 - 14, rgb(0x1e, 0x5a, 0x8a));
                    cv.circle(x + w / 2, y + h / 2 + 2, 7, rgb(0xff, 0xe0, 0x90));
                    cv.fill(x + 10, y + h / 2 + 4, w - 20, 2, rgb(0x6a, 0xa8, 0xd8));
                    let (fx, fy) = (x + w / 2 - 2, y + h / 2 + 10);
                    for k in 0..7 {
                        cv.fill(fx - 8 + k, fy - k / 2, 14 - k, 2 + k / 2, rgb(0xd0, 0xd8, 0xe0));
                    }
                    cv.fill(fx - 12, fy - 3, 4, 6, rgb(0xd0, 0xd8, 0xe0));
                    cv.fill(fx + 3, fy - 2, 2, 2, rgb(0x10, 0x10, 0x10));
                    cv.line(x + 12, y + h - 14, x + w - 14, y + 12, rgb(0x5a, 0x3a, 0x20));
                    cv.line(x + 13, y + h - 14, x + w - 13, y + 12, rgb(0x5a, 0x3a, 0x20));
                    cv.line(x + w - 14, y + 12, x + w - 12, y + h / 2 + 6, rgb(0xf0, 0xf0, 0xf0));
                    cv.circle(x + w - 12, y + h / 2 + 6, 2, rgb(0xe0, 0x20, 0x20));
                }
                AppId::Farm => {
                    // a red barn on a green field under the night sky
                    cv.round_rect(x + 8, y + 8, w - 16, h - 16, 6, rgb(0x1a, 0x24, 0x48));
                    cv.fill(x + 10, y + h / 2 + 6, w - 20, h / 2 - 16, rgb(0x4c, 0x8c, 0x34));
                    let (bx, by, bw) = (x + w / 2 - 12, y + h / 2 - 8, 24);
                    cv.fill(bx, by, bw, 20, rgb(0xb0, 0x30, 0x28));
                    for k in 0..7 {
                        cv.fill(bx - 2 + k * 2, by - 2 - k * 2, bw + 4 - k * 4, 2, rgb(0x6a, 0x3a, 0x28));
                    }
                    cv.fill(bx + 8, by + 8, 8, 12, rgb(0x4a, 0x2a, 0x18));
                    cv.fill(bx + 8, by + 13, 8, 1, rgb(0xe0, 0xd0, 0xa0));
                    cv.circle(x + w - 17, y + 16, 4, rgb(0xf0, 0xf0, 0xd8));
                    for k in 0..5 {
                        cv.fill(x + 12 + k * 4, y + h - 18, 1, 6, rgb(0xd8, 0xb8, 0x80));
                    }
                    cv.fill(x + 11, y + h - 16, 18, 1, rgb(0xd8, 0xb8, 0x80));
                }
                AppId::Learning => {
                    // a rising learning curve over a small grid
                    cv.round_rect(x + 9, y + 9, w - 18, h - 18, 6, mix(PANEL_HI, BG, 40));
                    for k in 1..3 {
                        cv.fill(x + 12, y + 9 + k * (h - 18) / 3, w - 24, 1, BORDER);
                    }
                    let pts = [(12, 34), (18, 30), (24, 31), (30, 22), (36, 17)];
                    for i in 1..pts.len() {
                        let (a, b) = (pts[i - 1], pts[i]);
                        cv.line(x + a.0, y + a.1, x + b.0, y + b.1, GOOD);
                        cv.line(x + a.0, y + a.1 + 1, x + b.0, y + b.1 + 1, GOOD);
                    }
                    cv.diamond(x + 36, y + 15, 5, AI);
                }
                AppId::Calc => {
                    cv.round_rect(x + 12, y + 9, w - 24, h - 18, 4, BORDER);
                    cv.fill(x + 15, y + 12, w - 30, 7, CYAN);
                    for r in 0..2 {
                        for c in 0..3 {
                            cv.fill(x + 15 + c * 7, y + 23 + r * 7, 5, 5, if c == 2 { WARN } else { TEXT });
                        }
                    }
                }
            }
            if open.contains(app) {
                cv.round_rect(cx - 3, y + h + 1, 6, 3, 1, if focused == Some(*app) { ACCENT } else { DIM });
            }
        }
        if let Some(i) = self.hover_dock {
            let label = DOCK[i].1;
            let (x, y, w, _) = rects[i];
            let tw = Canvas::text_width(label, Size::S16) + 16;
            let tx = x + w / 2 - tw / 2;
            cv.round_rect(tx, y - 38, tw, 24, 8, PANEL_HI);
            cv.text(tx + 8, y - 34, label, TEXT, Size::S16, false);
        }
    }

    fn draw_windows(&mut self) {
        let n = self.wins.len();
        for i in 0..n {
            let focused = i + 1 == n;
            // content
            {
                let win = &mut self.wins[i];
                match &mut win.content {
                    Content::Console => self.console.render_into(&mut win.canvas),
                    Content::App(a) => {
                        a.set_focus(focused && self.menu.is_none());
                        a.render(&mut win.canvas)
                    }
                }
            }
            let title = match &self.wins[i].content {
                Content::Console => Surface::title(&self.console),
                Content::App(a) => a.title(),
            };
            let win = &self.wins[i];
            let cv = &mut self.frame;
            let (x, y, w, h) = (win.x, win.y, win.w, win.h);
            // shadow, frame, title bar
            cv.round_rect(x - 3, y - 1, w + 6, h + 7, 13, rgb(0x05, 0x06, 0x0b));
            cv.round_rect(x, y, w, h, 10, if focused { mix(BORDER, ACCENT, 70) } else { BORDER });
            cv.round_rect(x + 1, y + 1, w - 2, TITLE_H + 8, 9, if focused { PANEL_HI } else { PANEL });
            let tc = if focused { TEXT } else { DIM };
            cv.set_clip(x + 12, y, w - 70, TITLE_H);
            let tx = if win.app == AppId::Console {
                crate::gfx::logo::icon(cv, x + 13, y + TITLE_H / 2 - crate::gfx::logo::icon_h(18) / 2, 18, if focused { crate::gfx::logo::GREEN } else { DIM }, 255);
                x + 38
            } else {
                x + 14
            };
            cv.text(tx, y + 7, &title, tc, Size::S16, focused);
            cv.reset_clip();
            let (cx_close, cx_max, cyb) = (x + w - 20, x + w - 44, y + TITLE_H / 2);
            cv.circle(cx_close, cyb, 6, if focused { BAD } else { FAINT });
            cv.circle(cx_max, cyb, 6, if focused { GOOD } else { FAINT });
            let (ccx, ccy, _, _) = win.client();
            cv.blit(&win.canvas, ccx, ccy);
            // resize grip
            for k in 0..3 {
                cv.fill(x + w - 6 - k * 4, y + h - 4, 2, 2, FAINT);
            }
        }
    }

    pub fn render(&mut self) {
        let t0 = crate::arch::rdtsc();
        self.frame.px.copy_from_slice(&self.wall.px);
        self.frame.reset_clip();
        self.draw_desktop();
        self.draw_windows();
        self.draw_top();
        self.draw_dock();
        self.draw_menu();
        self.draw_ghost();
        self.screen.present_all(&self.frame);
        self.cursor_on_fb = None;
        self.draw_cursor();
        let us = crate::time::cycles_to_ns(crate::arch::rdtsc() - t0) / 1000;
        telemetry::FRAME_US.store(us, core::sync::atomic::Ordering::Relaxed);
        self.dirty = false;
    }

    /// Cursor-only update: restore the old spot from the frame, draw anew.
    fn move_cursor(&mut self) {
        if let Some((ox, oy)) = self.cursor_on_fb.take() {
            self.screen.present(&self.frame, ox, oy, 12, 19);
        }
        self.draw_cursor();
    }

    fn draw_cursor(&mut self) {
        if !crate::hw::mouse::present() || self.grabbed() {
            return;
        }
        let (cx, cy) = self.cursor;
        let info = self.screen.info;
        let fb = info.base as *mut u32;
        for (dy, row) in ARROW.iter().enumerate() {
            for (dx, ch) in row.bytes().enumerate() {
                let (px, py) = (cx + dx as i32, cy + dy as i32);
                if px >= info.width as i32 || py >= info.height as i32 {
                    continue;
                }
                let c: u32 = match ch {
                    b'#' => 0x0010_1018,
                    b'.' => 0x00f0_f2ff,
                    _ => continue,
                };
                unsafe { fb.add(py as usize * info.stride as usize + px as usize).write_volatile(c) };
            }
        }
        self.cursor_on_fb = Some((cx, cy));
    }

    /// Screen contents for remote tools: u32 width, u32 height, then runs
    /// of (count 1..=255, r, g, b).
    pub fn snapshot(&self) -> Vec<u8> {
        let cv = &self.frame;
        let mut out = Vec::with_capacity(64 * 1024);
        out.extend_from_slice(&(cv.w as u32).to_le_bytes());
        out.extend_from_slice(&(cv.h as u32).to_le_bytes());
        let px = &cv.px;
        let mut i = 0;
        while i < px.len() {
            let p = px[i];
            let mut n = 1;
            while n < 255 && i + n < px.len() && px[i + n] == p {
                n += 1;
            }
            out.extend_from_slice(&[n as u8, (p >> 16) as u8, (p >> 8) as u8, p as u8]);
            i += n;
        }
        out
    }
}

const PAD_X: i32 = 16;
