//! The application: tabs, commands, dialogs and background work.

use crate::{
    audio::{Player, Recorder},
    canvas::{Ask, Sample, Tab, color_image, feed_pen},
    export,
    hwr::{self, Recognizer, What},
    icons as ic,
    library::Library,
    model::*,
    pen::{PenEvent, PenHub},
    render::{self, Assets, Pool, Scene},
    store,
    sys::{self, Config, Lang, Preset, Release},
    ui as look,
};
use crate::model::{Id, Rgba};
use eframe::egui::{self, *};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Tool {
    Pen,
    Pencil,
    Highlighter,
    Eraser,
    Shape,
    Lasso,
    Text,
    Image,
    Elements,
    Tape,
    Laser,
    Hand,
}

impl Tool {
    pub fn key(self) -> &'static str {
        match self {
            Tool::Pen => "pen",
            Tool::Pencil => "pencil",
            Tool::Highlighter => "highlighter",
            Tool::Eraser => "eraser",
            Tool::Shape => "shape",
            Tool::Lasso => "lasso",
            Tool::Text => "text",
            Tool::Image => "image",
            Tool::Elements => "elements",
            Tool::Tape => "tape",
            Tool::Laser => "laser",
            Tool::Hand => "hand",
        }
    }
    pub fn inks(self) -> bool {
        matches!(self, Tool::Pen | Tool::Pencil | Tool::Highlighter | Tool::Eraser | Tool::Shape | Tool::Tape)
    }
    pub fn sized(self) -> bool {
        matches!(self, Tool::Pen | Tool::Pencil | Tool::Highlighter | Tool::Shape)
    }
    fn default_preset(self) -> Preset {
        let (color, width) = match self {
            Tool::Highlighter => ([255, 214, 40, 255], 14.0),
            Tool::Pencil => ([60, 64, 70, 255], 1.6),
            Tool::Tape => ([222, 150, 60, 255], 1.0),
            Tool::Shape => ([24, 28, 36, 255], 1.8),
            _ => ([24, 28, 36, 255], 1.8),
        };
        Preset { color, width }
    }
    pub fn default_widths(self) -> [f32; 3] {
        match self {
            Tool::Highlighter => [8.0, 14.0, 24.0],
            Tool::Pencil => [1.0, 1.6, 3.0],
            _ => [1.0, 1.8, 3.4],
        }
    }
}

/// State every screen may use.
pub struct Shared {
    pub cfg: Config,
    pub cfg_dirty: bool,
    pub pool: Pool,
    pub tool: Tool,
    pub last_tool: Tool,
    pub pen_brush: Brush,
    pub samples: Vec<Sample>,
    pub stroke_t0: u32,
    pub finger: bool,
    pub pen_seen: Option<Instant>,
    pub pen_eraser: bool,
    pub debug_pen: bool,
    pub eraser_size: f32,
    pub erase_whole: bool,
    pub erase_hl_only: bool,
    pub eraser_once: bool,
    pub lasso_box: bool,
    /// Lasso picks up: handwriting, highlighter, text and pictures.
    pub lasso_kinds: [bool; 3],
    pub shape_fill: bool,
    pub shape_dashed: bool,
    pub clip: Vec<Arc<Item>>,
    /// Notebook the copied items came from.
    pub clip_dir: PathBuf,
    /// What went to the system clipboard with them.
    pub clip_mark: String,
    pub copy_out: Option<String>,
    pub asks: Vec<Ask>,
    /// Show paper dark, because the theme is.
    pub night: bool,
    /// Which models are installed: text, math.
    pub models: [bool; 2],
    pub toasts: Vec<(String, Instant, bool)>,
}

impl Shared {
    pub fn t(&self, th: &'static str, en: &'static str) -> &'static str {
        if self.cfg.lang == Lang::Th { th } else { en }
    }
    pub fn preset(&self, t: Tool) -> Preset {
        self.cfg.presets.get(t.key()).copied().unwrap_or_else(|| t.default_preset())
    }
    pub fn set_preset(&mut self, t: Tool, p: Preset) {
        self.cfg.presets.insert(t.key().into(), p);
        self.cfg_dirty = true;
    }
    pub fn pick_tool(&mut self, t: Tool) {
        if self.tool != t {
            self.last_tool = self.tool;
            self.tool = t;
        }
    }
    pub fn curve(&self, p: f32) -> f32 {
        p.clamp(0.0, 1.0).powf(self.cfg.pressure_curve.clamp(0.3, 3.0))
    }
    pub fn pen_active(&self) -> bool {
        self.pen_seen.is_some_and(|t| t.elapsed() < Duration::from_millis(700))
    }
    pub fn lasso_takes(&self, i: &Item) -> bool {
        match &i.kind {
            Kind::Stroke(s) if s.brush == Brush::Highlighter => self.lasso_kinds[1],
            Kind::Stroke(_) => self.lasso_kinds[0],
            _ => self.lasso_kinds[2],
        }
    }
    pub fn toast(&mut self, s: impl Into<String>) {
        self.toasts.push((s.into(), Instant::now(), false));
    }
    pub fn fail(&mut self, s: impl Into<String>) {
        let s = s.into();
        log::warn!("{s}");
        self.toasts.push((s, Instant::now(), true));
    }
}

macro_rules! commands {
    ($($v:ident $id:literal $th:literal $en:literal $key:literal),* $(,)?) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Cmd { $($v),* }
        impl Cmd {
            pub const ALL: &'static [(Cmd, &'static str, &'static str, &'static str, &'static str)] = &[$((Cmd::$v, $id, $th, $en, $key)),*];
        }
    };
}

commands! {
    Pen "pen" "ปากกา" "Pen" "P",
    Pencil "pencil" "ดินสอ" "Pencil" "N",
    Highlighter "highlighter" "ไฮไลต์" "Highlighter" "H",
    Eraser "eraser" "ยางลบ" "Eraser" "E",
    Shape "shape" "รูปทรง" "Shapes" "S",
    Lasso "lasso" "บ่วงเลือก" "Lasso" "V",
    Text "text" "ข้อความ" "Text" "T",
    Image "image" "รูปภาพ" "Image" "I",
    Elements "elements" "สติกเกอร์" "Elements" "K",
    Tape "tape" "เทปปิดคำตอบ" "Study tape" "B",
    Graph "graph" "กราฟสมการ" "Graph of an equation" "G",
    Ruler "ruler" "ไม้บรรทัด" "Ruler" "R",
    Laser "laser" "เลเซอร์" "Laser pointer" "L",
    Hand "hand" "เลื่อนหน้า / อ่านอย่างเดียว" "Pan / read only" "M",
    Undo "undo" "เลิกทำ" "Undo" "Ctrl+Z",
    Redo "redo" "ทำซ้ำ" "Redo" "Ctrl+Shift+Z",
    Redo2 "redo2" "ทำซ้ำ (สำรอง)" "Redo (alternative)" "Ctrl+Y",
    SelectAll "select-all" "เลือกทั้งหน้า" "Select all" "Ctrl+A",
    Duplicate "duplicate" "ทำสำเนาที่เลือก" "Duplicate selection" "Ctrl+D",
    Delete "delete" "ลบที่เลือก" "Delete selection" "Delete",
    Convert "convert" "แปลงลายมือเป็นข้อความ" "Handwriting to text" "Ctrl+Shift+C",
    Math "math" "แปลงลายมือเป็นสมการ" "Handwriting to math" "Ctrl+Shift+M",
    Tune "tune" "ปรับจูนตามลายมือของฉัน" "Learn my handwriting" "Ctrl+Shift+H",
    NewNote "new" "สมุดใหม่" "New notebook" "Ctrl+N",
    Library "library" "คลังเอกสาร / แท็บใหม่" "Library / new tab" "Ctrl+T",
    CloseTab "close-tab" "ปิดแท็บ" "Close tab" "Ctrl+W",
    NextTab "next-tab" "แท็บถัดไป" "Next tab" "Ctrl+Tab",
    PrevTab "prev-tab" "แท็บก่อนหน้า" "Previous tab" "Ctrl+Shift+Tab",
    Find "find" "ค้นหา" "Search" "Ctrl+F",
    Save "save" "บันทึกทันที" "Save now" "Ctrl+S",
    Export "export" "ส่งออก PDF" "Export PDF" "Ctrl+E",
    Import "import" "นำเข้าไฟล์" "Import file" "Ctrl+O",
    AddPage "add-page" "เพิ่มหน้า" "Add page" "Ctrl+Enter",
    NextPage "next-page" "หน้าถัดไป" "Next page" "PageDown",
    PrevPage "prev-page" "หน้าก่อนหน้า" "Previous page" "PageUp",
    Bookmark "bookmark" "คั่นหน้านี้" "Bookmark page" "Ctrl+B",
    Sidebar "sidebar" "แถบหน้า" "Page sidebar" "Ctrl+Shift+S",
    ZoomIn "zoom-in" "ซูมเข้า" "Zoom in" "Ctrl+Plus",
    ZoomIn2 "zoom-in2" "ซูมเข้า (สำรอง)" "Zoom in (alternative)" "Ctrl+Equals",
    ZoomOut "zoom-out" "ซูมออก" "Zoom out" "Ctrl+Minus",
    ZoomFit "zoom-fit" "พอดีหน้าจอ" "Fit page" "Ctrl+0",
    Neat "neat" "สวยอัตโนมัติ เปิด/ปิด" "Neat writing on/off" "Ctrl+Shift+B",
    Geometry "geometry" "โหมดเรขาคณิต: จัดเส้นและรูปทันที ไม่แปลงตัวหนังสือ" "Geometry mode: exact lines and figures at once, writing untouched" "Ctrl+Shift+G",
    Dark "dark" "สลับโหมดมืด" "Dark mode on/off" "Ctrl+Shift+D",
    Thinner "thinner" "เส้นบางลง" "Thinner" "OpenBracket",
    Thicker "thicker" "เส้นหนาขึ้น" "Thicker" "CloseBracket",
    Record "record" "อัดเสียง" "Record audio" "Ctrl+R",
    Present "present" "โหมดนำเสนอ" "Presentation mode" "F5",
    Share "share" "ส่งหน้ากระดาษให้ STUDIO เปิด/ปิด" "Send the paper to STUDIO on/off" "",
    Fullscreen "fullscreen" "เต็มจอ" "Full screen" "F11",
    Paper "paper" "เปลี่ยนกระดาษ" "Change paper" "",
    Print "print" "พิมพ์" "Print" "Ctrl+P",
    Rename "rename" "เปลี่ยนชื่อสมุด" "Rename notebook" "",
    Tools "tools" "จัดแถบเครื่องมือ" "Arrange the tool bar" "Ctrl+Shift+T",
    Settings "settings" "ตั้งค่า" "Settings" "Ctrl+Comma",
}

pub fn parse_key(s: &str) -> Option<KeyboardShortcut> {
    let mut m = Modifiers::NONE;
    let mut parts: Vec<&str> = s.split('+').collect();
    let key = parts.pop()?;
    for p in parts {
        match p {
            "Ctrl" => m.command = true,
            "Shift" => m.shift = true,
            "Alt" => m.alt = true,
            _ => return None,
        }
    }
    Some(KeyboardShortcut::new(m, Key::from_name(key)?))
}

pub fn key_text(m: Modifiers, k: Key) -> String {
    let mut s = String::new();
    if m.command || m.ctrl {
        s += "Ctrl+";
    }
    if m.alt {
        s += "Alt+";
    }
    if m.shift {
        s += "Shift+";
    }
    s + k.name()
}

pub enum Msg {
    Ipc(String),
    Import { files: Vec<PathBuf>, into: Dest },
    Imported { path: Option<PathBuf>, err: Option<String> },
    Pages { nb: Id, at: usize, pages: Vec<Page>, err: Option<String> },
    InsertImage(PathBuf),
    Library(PathBuf),
    ExportTo { to: PathBuf, job: Job },
    Exported(Result<PathBuf, String>),
    Read { ticket: u64, res: Result<String, String> },
    /// Lines read in the background, ready to replace their ink.
    Tuned { ticket: u64, text: String },
    Neat { nb: Id, page: Id, lines: Vec<crate::canvas::Outcome> },
    Indexed { nb: Id, page: Id, text: String },
    Saved { path: PathBuf, failed: Option<(String, Vec<Id>)> },
    Update(Result<Option<Release>, String>, bool),
    Installed(Result<(), String>),
    Model(What, Result<(), String>),
    Text(String),
}

#[derive(Clone)]
pub enum Dest {
    /// New notebooks in this folder.
    Folder(PathBuf),
    /// Pages of the open notebook, inserted at this position.
    Pages(usize),
}

#[derive(Clone)]
pub enum Job {
    Pdf(Vec<usize>),
    Png(Vec<usize>),
    Pack,
    Print(Vec<usize>),
    Selection(Vec<Arc<Item>>),
}

enum SaveMsg {
    Job(Box<SaveJob>),
    /// Answered once everything before it is on disk.
    Sync(mpsc::Sender<()>),
}

struct SaveJob {
    dir: PathBuf,
    nb: Notebook,
    assets: Arc<Assets>,
}

pub struct Convert {
    ticket: u64,
    what: What,
    page: usize,
    ids: HashSet<Id>,
    ink: Vec<Arc<Item>>,
    text: Option<Result<String, String>>,
    preview: Option<(String, TextureHandle)>,
    font: String,
    keep: bool,
}

#[derive(PartialEq, Clone, Copy)]
pub enum Panel {
    Pages,
    Outline,
    Bookmarks,
    Audio,
}

pub struct App {
    pub s: Shared,
    pub hub: PenHub,
    pub tabs: Vec<Tab>,
    /// `None` shows the library.
    pub open: Option<usize>,
    pub lib: Library,
    pub tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
    saver: Option<mpsc::Sender<SaveMsg>>,
    saver_thread: Option<std::thread::JoinHandle<()>>,
    pub rec: Arc<Recognizer>,
    pub panel: Option<Panel>,
    pub present: bool,
    pub recorder: Option<(Recorder, PathBuf)>,
    pub player: Option<Player>,
    pub convert: Option<Convert>,
    pub want_model: Option<What>,
    pub dock: crate::dock::DockState,
    pub plot: Option<crate::plot::Plot>,
    pub tune: Option<crate::tune::Tune>,
    pub model_dl: Option<(What, Arc<AtomicU64>)>,
    pub settings: bool,
    pub settings_tab: u8,
    pub rebind: Option<&'static str>,
    pub export: Option<ExportDlg>,
    pub new_dlg: Option<NewDlg>,
    pub template_dlg: Option<NewDlg>,
    pub find: Option<String>,
    pub find_focus: bool,
    pub release: Option<Release>,
    pub installing: Option<Arc<AtomicU64>>,
    pub restart: bool,
    pub heading: Option<(usize, String)>,
    pub elements: Vec<Element>,
    pub updating_check: bool,
    pen_down: bool,
    mouse_down: bool,
    force: Option<f32>,
    last_pos: (Pos2, f64),
    speed: f32,
    index_busy: bool,
    neat_busy: bool,
    warmed: bool,
    frame_ms: Option<f32>,
    /// When a model last ran; it is dropped from memory after a minute of rest.
    pub model_used: Option<Instant>,
    ticket: u64,
    quitting: bool,
    pub models: [bool; 2],
    script: Option<crate::script::Script>,
}

pub struct ExportDlg {
    pub kind: u8,
    pub range: String,
}

pub struct NewDlg {
    pub name: String,
    pub paper: Paper,
    pub color: Rgba,
    pub size: usize,
    pub landscape: bool,
    pub endless: bool,
    pub cover: u8,
    pub thumbs: HashMap<(u8, u8), TextureHandle>,
}

impl Convert {
    pub fn ready(&self) -> bool {
        self.text.is_some()
    }
}

impl Default for NewDlg {
    fn default() -> Self {
        Self { name: String::new(), paper: Paper::Dotted, color: look::PAPER_COLORS[0], size: 0, landscape: false, endless: false, cover: 0, thumbs: HashMap::new() }
    }
}

pub const SIZES: [(&str, [f32; 2]); 7] = [
    ("A4", A4),
    ("A5", [420.0, 595.0]),
    ("A3", [842.0, 1191.0]),
    ("Letter", [612.0, 792.0]),
    ("16:9", [960.0, 540.0]),
    ("4:3", [800.0, 600.0]),
    ("Whiteboard", [3600.0, 2400.0]),
];

impl NewDlg {
    pub fn page(&self) -> ([f32; 2], Background) {
        let mut s = SIZES[self.size].1;
        if self.landscape && s[0] < s[1] {
            s.swap(0, 1);
        }
        (s, Background::Paper { kind: self.paper, color: self.color })
    }
}

pub struct Element {
    pub items: Vec<Arc<Item>>,
    pub file: Option<PathBuf>,
    pub tex: Option<TextureHandle>,
}

/// Run a future from a file dialog without an async runtime.
fn block_on<F: Future>(f: F) -> F::Output {
    struct W(std::thread::Thread);
    impl std::task::Wake for W {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let w = Arc::new(W(std::thread::current())).into();
    let mut cx = std::task::Context::from_waker(&w);
    let mut f = std::pin::pin!(f);
    loop {
        match f.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(v) => return v,
            std::task::Poll::Pending => std::thread::park(),
        }
    }
}

fn run_saver(rx: mpsc::Receiver<SaveMsg>, tx: mpsc::Sender<Msg>, ctx: Context) {
    // One thread, in order: an older version can never overwrite a newer one.
    while let Ok(m) = rx.recv() {
        let mut j = match m {
            SaveMsg::Job(j) => j,
            SaveMsg::Sync(t) => {
                let _ = t.send(());
                continue;
            }
        };
        let ids: Vec<Id> = j.nb.pages.iter().filter(|p| p.dirty).map(|p| p.id).collect();
        let r = store::save(&j.dir, &mut j.nb);
        if r.is_ok()
            && let Some(p) = j.nb.pages.first()
        {
            let mut p = p.clone();
            if store::load_page(&j.dir, &mut p).is_ok() {
                let png = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render::png(&Scene::of(&p, &j.assets).whole(320.0))));
                if let Ok(b) = png {
                    let _ = store::write_atomic(&j.dir.join("thumb.png"), &b);
                }
            }
        }
        let _ = tx.send(Msg::Saved { path: j.dir, failed: r.err().map(|e| (e.to_string(), ids)) });
        ctx.request_repaint();
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Vec<String>, script: Option<crate::script::Script>) -> Self {
        use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
        let ctx = cc.egui_ctx.clone();
        let mut cfg = Config::load();
        ctx.set_fonts(look::fonts());
        look::apply(&ctx, &cfg);
        if let Err(e) = std::fs::create_dir_all(&cfg.library) {
            log::warn!("{}: {e}", cfg.library.display());
        }
        let (tx, rx) = mpsc::channel();
        let c = ctx.clone();
        let hub = PenHub::new(move || c.request_repaint());
        hub.attach(cc.display_handle().ok().map(|h| h.as_raw()), cc.window_handle().ok().map(|h| h.as_raw()));
        let (t, c) = (tx.clone(), ctx.clone());
        if let Err(e) = sys::listen(sys::Role::Gui, move |m| {
            let _ = t.send(Msg::Ipc(m.to_string()));
            c.request_repaint();
        }) {
            log::warn!("single instance: {e}");
        }
        let (stx, srx) = mpsc::channel();
        let (t, c) = (tx.clone(), ctx.clone());
        let saver_thread = std::thread::Builder::new().name("save".into()).stack_size(8 << 20).spawn(move || run_saver(srx, t, c)).ok();
        let models = sys::models_dir();
        let tabs = std::mem::take(&mut cfg.open_tabs);
        let mut a = Self {
            lib: Library::new(&cfg),
            s: Shared {
                cfg,
                cfg_dirty: false,
                pool: Pool::new(),
                tool: Tool::Pen,
                last_tool: Tool::Pen,
                pen_brush: Brush::Fountain,
                samples: vec![],
                stroke_t0: 0,
                finger: false,
                pen_seen: None,
                pen_eraser: false,
                debug_pen: false,
                eraser_size: 18.0,
                erase_whole: false,
                erase_hl_only: false,
                eraser_once: false,
                lasso_box: false,
                lasso_kinds: [true; 3],
                shape_fill: false,
                shape_dashed: false,
                clip: vec![],
                clip_dir: PathBuf::new(),
                clip_mark: String::new(),
                copy_out: None,
                asks: vec![],
                night: false,
                models: [false; 2],
                toasts: vec![],
            },
            hub,
            tabs: vec![],
            open: None,
            tx,
            rx,
            saver: Some(stx),
            saver_thread,
            rec: {
                let r = Recognizer::new(models);
                r.set_hand(crate::hand::Hand::load(&sys::hand_file()));
                r
            },
            panel: None,
            present: false,
            recorder: None,
            player: None,
            convert: None,
            want_model: None,
            dock: Default::default(),
            plot: None,
            tune: None,
            model_dl: None,
            settings: false,
            settings_tab: 0,
            rebind: None,
            export: None,
            new_dlg: None,
            template_dlg: None,
            find: None,
            find_focus: false,
            release: None,
            installing: None,
            restart: false,
            heading: None,
            elements: vec![],
            updating_check: false,
            pen_down: false,
            mouse_down: false,
            force: None,
            last_pos: (Pos2::ZERO, 0.0),
            speed: 0.0,
            index_busy: false,
            neat_busy: false,
            warmed: false,
            frame_ms: None,
            model_used: None,
            ticket: 0,
            quitting: false,
            models: [false; 2],
            script,
        };
        a.elements = crate::editor::elements();
        a.refresh_models();
        sys::clean_old();
        if a.script.is_none() {
            if a.s.cfg.tray {
                let _ = sys::spawn(&["--tray"]);
            }
            for p in tabs {
                if p.exists() {
                    a.open_path(&p);
                }
            }
            a.open = None;
            if a.s.cfg.check_updates {
                a.check_updates(&ctx, false);
            }
        }
        if a.s.cfg.share {
            a.share(&ctx, true, false);
        }
        for arg in args {
            a.command_line(&ctx, &arg);
        }
        a
    }

    /// Let STUDIO show the open page: only the paper and its ink.
    fn share(&mut self, ctx: &Context, on: bool, say: bool) {
        let c = ctx.clone();
        let done = crate::share::set(on, move || c.request_repaint());
        if done.is_ok() {
            self.s.cfg.share = on;
            self.s.cfg_dirty = true;
        }
        if say {
            self.s.toast(match done {
                Err(e) => format!("{}: {e}", self.s.t("ส่งหน้ากระดาษไม่ได้", "Can't send the paper")),
                Ok(()) if on => self.s.t("ส่งหน้ากระดาษให้ STUDIO แล้ว เห็นแค่กระดาษกับลายมือ", "STUDIO can show this paper: only the page and its ink").into(),
                Ok(()) => self.s.t("หยุดส่งหน้ากระดาษแล้ว", "Stopped sending the paper").into(),
            });
        }
        ctx.request_repaint();
    }

    fn command_line(&mut self, ctx: &Context, arg: &str) {
        match arg {
            "--show" | "show" => {}
            "--quick-note" | "quick-note" => self.quick_note(),
            "--import" | "import" => self.pick_import(ctx, Dest::Folder(self.lib.dir.clone())),
            "--update" | "update" => self.check_updates(ctx, true),
            p if !p.starts_with("--") => {
                let p = Path::new(p.strip_prefix("open ").unwrap_or(p));
                if p.is_dir() {
                    self.open_path(p);
                } else if p.is_file() {
                    let _ = self.tx.send(Msg::Import { files: vec![p.into()], into: Dest::Folder(self.lib.dir.clone()) });
                }
            }
            _ => {}
        }
    }

    /// CPU time the previous frame took.
    pub fn last_frame_ms(&self) -> Option<f32> {
        self.frame_ms
    }

    pub fn neat_busy(&self) -> bool {
        self.neat_busy
    }

    pub fn indexing(&self) -> bool {
        self.index_busy
    }

    pub fn refresh_models(&mut self) {
        let d = sys::models_dir();
        self.models = [What::Text.installed(&d), What::Math.installed(&d)];
        self.s.models = self.models;
    }

    // ------------------------------------------------------------ files

    pub fn open_path(&mut self, p: &Path) {
        if let Some(i) = self.tabs.iter().position(|t| t.path == p) {
            self.switch(Some(i));
            return;
        }
        match store::load(p) {
            Ok(mut nb) => {
                store::collect_garbage(p, &nb);
                if nb.pages.is_empty() {
                    nb.pages.push(nb.blank());
                }
                if self.tabs.iter().any(|t| t.nb.id == nb.id) {
                    nb.id = new_id(); // a copy of an open notebook
                }
                self.tabs.push(Tab::new(p.into(), nb));
                self.switch(Some(self.tabs.len() - 1));
                let r = &mut self.s.cfg.recent;
                r.retain(|x| x != p);
                r.insert(0, p.into());
                r.truncate(12);
                self.s.cfg_dirty = true;
            }
            Err(e) => self.s.fail(format!("{}: {e}", store::title_of(p))),
        }
    }

    pub fn switch(&mut self, to: Option<usize>) {
        if to == self.open {
            return;
        }
        if let Some(t) = self.open.and_then(|i| self.tabs.get_mut(i)) {
            t.sleep();
        }
        self.open = to;
        self.find = None;
        if to.is_none() {
            self.save_all();
            self.lib.refresh();
        }
    }

    pub fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.tabs[i].finish_edit();
        self.save(i);
        if self.recorder.as_ref().is_some_and(|r| r.1 == self.tabs[i].path) {
            self.toggle_record();
            self.save(i);
        }
        self.player = None;
        self.tabs.remove(i);
        self.open = match self.open {
            Some(o) if o == i => (!self.tabs.is_empty()).then(|| i.min(self.tabs.len() - 1)),
            Some(o) if o > i => Some(o - 1),
            o => o,
        };
        if self.open.is_none() {
            self.lib.refresh();
        }
    }

    pub fn save(&mut self, i: usize) {
        let Some(t) = self.tabs.get_mut(i) else { return };
        if t.changed.take().is_none() {
            return;
        }
        let nb = t.nb.clone();
        t.nb.pages.iter_mut().for_each(|p| p.dirty = false);
        let j = SaveJob { dir: t.path.clone(), nb, assets: t.assets.clone() };
        if let Some(s) = &self.saver {
            let _ = s.send(SaveMsg::Job(Box::new(j)));
        }
    }

    pub fn save_all(&mut self) {
        (0..self.tabs.len()).for_each(|i| self.save(i));
    }

    /// Close whatever is open under `p` and wait until it is on disk, so the folder can be moved.
    /// Returns the notebooks that were open.
    pub fn release(&mut self, p: &Path) -> Vec<PathBuf> {
        let mut out = vec![];
        while let Some(i) = self.tabs.iter().position(|t| t.path.starts_with(p)) {
            out.push(self.tabs[i].path.clone());
            self.close_tab(i);
        }
        self.sync();
        out
    }

    /// Wait for queued saves to reach the disk.
    pub fn sync(&self) {
        let (tx, rx) = mpsc::channel();
        if let Some(s) = &self.saver {
            let _ = s.send(SaveMsg::Sync(tx));
            let _ = rx.recv_timeout(Duration::from_secs(20));
        }
    }

    pub fn create(&mut self, dir: &Path, name: &str, size: [f32; 2], bg: Background, cover: u8, endless: bool) {
        let p = store::free_path(dir, name, Some(store::EXT));
        let mut nb = Notebook::new(size, bg, cover);
        nb.endless = endless;
        nb.pages[0].endless = endless;
        match store::save(&p, &mut nb) {
            Ok(()) => {
                self.lib.refresh();
                self.open_path(&p);
                if let Some(t) = self.tabs.last_mut() {
                    t.touch(); // writes the thumbnail
                }
            }
            Err(e) => self.s.fail(e.to_string()),
        }
    }

    pub fn quick_note(&mut self) {
        let name = format!("{} {}", self.s.t("โน้ตด่วน", "Quick note"), crate::library::date(now_ms(), true).replace(':', "."));
        let dir = self.s.cfg.library.clone();
        self.create(&dir, &name, A4, Background::Paper { kind: Paper::Dotted, color: [255; 4] }, 3, false);
    }

    /// Open a file dialog. It is created here because macOS demands the main thread.
    fn dialog<F>(&self, ctx: &Context, f: F, then: impl FnOnce(F::Output) -> Option<Msg> + Send + 'static)
    where
        F: Future + Send + 'static,
    {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            if let Some(m) = then(block_on(f)) {
                let _ = tx.send(m);
                ctx.request_repaint();
            }
        });
    }

    pub fn pick_import(&self, ctx: &Context, into: Dest) {
        let f = rfd::AsyncFileDialog::new()
            .add_filter("PDF, images, Lekha", &["pdf", "png", "jpg", "jpeg", "webp", "lekha", "zip"])
            .pick_files();
        self.dialog(ctx, f, move |r| r.map(|v| Msg::Import { files: v.iter().map(|h| h.path().into()).collect(), into }));
    }

    pub fn pick_image(&self, ctx: &Context) {
        let f = rfd::AsyncFileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "webp"]).pick_file();
        self.dialog(ctx, f, |r| r.map(|h| Msg::InsertImage(h.path().into())));
    }

    pub fn pick_library(&self, ctx: &Context) {
        let f = rfd::AsyncFileDialog::new().set_directory(&self.s.cfg.library).pick_folder();
        self.dialog(ctx, f, |r| r.map(|h| Msg::Library(h.path().into())));
    }

    pub fn pick_export(&self, ctx: &Context, job: Job) {
        let Some(t) = self.open.and_then(|i| self.tabs.get(i)) else { return };
        let title = t.title();
        let many = matches!(&job, Job::Png(v) if v.len() > 1);
        if many {
            let f = rfd::AsyncFileDialog::new().pick_folder();
            return self.dialog(ctx, f, move |r| r.map(|h| Msg::ExportTo { to: h.path().join(title), job }));
        }
        let ext = match job {
            Job::Pdf(_) => "pdf",
            Job::Pack => "lekha",
            _ => "png",
        };
        let f = rfd::AsyncFileDialog::new().set_file_name(format!("{title}.{ext}")).add_filter(ext, &[ext]).save_file();
        self.dialog(ctx, f, move |r| r.map(|h| Msg::ExportTo { to: h.path().into(), job }));
    }

    pub fn run_export(&mut self, ctx: &Context, to: PathBuf, job: Job) {
        if let Some(t) = self.open.and_then(|i| self.tabs.get_mut(i)) {
            t.finish_edit();
        }
        if matches!(job, Job::Pack) {
            // Packs what is on disk, so everything has to be there first.
            self.save_all();
            self.sync();
        }
        let Some(t) = self.open.and_then(|i| self.tabs.get_mut(i)) else { return };
        t.finish_edit();
        let (mut pages, assets, dir, title, tx, cur) = (t.nb.pages.clone(), t.assets.clone(), t.path.clone(), t.title(), self.tx.clone(), t.cur);
        let print = matches!(job, Job::Print(_));
        self.s.pool.ask(
            {
                let ctx = ctx.clone();
                move || ctx.request_repaint()
            },
            move || {
                let go = || -> Result<PathBuf, String> {
                    let e = |e: std::io::Error| e.to_string();
                    for p in &mut pages {
                        store::load_page(&dir, p).map_err(e)?;
                    }
                    match job {
                        Job::Pdf(v) | Job::Print(v) => store::write_atomic(&to, &export::pdf(&pages, &v, &assets, &title)?).map_err(e)?,
                        Job::Png(v) if v.len() > 1 => {
                            export::images(&pages, &v, &assets, &to, &title).map_err(e)?;
                        }
                        Job::Png(v) => {
                            let p = v.first().and_then(|i| pages.get(*i)).ok_or("no page")?;
                            store::write_atomic(&to, &render::png(&Scene::of(p, &assets).whole((p.extent()[0] * 3.0).min(6000.0)))).map_err(e)?;
                        }
                        Job::Pack => {
                            store::pack(&dir, &to).map_err(e)?;
                        }
                        Job::Selection(items) => {
                            let r = crate::ink::bounds(&items).grow(6.0);
                            let mut sc = Scene::of(&pages[cur], &assets);
                            (sc.bg, sc.items) = (None, Arc::new(items));
                            let k = 4.0f32.min(6000.0 / r.w().max(r.h()));
                            let pm = sc.raster(k, [r.x0 * k, r.y0 * k], (r.w() * k) as u16, (r.h() * k) as u16);
                            store::write_atomic(&to, &render::png(&pm)).map_err(e)?;
                        }
                    }
                    if print {
                        crate::editor::open_external(&to).map_err(e)?;
                    }
                    Ok(to)
                };
                let _ = tx.send(Msg::Exported(go()));
            },
        );
    }

    fn import(&mut self, ctx: &Context, files: Vec<PathBuf>, into: Dest) {
        let (tx, c) = (self.tx.clone(), ctx.clone());
        self.s.toast(self.s.t("กำลังนำเข้า…", "Importing…"));
        let target = match &into {
            Dest::Pages(at) => match self.open.and_then(|i| self.tabs.get(i)) {
                Some(t) => Some((t.nb.id, *at, t.path.clone())),
                None => return,
            },
            Dest::Folder(_) => None,
        };
        self.s.pool.run(move || {
            if let Some((nb, mut at, dir)) = target {
                for f in files {
                    let (pages, err) = match import_pages(&dir, &f) {
                        Ok(p) => (p, None),
                        Err(e) => (vec![], Some(e)),
                    };
                    let n = pages.len();
                    let _ = tx.send(Msg::Pages { nb, at, pages, err });
                    at += n;
                }
            } else if let Dest::Folder(dir) = into {
                for f in files {
                    let m = match import_notebook(&dir, &f) {
                        Ok(p) => Msg::Imported { path: Some(p), err: None },
                        Err(e) => Msg::Imported { path: None, err: Some(format!("{}: {e}", f.file_name().unwrap_or_default().to_string_lossy())) },
                    };
                    let _ = tx.send(m);
                }
            }
            c.request_repaint();
        });
    }

    fn insert_image(&mut self, data: Vec<u8>, ext: &str) {
        let Some(t) = self.open.and_then(|i| self.tabs.get_mut(i)) else { return };
        let r = store::add_asset(&t.path, &data, ext).map_err(|e| e.to_string()).and_then(|a| t.assets.image(&a).map(|i| (a, i)).ok_or_else(|| "unsupported image".into()));
        match r {
            Ok((asset, img)) => {
                let (page, [pw, ph]) = (t.cur, t.nb.pages[t.cur].size);
                let (w, h) = (img.width() as f32, img.height() as f32);
                let k = (pw * 0.6 / w).min(ph * 0.6 / h).min(1.0);
                let (w, h) = (w * k, h * k);
                let it = Item::new(Kind::Picture(Picture { rect: [(pw - w) / 2.0, (ph - h) / 2.0, w, h], asset, rot: 0.0 }));
                let id = it.id;
                t.add(page, vec![it]);
                t.select(page, [id].into());
                self.s.pick_tool(Tool::Lasso);
            }
            Err(e) => self.s.fail(e),
        }
    }

    // ------------------------------------------------------------ background work

    pub fn check_updates(&mut self, ctx: &Context, loud: bool) {
        self.updating_check = loud;
        let (tx, c) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Update(sys::check(), loud));
            c.request_repaint();
        });
    }

    pub fn install_update(&mut self, ctx: &Context) {
        let Some(r) = self.release.clone() else { return };
        let n = Arc::new(AtomicU64::new(0));
        self.installing = Some(n.clone());
        let (tx, c) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let c2 = c.clone();
            let res = sys::install(&r, move |b| {
                n.store(b, Ordering::Relaxed);
                c2.request_repaint_after(Duration::from_millis(100));
            });
            let _ = tx.send(Msg::Installed(res));
            c.request_repaint();
        });
    }

    pub fn download_model(&mut self, ctx: &Context, w: What) {
        let n = Arc::new(AtomicU64::new(0));
        self.model_dl = Some((w, n.clone()));
        let (tx, c) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let dir = w.dir(&sys::models_dir());
            let mut base = 0;
            let mut res = Ok(());
            for f in w.files() {
                let (c2, n2) = (c.clone(), n.clone());
                res = sys::fetch(f.url, &dir.join(f.name), f.sha256, move |b| {
                    n2.store(base + b, Ordering::Relaxed);
                    c2.request_repaint_after(Duration::from_millis(100));
                });
                if res.is_err() {
                    break;
                }
                base = n.load(Ordering::Relaxed);
            }
            let _ = tx.send(Msg::Model(w, res));
            c.request_repaint();
        });
    }

    pub fn start_convert(&mut self, ctx: &Context, what: What) {
        let Some(t) = self.open.and_then(|i| self.tabs.get_mut(i)) else { return };
        if t.sel.is_none() {
            t.select_all();
        }
        let ink: Vec<_> = t.selected().into_iter().filter(|i| matches!(&i.kind, Kind::Stroke(s) if s.brush != Brush::Highlighter)).collect();
        if ink.is_empty() {
            return self.s.toast(self.s.t("ใช้บ่วงเลือกลายมือก่อน", "Lasso some handwriting first"));
        }
        if !self.models[what as usize] {
            self.want_model = Some(what);
            return;
        }
        self.ticket += 1;
        let (ticket, rec, tx, c) = (self.ticket, self.rec.clone(), self.tx.clone(), ctx.clone());
        self.convert = Some(Convert {
            ticket,
            what,
            page: t.sel.as_ref().map_or(t.cur, |s| s.page),
            ids: ink.iter().map(|i| i.id).collect(),
            ink: ink.clone(),
            text: None,
            preview: None,
            font: self.s.cfg.hand_font.clone(),
            keep: false,
        });
        self.s.pool.run(move || {
            let res = rec.read(what, &ink);
            let _ = tx.send(Msg::Read { ticket, res });
            c.request_repaint();
        });
    }

    pub fn toggle_record(&mut self) {
        if let Some((r, path)) = self.recorder.take() {
            let started = r.started;
            let (wav, ms) = r.finish();
            if ms < 400 {
                return;
            }
            let Some(t) = self.tabs.iter_mut().find(|t| t.path == path) else { return };
            match store::add_asset(&path, &wav, "wav") {
                Ok(asset) => {
                    let name = crate::library::date(started, true);
                    t.nb.recordings.push(Recording { asset, started, ms, name });
                    t.touch();
                    self.panel = Some(Panel::Audio);
                }
                Err(e) => self.s.fail(e.to_string()),
            }
        } else if let Some(t) = self.open.and_then(|i| self.tabs.get(i)) {
            match Recorder::start() {
                Ok(r) => self.recorder = Some((r, t.path.clone())),
                Err(e) => self.s.fail(format!("{}: {e}", self.s.t("อัดเสียงไม่ได้", "Can't record"))),
            }
        }
    }

    /// Tidy what was just written, once the pen has rested for a moment.
    fn neaten(&mut self, ctx: &Context) {
        let Some(t) = self.open.and_then(|i| self.tabs.get_mut(i)) else { return };
        let want = self.s.cfg.help() == sys::Help::Everything && (self.models.contains(&true) || !self.rec.hand().is_empty());
        if want && t.drawing() && !self.warmed {
            // The models take a moment to load; do it while the first word is being written.
            self.warmed = true;
            self.model_used = Some(Instant::now());
            let (rec, have) = (self.rec.clone(), self.models);
            self.s.pool.run(move || rec.warm(have));
        }
        if self.neat_busy {
            return;
        }
        let Some(job) = t.rest(ctx, &self.s) else { return };
        if job.rows.is_empty() || !want {
            return;
        }
        self.neat_busy = true;
        self.model_used = Some(Instant::now());
        let (rec, tx, c, have, nb, font) = (self.rec.clone(), self.tx.clone(), ctx.clone(), self.models, t.nb.id, self.s.cfg.hand_font.clone());
        self.s.pool.run(move || {
            let lines = job.rows.iter().map(|r| r.read(&rec, have, &job.want, &font, job.size)).collect();
            let _ = tx.send(Msg::Neat { nb, page: job.page, lines });
            c.request_repaint();
        });
    }

    /// Recognise and index changed pages while nothing else is happening.
    fn index_idle(&mut self, ctx: &Context) {
        if self.index_busy || self.neat_busy {
            return;
        }
        if let Some(t) = self.model_used {
            if t.elapsed() > Duration::from_secs(60) && self.convert.is_none() {
                self.rec.unload();
                self.model_used = None;
                self.warmed = false;
            } else {
                ctx.request_repaint_after(Duration::from_secs(61));
            }
        }
        for t in &mut self.tabs {
            if t.changed.is_some() || t.busy() || t.waiting() {
                continue;
            }
            let Some(&page) = t.to_index.iter().next() else { continue };
            t.to_index.remove(&page);
            let Some(p) = t.nb.pages.iter().find(|p| p.id == page && p.items.is_some()).cloned() else { continue };
            let (nb, assets, rec, tx, c) = (t.nb.id, t.assets.clone(), self.rec.clone(), self.tx.clone(), ctx.clone());
            let hand = self.s.cfg.index_ink && self.models[0];
            self.index_busy = true;
            self.s.pool.run(move || {
                let mut s = page_text(&p, &assets);
                if hand && p.items().iter().any(|i| matches!(i.kind, Kind::Stroke(_))) {
                    s.push('\n');
                    s.push_str(&rec.read(What::Text, p.items()).unwrap_or_default());
                }
                let _ = tx.send(Msg::Indexed { nb, page, text: s });
                c.request_repaint();
            });
            return;
        }
    }

    fn handle(&mut self, ctx: &Context, m: Msg) {
        match m {
            Msg::Ipc(c) => {
                if c == "quit" {
                    self.quitting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                } else if c != "ping" {
                    self.command_line(ctx, &c);
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
            }
            Msg::Import { files, into } => self.import(ctx, files, into),
            Msg::Imported { path, err } => {
                self.lib.refresh();
                if let Some(p) = path {
                    self.open_path(&p);
                }
                if let Some(e) = err {
                    self.s.fail(e);
                }
            }
            Msg::Pages { nb, at, pages, err } => {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.nb.id == nb)
                    && !pages.is_empty()
                {
                    let at = at.min(t.nb.pages.len());
                    t.hist.edit_pages(&mut t.nb, |n| drop(n.pages.splice(at..at, pages)));
                    t.pages_changed();
                    t.goto = Some(at);
                }
                if let Some(e) = err {
                    self.s.fail(e);
                }
            }
            Msg::InsertImage(p) => match std::fs::read(&p) {
                Ok(b) => {
                    let ext = p.extension().map_or("png".into(), |e| e.to_string_lossy().to_lowercase());
                    self.insert_image(b, &ext);
                }
                Err(e) => self.s.fail(e.to_string()),
            },
            Msg::Library(p) => {
                self.s.cfg.library = p;
                self.s.cfg_dirty = true;
                self.lib = Library::new(&self.s.cfg);
            }
            Msg::ExportTo { to, job } => self.run_export(ctx, to, job),
            Msg::Exported(Ok(p)) => self.s.toast(format!("{} {}", self.s.t("ส่งออกแล้ว:", "Exported:"), p.display())),
            Msg::Exported(Err(e)) => self.s.fail(e),
            Msg::Read { ticket, res } => {
                if let Some(c) = &mut self.convert
                    && c.ticket == ticket
                {
                    c.text = Some(res);
                    self.model_used = Some(Instant::now());
                }
            }
            Msg::Tuned { ticket, text } => self.tuned(ticket, text),
            Msg::Neat { nb, page, lines } => {
                self.neat_busy = false;
                self.model_used = Some(Instant::now());
                if let Some(t) = self.tabs.iter_mut().find(|t| t.nb.id == nb) {
                    t.neat_done(page, lines);
                }
            }
            Msg::Indexed { nb, page, text } => {
                self.index_busy = false;
                self.model_used = Some(Instant::now());
                if let Some(t) = self.tabs.iter_mut().find(|t| t.nb.id == nb)
                    && let Some(p) = t.nb.pages.iter_mut().find(|p| p.id == page)
                    && p.index != text
                {
                    p.index = text;
                    t.changed.get_or_insert_with(Instant::now);
                }
            }
            Msg::Saved { path, failed } => {
                if let Some((e, ids)) = failed {
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.path == path) {
                        t.nb.pages.iter_mut().filter(|p| ids.contains(&p.id)).for_each(|p| p.dirty = true);
                        // Try again in a while rather than hammering a full disk.
                        t.changed = Some(Instant::now() + Duration::from_secs(8));
                    }
                    self.s.fail(format!("{} {e}", self.s.t("บันทึกไม่สำเร็จ จะลองใหม่:", "Could not save, will retry:")));
                }
                self.lib.forget_thumb(&path);
                if self.open.is_none() {
                    self.lib.refresh();
                }
            }
            Msg::Update(r, loud) => {
                self.updating_check = false;
                match r {
                    Ok(Some(r)) => self.release = Some(r),
                    Ok(None) if loud => self.s.toast(self.s.t("เป็นรุ่นล่าสุดแล้ว", "You have the latest version")),
                    Err(e) if loud => self.s.fail(format!("{}: {e}", self.s.t("ตรวจอัปเดตไม่ได้", "Can't check for updates"))),
                    _ => {}
                }
            }
            Msg::Installed(r) => {
                self.installing = None;
                match r {
                    Ok(()) => self.restart = true,
                    Err(e) => self.s.fail(e),
                }
            }
            Msg::Model(w, r) => {
                self.model_dl = None;
                self.refresh_models();
                match r {
                    Ok(()) => {
                        self.want_model = None;
                        self.start_convert(ctx, w);
                    }
                    Err(e) => self.s.fail(format!("{}: {e}", self.s.t("ดาวน์โหลดไม่สำเร็จ", "Download failed"))),
                }
            }
            Msg::Text(s) => self.s.toast(s),
        }
    }

    // ------------------------------------------------------------ commands

    pub fn cmd(&mut self, ctx: &Context, c: Cmd) {
        let tool = |c: Cmd| {
            Some(match c {
                Cmd::Pen => Tool::Pen,
                Cmd::Pencil => Tool::Pencil,
                Cmd::Highlighter => Tool::Highlighter,
                Cmd::Eraser => Tool::Eraser,
                Cmd::Shape => Tool::Shape,
                Cmd::Lasso => Tool::Lasso,
                Cmd::Text => Tool::Text,
                Cmd::Image => Tool::Image,
                Cmd::Elements => Tool::Elements,
                Cmd::Tape => Tool::Tape,
                Cmd::Laser => Tool::Laser,
                Cmd::Hand => Tool::Hand,
                _ => return None,
            })
        };
        match c {
            Cmd::NewNote => self.new_dlg = Some(NewDlg::default()),
            Cmd::Library => self.switch(None),
            Cmd::Settings => self.settings = !self.settings,
            Cmd::Tune => self.tune = Some(crate::tune::Tune::default()),
            Cmd::Dark => {
                self.s.cfg.look = if look::theme(ctx).dark { sys::Look::Light } else { sys::Look::Dark };
                self.s.cfg_dirty = true;
                look::apply(ctx, &self.s.cfg);
            }
            Cmd::Neat => {
                let on = self.s.cfg.help() == sys::Help::Everything;
                self.s.cfg.set_help(if on { sys::Help::Nothing } else { sys::Help::Everything });
                self.s.cfg_dirty = true;
                self.s.toast(if self.s.cfg.neat { self.s.t("เปิดสวยอัตโนมัติ — หยุดเขียนครู่หนึ่งแล้วจะจัดให้", "Neat writing on — pause for a moment and it tidies up") } else { self.s.t("ปิดสวยอัตโนมัติ — เก็บลายมือตามที่เขียน", "Neat writing off — ink stays as you wrote it") });
            }
            Cmd::Share => self.share(ctx, !crate::share::on(), true),
            Cmd::Geometry => {
                let on = self.s.cfg.help() == sys::Help::Figures;
                self.s.cfg.set_help(if on { sys::Help::Nothing } else { sys::Help::Figures });
                self.s.cfg_dirty = true;
                self.s.toast(if on { self.s.t("ปิดโหมดเรขาคณิต", "Geometry mode off") } else { self.s.t("โหมดเรขาคณิต — ยกปากกาแล้วเส้นและรูปตรงทันที ตัวหนังสือคงเดิม", "Geometry mode — lines and figures are exact as you lift the pen, writing stays") });
            }
            Cmd::Tools => self.dock.edit = !self.dock.edit,
            Cmd::Save => {
                self.save_all();
                self.s.toast(self.s.t("บันทึกแล้ว", "Saved"));
            }
            Cmd::Fullscreen => {
                let f = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!f));
            }
            Cmd::NextTab | Cmd::PrevTab => {
                let n = self.tabs.len() + 1;
                let i = self.open.map_or(0, |i| i + 1);
                let j = if c == Cmd::NextTab { (i + 1) % n } else { (i + n - 1) % n };
                self.switch(j.checked_sub(1));
            }
            Cmd::Image if self.open.is_some() => {
                self.pick_image(ctx);
                return;
            }
            Cmd::Import => {
                let into = match self.open {
                    Some(i) => Dest::Pages(self.tabs[i].cur + 1),
                    None => Dest::Folder(self.lib.dir.clone()),
                };
                self.pick_import(ctx, into);
            }
            Cmd::Find => {
                if self.open.is_some() {
                    self.find = Some(String::new());
                    self.find_focus = true;
                } else {
                    self.lib.focus_search = true;
                }
            }
            _ => {}
        }
        let Some(t) = self.open.and_then(|i| self.tabs.get_mut(i)) else { return };
        if let Some(x) = tool(c) {
            if x != Tool::Lasso {
                t.drop_selection();
            }
            t.finish_edit();
            self.s.pick_tool(x);
            return;
        }
        match c {
            Cmd::Undo => t.undo(false),
            Cmd::Redo | Cmd::Redo2 => t.undo(true),
            Cmd::SelectAll => {
                t.select_all();
                self.s.tool = Tool::Lasso;
            }
            Cmd::Duplicate => {
                let v = t.selected();
                t.paste(&v, None);
            }
            Cmd::Delete => t.delete_selection(),
            Cmd::Ruler => t.toggle_ruler(),
            Cmd::Graph => self.start_plot(),
            Cmd::Convert => self.start_convert(ctx, What::Text),
            Cmd::Math => self.start_convert(ctx, What::Math),
            Cmd::CloseTab => self.close_tab(self.open.unwrap_or(0)),
            Cmd::Export => self.export = Some(ExportDlg { kind: 0, range: String::new() }),
            Cmd::AddPage => {
                let at = t.cur + 1;
                t.hist.edit_pages(&mut t.nb, |n| n.pages.insert(at, n.blank()));
                t.pages_changed();
                t.goto = Some(at);
            }
            Cmd::NextPage => t.goto = Some((t.cur + 1).min(t.nb.pages.len() - 1)),
            Cmd::PrevPage => t.goto = Some(t.cur.saturating_sub(1)),
            Cmd::Bookmark => {
                let p = &mut t.nb.pages[t.cur];
                p.bookmarked = !p.bookmarked;
                t.touch();
            }
            Cmd::Sidebar => self.panel = if self.panel.is_some() { None } else { Some(Panel::Pages) },
            Cmd::ZoomIn | Cmd::ZoomIn2 => t.zoom_center(1.2),
            Cmd::ZoomOut => t.zoom_center(1.0 / 1.2),
            Cmd::ZoomFit => {
                t.fit = true;
                t.goto = Some(t.cur);
            }
            Cmd::Thinner | Cmd::Thicker => {
                let mut p = self.s.preset(self.s.tool);
                p.width = (p.width * if c == Cmd::Thicker { 1.2 } else { 1.0 / 1.2 }).clamp(0.3, 60.0);
                if self.s.tool.sized() {
                    self.s.set_preset(self.s.tool, p);
                }
            }
            Cmd::Record => self.toggle_record(),
            Cmd::Paper => self.template_dlg = Some(NewDlg::default()),
            Cmd::Rename => self.lib.rename = Some((t.path.clone(), t.title())),
            Cmd::Print => self.print(ctx),
            Cmd::Present => {
                self.present = !self.present;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.present));
                t.fit = true;
                t.goto = Some(t.cur);
                if self.present {
                    t.drop_selection();
                    self.s.pick_tool(Tool::Laser);
                }
            }
            _ => {}
        }
    }

    pub fn shortcut(&self, id: &str) -> &str {
        self.s.cfg.keys.get(id).map(String::as_str).unwrap_or_else(|| Cmd::ALL.iter().find(|c| c.1 == id).map_or("", |c| c.4))
    }

    /// "Pen (P)" for tooltips.
    pub fn tip(&self, c: Cmd) -> String {
        let Some(d) = Cmd::ALL.iter().find(|d| d.0 == c) else { return String::new() };
        let k = self.shortcut(d.1);
        let name = self.s.t(d.2, d.3);
        if k.is_empty() { name.into() } else { format!("{name} ({k})") }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if let Some(id) = self.rebind {
            let k = ctx.input_mut(|i| {
                let f = i.events.iter().find_map(|e| match e {
                    Event::Key { key, pressed: true, modifiers, .. } => Some((*modifiers, *key)),
                    _ => None,
                });
                if f.is_some() {
                    i.events.clear();
                }
                f
            });
            if let Some((m, k)) = k {
                if k != Key::Escape {
                    let v = if k == Key::Backspace { String::new() } else { key_text(m, k) };
                    // A key can only do one thing: take it from whoever had it.
                    let holder = Cmd::ALL.iter().find(|c| c.1 != id && !v.is_empty() && self.shortcut(c.1) == v).map(|c| c.1);
                    if let Some(h) = holder {
                        self.s.cfg.keys.insert(h.into(), String::new());
                    }
                    self.s.cfg.keys.insert(id.into(), v);
                    self.s.cfg_dirty = true;
                }
                self.rebind = None;
            }
            return;
        }
        let typing = ctx.text_edit_focused();
        let modal = self.new_dlg.is_some() || self.export.is_some() || self.convert.is_some() || self.settings || self.template_dlg.is_some() || self.heading.is_some();
        let mut run = Vec::new();
        // Longest modifier list first, so Ctrl+Shift+Z is not taken for Ctrl+Z.
        let mut keys: Vec<_> = Cmd::ALL.iter().filter_map(|c| parse_key(self.shortcut(c.1)).map(|k| (c.0, k))).collect();
        keys.sort_by_key(|k| std::cmp::Reverse(k.1.modifiers.shift as u8 + k.1.modifiers.alt as u8 + k.1.modifiers.command as u8));
        ctx.input_mut(|i| {
            for (c, k) in keys {
                let plain = !k.modifiers.command && !k.modifiers.alt;
                let edits_text = matches!(c, Cmd::Undo | Cmd::Redo | Cmd::Redo2 | Cmd::SelectAll);
                if (typing && (plain || edits_text)) || (modal && c != Cmd::Settings) {
                    continue;
                }
                if i.consume_shortcut(&k) {
                    run.push(c);
                }
            }
        });
        for c in run {
            self.cmd(ctx, c);
        }
        if typing || modal {
            return;
        }
        let ev = ctx.input(|i| i.events.clone());
        let Some(t) = self.open.and_then(|i| self.tabs.get_mut(i)) else { return };
        for e in ev {
            match e {
                Event::Copy if t.sel.is_some() => t.copy(&mut self.s),
                Event::Cut if t.sel.is_some() => {
                    t.copy(&mut self.s);
                    t.delete_selection();
                }
                Event::Paste(s) => {
                    // Our own ink, unless something else was copied since.
                    if self.s.clip.is_empty() || s.trim() != self.s.clip_mark.trim() {
                        let mut at = t.hover.unwrap_or((t.cur, (60.0, 80.0)));
                        at.1.0 = at.1.0.min(t.nb.pages[at.0].size[0] - 120.0);
                        t.start_text(at.0, at.1, &self.s);
                        if let Some(e) = &mut t.edit
                            && e.id.is_none()
                        {
                            e.text.text = s;
                        }
                        t.finish_edit();
                    } else {
                        let at = t.hover;
                        t.paste_clip(&self.s, at);
                        self.s.tool = Tool::Lasso;
                    }
                }
                Event::PasteImage(img) => {
                    let [w, h] = img.resolution();
                    let mut b = std::io::Cursor::new(vec![]);
                    let raw: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
                    if let Some(i) = image::RgbaImage::from_raw(w as u32, h as u32, raw)
                        && i.write_to(&mut b, image::ImageFormat::Png).is_ok()
                    {
                        self.insert_image(b.into_inner(), "png");
                    }
                    return;
                }
                Event::Key { key: Key::Escape, pressed: true, .. } => {
                    if self.present {
                        self.present = false;
                        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                    }
                    t.drop_selection();
                }
                Event::Key { key: Key::Backspace, pressed: true, .. } => t.delete_selection(),
                Event::Key { key, physical_key, pressed: true, modifiers, .. } if modifiers.is_none() => {
                    // On a Thai layout the number row types letters and signs, so look at the key itself too.
                    let n = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6].iter().position(|k| *k == key || Some(*k) == physical_key);
                    if let Some(c) = n.and_then(|n| self.s.cfg.colors.get(n)).copied() {
                        let tool = if self.s.tool.sized() || self.s.tool == Tool::Text { self.s.tool } else { Tool::Pen };
                        let p = self.s.preset(tool);
                        self.s.set_preset(tool, Preset { color: c, ..p });
                    }
                }
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------ dialogs

    fn convert_ui(&mut self, ctx: &Context) {
        let Some(mut c) = self.convert.take() else { return };
        let t = look::theme(ctx);
        let (mut open, mut done, mut copy) = (true, false, false);
        let title = match c.what {
            What::Text => self.s.t("แปลงลายมือเป็นข้อความ", "Handwriting to text"),
            What::Math => self.s.t("แปลงลายมือเป็นสมการ", "Handwriting to math"),
        };
        Window::new(title).open(&mut open).collapsible(false).resizable(false).default_width(480.0).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(480.0);
            match &mut c.text {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(self.s.t("กำลังอ่านลายมือบนเครื่องนี้…", "Reading your handwriting on this computer…"));
                    });
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e.as_str()).color(t.danger));
                }
                Some(Ok(text)) => {
                    ui.label(RichText::new(self.s.t("ตรวจและแก้ได้ก่อนวาง", "Check and correct it before placing")).color(t.dim));
                    let fam = if c.what == What::Math { FontId::monospace(15.0) } else { FontId::new(20.0, FontFamily::Name(c.font.as_str().into())) };
                    ui.add(TextEdit::multiline(text).font(fam).desired_width(f32::INFINITY).desired_rows(3));
                    if c.what == What::Text {
                        ui.horizontal_wrapped(|ui| {
                            for f in &crate::text::FACES[..crate::text::TEXT_FONTS] {
                                let hand = crate::text::HAND_FONTS.contains(&f.name);
                                let l = if hand { self.s.t("ลายมือ", "Hand") } else { self.s.t("พิมพ์", "Print") };
                                let rt = RichText::new(format!("{l} · {}", f.name)).family(FontFamily::Name(f.name.into())).size(15.0);
                                if ui.add(Button::selectable(c.font == f.name, rt)).clicked() {
                                    c.font = f.name.into();
                                    self.s.cfg.hand_font = f.name.into();
                                    self.s.cfg_dirty = true;
                                }
                            }
                        });
                    } else {
                        if c.preview.as_ref().is_none_or(|p| p.0 != *text) {
                            let ink = t.ink.to_array();
                            let it = Item::new(Kind::Math(Math { pos: [2.0, 2.0], size: 26.0, color: ink, latex: text.clone() }));
                            let b = it.bbox().grow(3.0);
                            let sc = Scene { size: [b.x1, b.y1], bg: None, items: Arc::new(vec![it]), hide: Arc::default(), assets: Assets::new(PathBuf::new()), dark: false, night: false };
                            let k = 2.0;
                            let pm = sc.raster(k, [0.0; 2], (b.x1 * k).clamp(1.0, 4000.0) as u16, (b.y1 * k).clamp(1.0, 2000.0) as u16);
                            c.preview = Some((text.clone(), ctx.load_texture("math", color_image(&pm), TextureOptions::LINEAR)));
                        }
                        Frame::new().fill(ui.visuals().extreme_bg_color).corner_radius(8).inner_margin(12).show(ui, |ui| {
                            ui.set_min_width(456.0);
                            if let Err(e) = crate::text::formula(text) {
                                ui.label(RichText::new(format!("{}: {e}", self.s.t("LaTeX ยังไม่ถูกต้อง", "Not valid LaTeX yet"))).color(t.danger));
                            } else if let Some((_, tex)) = &c.preview {
                                let size = tex.resolution_vec2() / 2.0;
                                let k = (450.0 / size.x).min(1.0);
                                ui.vertical_centered(|ui| ui.image((tex.id(), size * k)));
                            }
                        });
                    }
                    ui.checkbox(&mut c.keep, self.s.t("เก็บลายมือเดิมไว้ และวางผลลัพธ์ข้างล่าง", "Keep my handwriting and place the result below"));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        done = look::primary(ui, self.s.t("วางลงหน้า", "Place on page")).clicked();
                        copy = ui.button(self.s.t("คัดลอกข้อความ", "Copy text")).clicked();
                    });
                }
            }
        });
        if copy && let Some(Ok(s)) = &c.text {
            ctx.copy_text(s.clone());
            self.s.toast(self.s.t("คัดลอกแล้ว", "Copied"));
        }
        if done
            && let Some(Ok(text)) = &c.text
            && let Some(tab) = self.open.and_then(|i| self.tabs.get_mut(i))
            && c.page < tab.nb.pages.len()
        {
            let color = c.ink.iter().find_map(|i| if let Kind::Stroke(s) = &i.kind { Some(s.color) } else { None }).unwrap_or([0, 0, 0, 255]);
            let mut new = hwr::place(c.what, text, &c.ink, &c.font, color);
            if new.is_empty() {
                self.s.fail(self.s.t("วางไม่ได้: LaTeX ไม่ถูกต้อง", "Can't place it: the LaTeX is not valid"));
                self.convert = Some(c);
                return;
            }
            if c.keep {
                let b = crate::ink::bounds(&c.ink);
                new = new.iter().map(|i| i.shifted(0.0, b.h() + 10.0)).collect();
            }
            let ids: HashSet<Id> = new.iter().map(|i| i.id).collect();
            let mut v: Vec<_> = tab.nb.pages[c.page].items().iter().filter(|i| c.keep || !c.ids.contains(&i.id)).cloned().collect();
            v.extend(new);
            tab.put(c.page, v);
            tab.select(c.page, ids);
            self.s.tool = Tool::Lasso;
            return;
        }
        if open {
            self.convert = Some(c);
        }
    }

    fn model_ui(&mut self, ctx: &Context) {
        let Some(w) = self.want_model else { return };
        let mut open = true;
        let mb: f32 = w.files().iter().map(|f| f.mb).sum();
        let t = look::theme(ctx);
        Window::new(self.s.t("ติดตั้งตัวอ่านลายมือ", "Install the handwriting reader")).open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(430.0);
            ui.label(match w {
                What::Text => self.s.t("อ่านลายมือไทยและอังกฤษ ทำงานบนเครื่องนี้ทั้งหมด ไม่ส่งลายมือออกไปไหน", "Reads Thai and English handwriting. Runs on this computer; your ink is never uploaded."),
                What::Math => self.s.t("อ่านสมการที่เขียนด้วยมือเป็น LaTeX ทำงานบนเครื่องนี้ทั้งหมด", "Reads handwritten formulas as LaTeX. Runs on this computer."),
            });
            ui.label(RichText::new(match w {
                What::Text => "openthaigpt/thai-trocr · Apache-2.0",
                What::Math => "aloudreader/texlet · AGPL-3.0",
            }).small().color(t.dim));
            ui.add_space(8.0);
            if let Some((_, n)) = &self.model_dl {
                let f = n.load(Ordering::Relaxed) as f32 / (mb * 1_048_576.0);
                ui.add(ProgressBar::new(f.min(1.0)).show_percentage());
            } else if look::primary(ui, format!("{}  {} ({mb:.0} MB)", ic::DOWNLOAD_SIMPLE, self.s.t("ดาวน์โหลด", "Download"))).clicked() {
                self.download_model(ctx, w);
            }
        });
        if !open {
            self.want_model = None;
        }
    }

    fn toasts(&mut self, ctx: &Context) {
        let t = look::theme(ctx);
        self.s.toasts.retain(|x| x.1.elapsed() < Duration::from_secs(if x.2 { 8 } else { 3 }));
        if self.s.toasts.is_empty() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(250));
        Area::new(egui::Id::unique("toasts")).order(Order::Tooltip).anchor(Align2::CENTER_BOTTOM, [0.0, -26.0]).interactable(false).show(ctx, |ui| {
            for (s, _, bad) in self.s.toasts.iter().rev().take(3) {
                Frame::new().fill(if *bad { t.danger } else { Color32::from_rgb(30, 42, 46) }).corner_radius(10).inner_margin(Margin::symmetric(16, 9)).show(ui, |ui| {
                    ui.set_max_width(560.0);
                    ui.label(RichText::new(s).color(Color32::WHITE));
                });
            }
        });
    }

    fn autosave(&mut self, ctx: &Context) {
        for i in 0..self.tabs.len() {
            if let Some(at) = self.tabs[i].changed {
                let wait = Duration::from_millis(1200);
                if at.elapsed() >= wait && !(self.tabs[i].busy() && self.tabs[i].edit.is_none()) {
                    self.save(i);
                } else {
                    ctx.request_repaint_after(wait);
                }
            }
        }
        if self.s.cfg_dirty && !ctx.input(|i| i.pointer.any_down()) {
            self.s.cfg_dirty = false;
            self.s.cfg.save();
            sys::send(sys::Role::Tray, "refresh");
        }
    }

    fn playback(&mut self, ctx: &Context) {
        let Some(p) = &mut self.player else { return };
        if p.done() && p.playing {
            p.toggle();
            p.seek(0);
        }
        let hide = if p.playing {
            let (from, now, to) = (p.started, p.started + p.ms() as i64, p.started + p.total() as i64);
            self.open.and_then(|i| self.tabs.get(i)).map_or(HashSet::new(), |t| {
                t.nb.pages[t.cur].items().iter().filter(|i| matches!(&i.kind, Kind::Stroke(s) if s.at >= from && s.at <= to && s.at > now)).map(|i| i.id).collect()
            })
        } else {
            HashSet::new()
        };
        let playing = p.playing;
        if let Some(t) = self.open.and_then(|i| self.tabs.get_mut(i)) {
            t.set_replay(hide);
        }
        if playing {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }
}

pub fn page_text(p: &Page, assets: &Assets) -> String {
    let mut s = String::new();
    for i in p.items() {
        match &i.kind {
            Kind::Text(t) => {
                s.push_str(&t.text);
                s.push('\n');
            }
            Kind::Math(m) => {
                s.push_str(&m.latex);
                s.push('\n');
            }
            _ => {}
        }
    }
    if let Background::Pdf { asset, page } = &p.bg
        && let Some(pdf) = assets.pdf(asset)
    {
        s.push_str(&render::pdf_text(&pdf, *page));
    }
    s
}

fn import_pages(dir: &Path, file: &Path) -> Result<Vec<Page>, String> {
    let err = |e: std::io::Error| e.to_string();
    let data = std::fs::read(file).map_err(err)?;
    if data.starts_with(b"%PDF") || file.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        let pdf = render::open_pdf(data.clone()).map_err(|e| if e.contains("Decrypt") || e.contains("assword") { "the PDF is password protected".into() } else { e })?;
        let asset = store::add_asset(dir, &data, "pdf").map_err(err)?;
        let assets = Assets::new(dir.into());
        let pages: Vec<Page> = pdf
            .pages()
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let (w, h) = p.render_dimensions();
                let mut pg = Page::new([w.clamp(10.0, 8000.0), h.clamp(10.0, 8000.0)], Background::Pdf { asset: asset.clone(), page: i });
                pg.index = page_text(&pg, &assets);
                pg
            })
            .collect();
        return if pages.is_empty() { Err("the PDF has no pages".into()) } else { Ok(pages) };
    }
    let img = image::load_from_memory(&data).map_err(|e| e.to_string())?;
    let ext = file.extension().map_or("png".into(), |e| e.to_string_lossy().to_lowercase());
    let asset = store::add_asset(dir, &data, &ext).map_err(err)?;
    let (w, h) = (img.width() as f32, img.height() as f32);
    let k = (A4[1] / h).min(A4[1] / w);
    Ok(vec![Page::new([w * k, h * k], Background::Image { asset })])
}

pub fn import_notebook(dir: &Path, file: &Path) -> Result<PathBuf, String> {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let dest = store::free_path(dir, stem.trim_end_matches(".lekha"), Some(store::EXT));
    let mut magic = [0; 4];
    let is_zip = std::fs::File::open(file).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic)).is_ok() && &magic == b"PK\x03\x04";
    let r = if is_zip {
        store::unpack(file, &dest).map_err(|e| e.to_string())
    } else {
        import_pages(&dest, file).and_then(|pages| {
            let mut nb = Notebook::new(pages[0].size, Background::Paper { kind: Paper::Blank, color: [255; 4] }, 1);
            nb.pages = pages;
            store::save(&dest, &mut nb).map_err(|e| e.to_string())?;
            let png = render::png(&Scene::of(&nb.pages[0], &Assets::new(dest.clone())).whole(320.0));
            store::write_atomic(&dest.join("thumb.png"), &png).map_err(|e| e.to_string())
        })
    };
    if let Err(e) = r {
        let _ = std::fs::remove_dir_all(&dest); // our own half-made folder
        return Err(e);
    }
    Ok(dest)
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _: &Context, raw: &mut RawInput) {
        if let Some(s) = &mut self.script {
            s.feed(raw, &self.hub);
        }
        let ev = self.hub.drain();
        let zoom = self.s.cfg.ui_scale.clamp(0.7, 2.0);
        let before = self.pen_down;
        let mut out = feed_pen(raw, &ev, zoom, &mut self.pen_down);
        if !ev.is_empty() {
            self.s.pen_seen = Some(Instant::now());
            self.s.finger = false;
            self.s.pen_eraser = ev.iter().rev().find_map(|e| if let PenEvent::Sample(p) = e { Some(p.eraser) } else { None }).unwrap_or(false);
            if matches!(ev.last(), Some(PenEvent::Leave)) {
                self.s.pen_eraser = false;
            }
            // Leaving range mid-stroke still has to end the stroke.
            if before && !self.pen_down && out.last().is_none_or(|s| s.down) {
                let pos = out.last().map_or(self.last_pos.0, |s| s.pos);
                out.push(Sample { pos, p: 0.0, down: false, pressed: false, eraser: false, buttons: 0, t: 0 });
            }
        } else {
            let (ambient, eraser) = self.hub.with(|s| (s.ambient_pressure, s.ambient_eraser));
            let now = raw.time.unwrap_or(0.0);
            let t = (now * 1000.0) as u32;
            for e in &raw.events {
                match e {
                    Event::Touch { phase, force, .. } => {
                        self.force = *force;
                        self.s.finger = force.is_none() && *phase != TouchPhase::End;
                        if force.is_some() {
                            self.s.pen_seen = Some(Instant::now());
                        }
                    }
                    Event::PointerMoved(p) | Event::PointerButton { pos: p, button: PointerButton::Primary, .. } => {
                        if let Event::PointerButton { pressed, .. } = e {
                            self.mouse_down = *pressed;
                            self.speed = 0.0;
                        }
                        // A mouse has no pressure; let speed thin the line a little.
                        let dt = (now - self.last_pos.1).max(0.001) as f32;
                        let v = p.distance(self.last_pos.0) / dt;
                        self.speed += (v - self.speed) * 0.2;
                        self.last_pos = (*p, now);
                        let fake = (0.62 - self.speed / 6000.0).clamp(0.3, 0.62);
                        out.push(Sample { pos: *p, p: self.force.or(ambient).unwrap_or(fake), down: self.mouse_down, pressed: matches!(e, Event::PointerButton { pressed: true, .. }), eraser, buttons: 0, t });
                    }
                    Event::PointerGone if self.mouse_down && self.force.is_some() => self.mouse_down = false,
                    _ => {}
                }
            }
        }
        self.s.samples = out;
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.frame_ms = frame.info().cpu_usage.map(|s| s * 1000.0);
        let ctx = ui.ctx().clone();
        if let Some(mut s) = self.script.take() {
            s.step(&ctx, self);
            self.script = Some(s);
        }
        while let Ok(m) = self.rx.try_recv() {
            self.handle(&ctx, m);
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| p.is_file()).collect());
        if !dropped.is_empty() {
            let pic = |p: &PathBuf| p.extension().is_some_and(|e| ["png", "jpg", "jpeg", "webp"].iter().any(|x| e.eq_ignore_ascii_case(x)));
            match self.open {
                Some(_) if dropped.iter().all(pic) => dropped.into_iter().for_each(|p| drop(self.tx.send(Msg::InsertImage(p)))),
                Some(i) => self.import(&ctx, dropped, Dest::Pages(self.tabs[i].cur + 1)),
                None => self.import(&ctx, dropped, Dest::Folder(self.lib.dir.clone())),
            }
        }
        if let Some(u) = &mut self.tune {
            // The pad has the pen while it is open.
            u.samples.append(&mut self.s.samples);
        }
        self.s.night = self.s.cfg.night_paper && look::theme(&ctx).dark;
        self.shortcuts(&ctx);
        self.playback(&ctx);
        if !self.present {
            self.top_bar(ui);
        }
        if self.open.is_some() {
            self.editor(ui);
        } else {
            self.library(ui);
        }
        self.dialogs(&ctx);
        self.convert_ui(&ctx);
        self.plot_ui(&ctx);
        self.tools_ui(&ctx);
        self.tune_ui(&ctx);
        self.model_ui(&ctx);
        self.toasts(&ctx);
        for a in std::mem::take(&mut self.s.asks) {
            match a {
                Ask::Convert(w) => self.start_convert(&ctx, w),
                Ask::Plot => self.start_plot(),
                Ask::Teach(ink, text) => self.tune = Some(crate::tune::Tune::teach(ink, text)),
                Ask::SaveElement(v) => self.save_element(v),
                Ask::ExportSelection(v) => self.pick_export(&ctx, Job::Selection(v)),
            }
        }
        if let Some(s) = self.s.copy_out.take() {
            ctx.copy_text(s);
        }
        self.autosave(&ctx);
        self.neaten(&ctx);
        self.index_idle(&ctx);
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let t = look::theme(&ctx);
            let p = ctx.layer_painter(LayerId::new(Order::Foreground, egui::Id::unique("drop")));
            let r = ctx.content_rect();
            p.rect_filled(r, 0.0, t.accent.gamma_multiply(0.18));
            p.text(r.center(), Align2::CENTER_CENTER, self.s.t("วางเพื่อนำเข้า", "Drop to import"), FontId::proportional(26.0), t.ink);
        }
        if self.recorder.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        for t in &mut self.tabs {
            t.finish_edit();
        }
        if self.recorder.is_some() {
            self.toggle_record();
        }
        self.s.cfg.open_tabs = self.tabs.iter().map(|t| t.path.clone()).collect();
        self.s.cfg.save();
        self.save_all();
        // Closing the channel lets the saver finish its queue and stop.
        self.saver = None;
        if let Some(h) = self.saver_thread.take() {
            let _ = h.join();
        }
        if self.restart {
            // Step aside first, or the new program would hand over to this one and leave.
            sys::send(sys::Role::Tray, "quit");
            sys::retire();
            if let Err(e) = sys::spawn(&[]) {
                log::warn!("restart: {e}");
            }
        }
        // The pen thread shares the display connection; leave before it is torn down.
        std::process::exit(0);
    }
}
