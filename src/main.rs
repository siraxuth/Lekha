#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod art;
mod assist;
mod app;
mod audio;
mod canvas;
mod dock;
mod editor;
mod export;
mod geometry;
mod graph;
mod hand;
mod hwr;
mod icons;
mod ink;
mod library;
mod model;
mod pen;
mod plot;
mod render;
mod ruler;
mod script;
mod share;
mod store;
mod sys;
mod text;
mod tune;
mod ui;
mod words;

use eframe::egui;

const HELP: &str = "Lekha - handwriting notebook

  lekha [FILE...]      open notebooks, or import PDFs and images
  lekha --quick-note   start a new note right away
  lekha --import       choose files to import
  lekha --update       check for a new version
  lekha --tray         run only the tray icon
  lekha --version";

struct Log;
impl log::Log for Log {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::max_level() && (m.level() <= log::Level::Warn || m.target().starts_with("lekha"))
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("{}: {}", r.level(), r.args());
        }
    }
    fn flush(&self) {}
}

fn main() {
    sys::exe();
    let _ = log::set_logger(&Log).map(|()| log::set_max_level(if std::env::var_os("LEKHA_DEBUG").is_some() { log::LevelFilter::Debug } else { log::LevelFilter::Warn }));
    // Paths are made absolute: a running instance may have another working directory.
    let args: Vec<String> = std::env::args()
        .skip(1)
        .map(|a| if a.starts_with("--") { a } else { std::path::absolute(&a).map_or(a, |p| p.to_string_lossy().into_owned()) })
        .collect();
    match args.first().map(String::as_str) {
        Some("--help") => return println!("{HELP}"),
        Some("--version") => return println!("lekha {}", sys::VERSION),
        Some("--tray") => {
            if let Err(e) = sys::tray() {
                eprintln!("tray: {e}");
                std::process::exit(1);
            }
            return;
        }
        _ => {}
    }
    let script = script::Script::from_env();
    if script.is_none() {
        // Hand over to a window that is already open.
        let mut sent = false;
        for a in if args.is_empty() { vec!["show".to_string()] } else { args.clone() } {
            let m = a.strip_prefix("--").map_or_else(|| if a == "show" { a.clone() } else { format!("open {a}") }, String::from);
            sent |= sys::send(sys::Role::Gui, &m);
        }
        if sent {
            return;
        }
    }
    let (rgba, size) = sys::icon_rgba();
    let opt = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Lekha")
            .with_app_id("lekha")
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([760.0, 480.0])
            .with_icon(egui::IconData { rgba, width: size, height: size }),
        multisampling: 4,
        ..Default::default()
    };
    let r = eframe::run_native("lekha", opt, Box::new(|cc| Ok(Box::new(app::App::new(cc, args, script)))));
    if let Err(e) = r {
        eprintln!("lekha: {e}");
        std::process::exit(1);
    }
}
