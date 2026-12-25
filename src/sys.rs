//! Everything around the app: settings, single instance, tray and updates.

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO: &str = "siraxuth/lekha";

// ---------------------------------------------------------------- settings

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Lang {
    Th,
    En,
}

/// Side of the window the floating tools hold on to.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Dock {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Look {
    Auto,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub struct Preset {
    pub color: [u8; 4],
    pub width: f32,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Config {
    pub lang: Lang,
    pub look: Look,
    pub library: PathBuf,
    pub tray: bool,
    pub check_updates: bool,
    /// Pages side by side instead of stacked.
    pub horizontal: bool,
    /// Ink only with a pen; mouse and finger pan.
    pub pen_only: bool,
    pub stabilize: f32,
    /// Exponent applied to pressure: below 1 is softer, above 1 firmer.
    pub pressure_curve: f32,
    pub hold_to_shape: bool,
    /// Rubbing back and forth over ink erases it.
    pub scratch: bool,
    /// Bring drifting lines of writing back to one level.
    pub level: bool,
    /// Turn writing into neat handwriting, formulas and figures after a pause.
    pub neat: bool,
    /// What may be converted.
    pub conv_thai: bool,
    pub conv_latin: bool,
    pub conv_digits: bool,
    pub conv_math: bool,
    pub conv_figures: bool,
    /// Lines and figures become exact as the pen lifts, and writing stays handwriting.
    pub geometry: bool,
    /// 0: whatever looks sure, 1: only real words, 2: at least two of them.
    pub strict: u8,
    /// Seconds without writing before that happens.
    pub neat_after: f32,
    /// Scrolling on past the last page adds one.
    pub scroll_adds: bool,
    /// With the dark theme, white paper is shown dark as well.
    pub night_paper: bool,
    #[serde(skip_serializing)]
    pub toolbar_bottom: bool,
    /// Where the floating tools sit.
    pub dock: Dock,
    pub dock_size: f32,
    /// What is on the bar, in order: a command, several joined by `+` that share a button, `-` for a
    /// line, or a pen with its own colour. `None` is the usual set.
    pub bar: Option<Vec<String>>,
    /// Before 0.4: tools with a button of their own.
    #[serde(skip_serializing)]
    pub pins: Vec<String>,
    /// Parts of the second bar that are left out.
    pub dock_hide: Vec<String>,
    /// Show colours and widths beside the tools.
    pub dock_options: bool,
    /// Seconds without the pen after which everything drawn with the laser goes away.
    #[serde(alias = "laser_fade")]
    pub laser_hold: f32,
    /// STUDIO may show the open page.
    pub share: bool,
    pub grid_view: bool,
    pub sort: u8,
    pub ui_scale: f32,
    pub colors: Vec<[u8; 4]>,
    /// Per tool: colour and width.
    pub presets: BTreeMap<String, Preset>,
    pub widths: BTreeMap<String, [f32; 3]>,
    pub keys: BTreeMap<String, String>,
    pub recent: Vec<PathBuf>,
    pub open_tabs: Vec<PathBuf>,
    pub text_font: String,
    pub text_size: f32,
    pub hand_font: String,
    pub index_ink: bool,
    pub barrel: [u8; 2],
}

impl Default for Config {
    fn default() -> Self {
        Self {
            lang: if std::env::var("LANG").is_ok_and(|l| l.starts_with("th")) { Lang::Th } else { Lang::En },
            look: Look::Light,
            library: match std::env::var_os("LEKHA_HOME") {
                Some(h) => PathBuf::from(h).join("Lekha Notes"),
                None => dirs::document_dir().or_else(dirs::home_dir).unwrap_or_default().join("Lekha Notes"),
            },
            tray: true,
            check_updates: true,
            horizontal: false,
            pen_only: false,
            stabilize: 0.3,
            pressure_curve: 0.8,
            hold_to_shape: true,
            scratch: true,
            level: true,
            neat: true,
            conv_thai: true,
            conv_latin: true,
            conv_digits: true,
            conv_math: true,
            conv_figures: true,
            geometry: false,
            strict: 1,
            neat_after: 1.2,
            scroll_adds: true,
            night_paper: true,
            toolbar_bottom: false,
            dock: Dock::Top,
            dock_size: 1.0,
            bar: None,
            pins: vec![],
            dock_hide: vec![],
            dock_options: true,
            laser_hold: 2.0,
            share: false,
            grid_view: true,
            sort: 0,
            ui_scale: 1.0,
            colors: vec![[24, 28, 36, 255], [31, 99, 196, 255], [206, 52, 58, 255], [22, 140, 96, 255], [240, 140, 20, 255], [130, 70, 190, 255]],
            presets: BTreeMap::new(),
            widths: BTreeMap::new(),
            keys: BTreeMap::new(),
            recent: vec![],
            open_tabs: vec![],
            text_font: "IBM Plex Sans Thai".into(),
            text_size: 16.0,
            hand_font: "Mali".into(),
            index_ink: true,
            barrel: [1, 2],
        }
    }
}

/// `LEKHA_HOME` redirects all state, for tests and portable installs.
fn base(kind: fn() -> Option<PathBuf>, sub: &str) -> PathBuf {
    match std::env::var_os("LEKHA_HOME") {
        Some(h) => PathBuf::from(h).join(sub),
        None => kind().unwrap_or_else(std::env::temp_dir).join("lekha"),
    }
}
pub fn config_file() -> PathBuf {
    base(dirs::config_dir, "config").join("config.json")
}
pub fn models_dir() -> PathBuf {
    std::env::var_os("LEKHA_MODELS").map_or_else(|| base(dirs::data_dir, "data").join("models"), PathBuf::from)
}
/// The writer's own letters.
pub fn hand_file() -> PathBuf {
    base(dirs::data_dir, "data").join("handwriting.json")
}
pub fn elements_dir() -> PathBuf {
    base(dirs::data_dir, "data").join("elements")
}
fn run_dir() -> PathBuf {
    base(|| dirs::runtime_dir().or_else(dirs::cache_dir), "run")
}

/// What becomes of ink by itself.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Help {
    Nothing,
    Figures,
    Everything,
}

impl Config {
    pub fn help(&self) -> Help {
        if self.geometry {
            Help::Figures
        } else if self.neat {
            Help::Everything
        } else {
            Help::Nothing
        }
    }
    pub fn set_help(&mut self, h: Help) {
        self.geometry = h == Help::Figures;
        self.neat = h == Help::Everything;
    }
    pub fn load() -> Self {
        let f = config_file();
        match fs::read(&f).map(|b| serde_json::from_slice::<Self>(&b)) {
            Ok(Ok(mut c)) => {
                if std::mem::take(&mut c.toolbar_bottom) {
                    c.dock = Dock::Bottom;
                }
                let pins = std::mem::take(&mut c.pins);
                if c.bar.is_none() && !pins.is_empty() {
                    c.bar = Some(crate::dock::usual(&pins));
                }
                c
            }
            Ok(Err(e)) => {
                log::warn!("settings unreadable, starting fresh: {e}");
                let _ = fs::rename(&f, f.with_extension("broken.json"));
                Self::default()
            }
            Err(_) => Self::default(),
        }
    }
    pub fn save(&self) {
        if let Ok(b) = serde_json::to_vec_pretty(self)
            && let Err(e) = crate::store::write_atomic(&config_file(), &b)
        {
            log::warn!("cannot save settings: {e}");
        }
    }
}

// ---------------------------------------------------------------- talking to a running copy

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    Gui,
    Tray,
}

impl Role {
    fn file(self) -> PathBuf {
        run_dir().join(match self {
            Role::Gui => "gui.port",
            Role::Tray => "tray.port",
        })
    }
}

fn secret() -> String {
    use ring::rand::SecureRandom;
    let mut b = [0u8; 16];
    let _ = ring::rand::SystemRandom::new().fill(&mut b);
    crate::store::hex(&b)
}

/// Listen on loopback. The port and a random token live in a file only this user can read.
pub fn listen(role: Role, f: impl Fn(&str) + Send + 'static) -> std::io::Result<()> {
    let l = TcpListener::bind("127.0.0.1:0")?;
    let token = secret();
    let file = role.file();
    crate::store::write_atomic(&file, format!("{} {token}", l.local_addr()?.port()).as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
    }
    std::thread::Builder::new().name("ipc".into()).spawn(move || {
        for s in l.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
            let mut line = String::new();
            let mut r = BufReader::new(s.take(8192));
            if r.read_line(&mut line).is_ok()
                && let Some(cmd) = line.trim_end().strip_prefix(&token)
            {
                let _ = r.into_inner().into_inner().write_all(b"ok\n");
                f(cmd.trim_start());
            }
        }
    })?;
    Ok(())
}

/// Returns whether a running copy accepted the message.
pub fn send(role: Role, msg: &str) -> bool {
    let go = || -> Option<bool> {
        let s = fs::read_to_string(role.file()).ok()?;
        let (port, token) = s.split_once(' ')?;
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port.parse().ok()?));
        let mut c = TcpStream::connect_timeout(&addr, Duration::from_millis(300)).ok()?;
        c.set_read_timeout(Some(Duration::from_millis(800))).ok()?;
        c.write_all(format!("{token} {msg}\n").as_bytes()).ok()?;
        let mut a = [0; 3];
        c.read_exact(&mut a).ok()?;
        Some(&a == b"ok\n")
    };
    go().unwrap_or(false)
}

/// The program to start again. Inside an AppImage the running file vanishes on exit.
/// Forget the addresses of running copies, so the next start opens its own window and tray.
pub fn retire() {
    let _ = fs::remove_file(Role::Gui.file());
    let _ = fs::remove_file(Role::Tray.file());
}

/// Where this program lives. Remembered from the start: after an update the system would
/// name the replaced file instead.
pub fn exe() -> PathBuf {
    static EXE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    EXE.get_or_init(find_exe).clone()
}
fn find_exe() -> PathBuf {
    std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok()).unwrap_or_else(|| "lekha".into())
}

pub fn spawn(args: &[&str]) -> std::io::Result<()> {
    let mut c = Command::new(exe());
    c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    c.spawn().map(|_| ())
}

// ---------------------------------------------------------------- tray

/// What the tray menu can do. The tray is its own tiny process, so closing the window
/// really frees the memory, and it also works on Wayland where windows can not hide.
fn act(cmd: &str) {
    if send(Role::Gui, cmd) {
        return;
    }
    let r = match cmd.split_once(' ') {
        Some(("open", p)) => spawn(&[p]),
        _ if cmd == "quit" => Ok(()),
        _ => spawn(&[&format!("--{cmd}")]),
    };
    if let Err(e) = r {
        log::warn!("cannot start Lekha: {e}");
    }
}

pub fn icon_rgba() -> (Vec<u8>, u32) {
    let i = image::load_from_memory(include_bytes!("../assets/icon-64.png")).expect("bundled icon").into_rgba8();
    let w = i.width();
    (i.into_raw(), w)
}

fn recent() -> Vec<(String, PathBuf)> {
    Config::load().recent.into_iter().filter(|p| p.exists()).take(5).map(|p| (crate::store::title_of(&p), p)).collect()
}

fn words(th: &'static str, en: &'static str) -> String {
    if Config::load().lang == Lang::Th { th } else { en }.into()
}

#[cfg(target_os = "linux")]
pub fn tray() -> Result<(), String> {
    use ksni::{MenuItem, blocking::TrayMethods, menu::*};
    struct T;
    impl ksni::Tray for T {
        fn id(&self) -> String {
            "lekha".into()
        }
        fn title(&self) -> String {
            "Lekha".into()
        }
        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            let (mut d, w) = icon_rgba();
            d.chunks_exact_mut(4).for_each(|p| p.rotate_right(1)); // RGBA to ARGB
            vec![ksni::Icon { width: w as i32, height: w as i32, data: d }]
        }
        fn activate(&mut self, _: i32, _: i32) {
            act("show");
        }
        fn menu(&self) -> Vec<MenuItem<Self>> {
            let item = |label: String, cmd: String| -> MenuItem<Self> {
                StandardItem { label, activate: Box::new(move |_| act(&cmd)), ..Default::default() }.into()
            };
            let mut m = vec![
                item(words("เปิด Lekha", "Open Lekha"), "show".into()),
                item(words("โน้ตด่วน", "Quick note"), "quick-note".into()),
                item(words("นำเข้า PDF…", "Import PDF…"), "import".into()),
                MenuItem::Separator,
            ];
            let r = recent();
            if !r.is_empty() {
                m.extend(r.into_iter().map(|(t, p)| item(t.replace('_', "__"), format!("open {}", p.display()))));
                m.push(MenuItem::Separator);
            }
            m.push(item(words("ตรวจหาอัปเดต", "Check for updates"), "update".into()));
            m.push(
                StandardItem {
                    label: words("ออก", "Quit"),
                    activate: Box::new(|_| {
                        act("quit");
                        std::process::exit(0);
                    }),
                    ..Default::default()
                }
                .into(),
            );
            m
        }
    }
    if send(Role::Tray, "ping") {
        return Ok(()); // already running
    }
    let h = T.assume_sni_available(true).spawn().map_err(|e| e.to_string())?;
    let (tx, rx) = std::sync::mpsc::channel();
    listen(Role::Tray, move |c| drop(tx.send(c.to_string()))).map_err(|e| e.to_string())?;
    loop {
        match rx.recv_timeout(Duration::from_secs(3600)).as_deref() {
            Ok("quit") | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Ok("refresh") => drop(h.update(|_| ())),
            _ => {}
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn tray() -> Result<(), String> {
    use tray_icon::{
        Icon, TrayIcon, TrayIconBuilder,
        menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    };
    use winit::{application::ApplicationHandler, event::WindowEvent, event_loop::*, window::WindowId};
    if send(Role::Tray, "ping") {
        return Ok(());
    }
    struct App(Option<TrayIcon>);
    fn menu() -> Menu {
        let m = Menu::new();
        let add = |id: &str, label: String| drop(m.append(&MenuItem::with_id(id, label, true, None)));
        add("show", words("เปิด Lekha", "Open Lekha"));
        add("quick-note", words("โน้ตด่วน", "Quick note"));
        add("import", words("นำเข้า PDF…", "Import PDF…"));
        let _ = m.append(&PredefinedMenuItem::separator());
        for (t, p) in recent() {
            add(&format!("open {}", p.display()), t);
        }
        let _ = m.append(&PredefinedMenuItem::separator());
        add("update", words("ตรวจหาอัปเดต", "Check for updates"));
        add("quit", words("ออก", "Quit"));
        m
    }
    impl ApplicationHandler<String> for App {
        fn resumed(&mut self, _: &ActiveEventLoop) {
            let (d, w) = icon_rgba();
            self.0 = Icon::from_rgba(d, w, w)
                .ok()
                .and_then(|i| TrayIconBuilder::new().with_icon(i).with_tooltip("Lekha").with_menu(Box::new(menu())).build().ok());
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
        fn user_event(&mut self, el: &ActiveEventLoop, c: String) {
            match c.as_str() {
                "tray-quit" => el.exit(),
                "refresh" => {
                    if let Some(t) = &self.0 {
                        t.set_menu(Some(Box::new(menu())));
                    }
                }
                "ping" => {}
                c => {
                    act(c);
                    if c == "quit" {
                        el.exit();
                    }
                }
            }
        }
    }
    let el = EventLoop::<String>::with_user_event().build().map_err(|e| e.to_string())?;
    let (a, b) = (el.create_proxy(), el.create_proxy());
    let (a, b) = (std::sync::Mutex::new(a), std::sync::Mutex::new(b));
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| drop(crate::render::lock(&a).send_event(e.id.0)))));
    listen(Role::Tray, move |c| {
        let c = if c == "quit" { "tray-quit" } else { c };
        let _ = crate::render::lock(&b).send_event(c.to_string());
    })
    .map_err(|e| e.to_string())?;
    el.set_control_flow(ControlFlow::Wait);
    el.run_app(&mut App(None)).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- downloads and updates

/// Raw ed25519 public key. The private half stays with the release maintainer.
const PUBKEY: &[u8] = include_bytes!("../assets/update.pub");

fn agent() -> ureq::Agent {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(10)))
        .user_agent(format!("lekha/{VERSION}"))
        .build()
        .into()
}

fn get(url: &str, max: u64) -> Result<Vec<u8>, String> {
    let mut r = agent().get(url).call().map_err(|e| e.to_string())?;
    r.body_mut().with_config().limit(max).read_to_vec().map_err(|e| e.to_string())
}

/// Download to `to`, checking the hash before the file appears under its real name.
pub fn fetch(url: &str, to: &Path, sha256: &str, progress: impl Fn(u64)) -> Result<(), String> {
    use sha2::Digest;
    let r = agent().get(url).call().map_err(|e| e.to_string())?;
    let mut body = r.into_body().into_reader();
    let dir = to.parent().ok_or("bad path")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = to.with_extension("part");
    let res = (|| -> Result<(), String> {
        let mut f = fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut h = sha2::Sha256::new();
        let mut buf = vec![0; 1 << 16];
        let mut done = 0;
        loop {
            let n = body.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            done += n as u64;
            progress(done);
        }
        f.sync_all().map_err(|e| e.to_string())?;
        if crate::store::hex(&h.finalize()) != sha256 {
            return Err("the download is damaged or was changed".into());
        }
        fs::rename(&part, to).map_err(|e| e.to_string())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&part);
    }
    res
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    url: String,
    sha256: String,
}

pub fn newer(a: &str, b: &str) -> bool {
    let p = |s: &str| -> Vec<u64> { s.trim_start_matches('v').split(['.', '-', '+']).take(3).map(|x| x.parse().unwrap_or(0)).collect() };
    p(a) > p(b)
}

fn asset_name() -> String {
    let os = std::env::consts::OS;
    format!("lekha-{os}-{}{}", std::env::consts::ARCH, std::env::consts::EXE_SUFFIX)
}

/// Signed file: a `# lekha <version>` line, then `<sha256>  <name>` lines. The version is
/// inside the signature, so an old release can not be replayed as a new one.
fn verify(sums: &[u8], sig: &[u8], key: &[u8], version: &str, name: &str) -> Result<String, String> {
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(sums, sig).map_err(|_| "the update's signature is not valid")?;
    let s = std::str::from_utf8(sums).map_err(|e| e.to_string())?;
    if s.lines().next() != Some(&format!("# lekha {version}")) {
        return Err("the signed version does not match".into());
    }
    s.lines()
        .filter_map(|l| l.split_once("  "))
        .find(|(_, n)| *n == name)
        .map(|(h, _)| h.to_string())
        .ok_or_else(|| "no build for this computer".into())
}

/// `Ok(None)` means up to date.
pub fn check() -> Result<Option<Release>, String> {
    #[derive(Deserialize)]
    struct Rel {
        tag_name: String,
        #[serde(default)]
        body: String,
    }
    let b = match get(&format!("https://api.github.com/repos/{REPO}/releases/latest"), 1 << 20) {
        Err(e) if e.contains("404") => return Err("no release has been published yet".into()),
        r => r?,
    };
    let r: Rel = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
    let version = r.tag_name.trim_start_matches('v').to_string();
    if !newer(&version, VERSION) {
        return Ok(None);
    }
    let base = format!("https://github.com/{REPO}/releases/download/{}", r.tag_name);
    let sums = get(&format!("{base}/SHA256SUMS"), 1 << 16)?;
    let sig = get(&format!("{base}/SHA256SUMS.sig"), 1024)?;
    let name = asset_name();
    let sha256 = verify(&sums, &sig, PUBKEY, &version, &name)?;
    Ok(Some(Release { version, notes: r.body, url: format!("{base}/{name}"), sha256 }))
}

/// Files owned by a package manager are left to it.
pub fn self_updatable() -> bool {
    let e = exe();
    let managed = ["/usr/", "/nix/", "/snap/", "/app/", "/opt/homebrew/"].iter().any(|p| e.starts_with(p)) && !e.starts_with("/usr/local/");
    !managed && std::env::var_os("APPIMAGE").is_none()
}

pub fn install(r: &Release, progress: impl Fn(u64)) -> Result<(), String> {
    let e = exe();
    let new = e.with_extension("new");
    fetch(&r.url, &new, &r.sha256, progress)?;
    swap(&e, &new)
}

fn swap(exe: &Path, new: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(new, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    // A running program can be renamed on every OS, but on Windows not overwritten.
    let old = exe.with_extension("old");
    let _ = fs::remove_file(&old);
    fs::rename(exe, &old).map_err(|e| e.to_string())?;
    if let Err(e) = fs::rename(new, exe) {
        let _ = fs::rename(&old, exe);
        return Err(e.to_string());
    }
    let _ = fs::remove_file(&old); // fails on Windows while running; next start cleans up
    Ok(())
}

pub fn clean_old() {
    if self_updatable() {
        let _ = fs::remove_file(exe().with_extension("old"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(newer("v1.10.0", "1.9.9") && !newer("0.1.0", "0.1.0") && !newer("0.0.9", "0.1.0"));
    }

    #[test]
    fn signature_is_required() {
        use ring::signature::{Ed25519KeyPair, KeyPair};
        let k = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let sums = b"# lekha 9.0.0\nabcd  lekha-linux-x86_64\n";
        let sig = k.sign(sums);
        let key = k.public_key().as_ref();
        let ok = |s: &[u8], g: &[u8], v: &str, n: &str| verify(s, g, key, v, n);
        assert_eq!(ok(sums, sig.as_ref(), "9.0.0", "lekha-linux-x86_64").unwrap(), "abcd");
        assert!(ok(sums, sig.as_ref(), "9.0.1", "lekha-linux-x86_64").is_err(), "replayed version");
        assert!(ok(b"# lekha 9.0.0\nffff  lekha-linux-x86_64\n", sig.as_ref(), "9.0.0", "lekha-linux-x86_64").is_err());
        assert!(ok(sums, &[0; 64], "9.0.0", "lekha-linux-x86_64").is_err());
        assert_eq!(PUBKEY.len(), 32);
    }

    #[test]
    fn swaps_the_program() {
        let d = std::env::temp_dir().join(format!("lekha-swap-{:x}", crate::model::new_id()));
        fs::create_dir_all(&d).unwrap();
        let (a, b) = (d.join("lekha"), d.join("lekha.new"));
        fs::write(&a, "old").unwrap();
        fs::write(&b, "new").unwrap();
        swap(&a, &b).unwrap();
        assert_eq!(fs::read_to_string(&a).unwrap(), "new");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
        fs::remove_dir_all(d).unwrap();
    }
}
