//! The library on disk.
//!
//! Folders are real folders. A notebook is a directory `Name.lekha/`:
//!
//! ```text
//! notebook.json      page list and metadata
//! pages/<id>.json.gz ink, text and pictures of one page
//! assets/<sha>.<ext> imported PDFs, pictures and recordings
//! thumb.png          library preview
//! ```
//!
//! Only changed pages are rewritten, which keeps autosave cheap and makes the
//! folder friendly to Syncthing, Dropbox and backups. Every write goes to a
//! temporary file first and is then renamed over the old one.

use crate::model::*;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

pub const EXT: &str = "lekha";
const TRASH: &str = ".trash";

pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".tmp-{:x}", new_id()));
    let r = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

/// Turn a title into a safe file name on every OS.
pub fn safe_name(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '-' } else { c })
        .collect();
    let t = t.trim().trim_matches('.').trim();
    // Most file systems limit names to 255 bytes, and Thai takes three bytes a letter.
    let mut end = t.len().min(180);
    while !t.is_char_boundary(end) {
        end -= 1;
    }
    let t = t[..end].trim_end();
    let stem = t.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")));
    if t.is_empty() {
        "Untitled".into()
    } else if reserved {
        format!("_{t}")
    } else {
        t.into()
    }
}

/// `dir/name[.ext]`, with " 2", " 3"... added if it is taken.
pub fn free_path(dir: &Path, name: &str, ext: Option<&str>) -> PathBuf {
    let name = safe_name(name);
    let mk = |n: String| dir.join(ext.map_or(n.clone(), |e| format!("{n}.{e}")));
    let mut p = mk(name.clone());
    let mut i = 2;
    while p.exists() {
        p = mk(format!("{name} {i}"));
        i += 1;
    }
    p
}

pub fn title_of(path: &Path) -> String {
    let n = path.file_name().unwrap_or_default().to_string_lossy();
    n.strip_suffix(".lekha").unwrap_or(&n).to_string()
}

pub fn save(dir: &Path, nb: &mut Notebook) -> io::Result<()> {
    fs::create_dir_all(dir.join("pages"))?;
    for p in &mut nb.pages {
        if p.dirty && let Some(items) = &p.items {
            let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
            serde_json::to_writer(&mut gz, &**items)?;
            write_atomic(&dir.join(format!("pages/{}.json.gz", p.id)), &gz.finish()?)?;
            p.dirty = false;
        }
    }
    // Written last: the page list never refers to a page that is not on disk yet.
    write_atomic(&dir.join("notebook.json"), &serde_json::to_vec_pretty(nb)?)
}

pub fn load(dir: &Path) -> io::Result<Notebook> {
    let nb: Notebook = serde_json::from_slice(&fs::read(dir.join("notebook.json"))?)?;
    if nb.format > FORMAT {
        return Err(io::Error::other("made by a newer version of Lekha"));
    }
    Ok(nb)
}

pub fn load_page(dir: &Path, p: &mut Page) -> io::Result<()> {
    if p.items.is_some() {
        return Ok(());
    }
    let f = fs::File::open(dir.join(format!("pages/{}.json.gz", p.id)))?;
    let mut s = String::new();
    GzDecoder::new(f).read_to_string(&mut s)?;
    let items: Vec<Arc<Item>> = serde_json::from_str::<Vec<Item>>(&s)?.into_iter().map(Arc::new).collect();
    p.items = Some(Arc::new(items));
    p.rev = next_rev();
    Ok(())
}

/// Store bytes under their hash, so importing the same file twice costs nothing.
pub fn add_asset(dir: &Path, data: &[u8], ext: &str) -> io::Result<String> {
    let name = format!("{}.{ext}", hex(&Sha256::digest(data)[..16]));
    let p = dir.join("assets").join(&name);
    if !p.exists() {
        write_atomic(&p, data)?;
    }
    Ok(name)
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Pack a notebook into a single file for sharing.
pub fn pack(dir: &Path, out: &Path) -> io::Result<()> {
    let mut buf = io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for sub in ["", "pages", "assets"] {
            let Ok(rd) = fs::read_dir(dir.join(sub)) else { continue };
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if e.path().is_file() && !n.starts_with(".tmp-") {
                    let full = if sub.is_empty() { n } else { format!("{sub}/{n}") };
                    z.start_file(full, opt).map_err(io::Error::other)?;
                    z.write_all(&fs::read(e.path())?)?;
                }
            }
        }
        z.finish().map_err(io::Error::other)?;
    }
    write_atomic(out, buf.get_ref())
}

/// Unpack a shared notebook. Entry names are checked: a file can not escape the notebook.
pub fn unpack(file: &Path, dest: &Path) -> io::Result<()> {
    const MAX: u64 = 4 << 30;
    let mut z = zip::ZipArchive::new(fs::File::open(file)?).map_err(io::Error::other)?;
    if z.index_for_name("notebook.json").is_none() {
        return Err(io::Error::other("not a Lekha notebook"));
    }
    let mut left = MAX;
    for i in 0..z.len() {
        let e = z.by_index(i).map_err(io::Error::other)?;
        let name = e.name().map_err(io::Error::other)?.to_string();
        let ok = match name.split('/').collect::<Vec<_>>()[..] {
            ["notebook.json" | "thumb.png"] => true,
            ["pages" | "assets", f] => {
                !f.is_empty() && !f.starts_with('.') && f.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
            }
            _ => false,
        };
        if !ok {
            continue;
        }
        let mut data = Vec::new();
        e.take(left).read_to_end(&mut data)?;
        left -= data.len() as u64;
        if left == 0 {
            return Err(io::Error::other("notebook is too large"));
        }
        write_atomic(&dest.join(name), &data)?;
    }
    load(dest).map(|_| ())
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub title: String,
    pub folder: bool,
    pub modified: i64,
    pub pages: usize,
    pub favorite: bool,
    pub cover: u8,
    pub children: usize,
}

fn is_notebook(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == EXT) && p.join("notebook.json").is_file()
}

/// Just the fields the library shows, so listing does not build every page.
#[derive(serde::Deserialize)]
struct Head {
    modified: i64,
    #[serde(default)]
    favorite: bool,
    #[serde(default)]
    cover: u8,
    pages: Vec<serde::de::IgnoredAny>,
}

pub fn list(dir: &Path) -> Vec<Entry> {
    let Ok(rd) = fs::read_dir(dir) else { return vec![] };
    let mut v = Vec::new();
    for e in rd.flatten() {
        let path = e.path();
        let hidden = e.file_name().to_string_lossy().starts_with('.');
        if hidden || !path.is_dir() {
            continue;
        }
        let mut en = Entry {
            title: title_of(&path),
            folder: true,
            modified: e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as i64),
            pages: 0,
            favorite: false,
            cover: 0,
            children: 0,
            path,
        };
        if is_notebook(&en.path) {
            let Some(h) = fs::read(en.path.join("notebook.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<Head>(&b).ok())
            else {
                continue;
            };
            en.folder = false;
            en.modified = h.modified;
            en.favorite = h.favorite;
            en.cover = h.cover;
            en.pages = h.pages.len();
        } else {
            en.children = fs::read_dir(&en.path)
                .map_or(0, |r| r.flatten().filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.')).count());
        }
        v.push(en);
    }
    v
}

/// Every notebook below `dir`.
pub fn walk(dir: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in list(&d) {
            if e.folder {
                stack.push(e.path);
            } else {
                out.push(e);
            }
        }
    }
    out
}

/// Move into the library's own trash, remembering where it came from.
pub fn trash(root: &Path, path: &Path) -> io::Result<()> {
    let bin = root.join(TRASH);
    fs::create_dir_all(&bin)?;
    let slot = bin.join(format!("{:x}", new_id()));
    fs::create_dir(&slot)?;
    let rel = path.strip_prefix(root).unwrap_or(path);
    fs::write(slot.join("origin"), rel.to_string_lossy().as_bytes())?;
    fs::rename(path, slot.join(path.file_name().ok_or(io::ErrorKind::InvalidInput)?))
}

pub fn list_trash(root: &Path) -> Vec<Entry> {
    let Ok(rd) = fs::read_dir(root.join(TRASH)) else { return vec![] };
    rd.flatten().flat_map(|slot| list(&slot.path())).collect()
}

pub fn restore(root: &Path, item: &Path) -> io::Result<()> {
    let slot = item.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let origin = fs::read_to_string(slot.join("origin")).unwrap_or_default();
    let rel = Path::new(&origin);
    let safe = rel.components().all(|c| matches!(c, std::path::Component::Normal(_)));
    let parent = if safe { root.join(rel.parent().unwrap_or(Path::new(""))) } else { root.to_path_buf() };
    fs::create_dir_all(&parent)?;
    let ext = is_notebook(item).then_some(EXT);
    fs::rename(item, free_path(&parent, &title_of(item), ext))?;
    fs::remove_dir_all(slot)
}

/// Permanently delete one trashed item. Refuses anything that is not in the trash.
pub fn purge(root: &Path, item: &Path) -> io::Result<()> {
    let slot = item.parent().ok_or(io::ErrorKind::InvalidInput)?;
    if slot.parent() != Some(&root.join(TRASH)) {
        return Err(io::Error::other("not in trash"));
    }
    fs::remove_dir_all(slot)
}

pub fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)?.flatten() {
        let t = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &t)?;
        } else {
            fs::copy(e.path(), t)?;
        }
    }
    Ok(())
}

/// Drop page and asset files nothing refers to any more. Called when a notebook is
/// opened, when no undo history can still need them.
pub fn collect_garbage(dir: &Path, nb: &Notebook) {
    let mut used: std::collections::HashSet<String> = nb.recordings.iter().map(|r| r.asset.clone()).collect();
    let mut note_bg = |b: &Background| match b {
        Background::Pdf { asset, .. } | Background::Image { asset } => {
            used.insert(asset.clone());
        }
        Background::Paper { .. } => {}
    };
    note_bg(&nb.template);
    for p in &nb.pages {
        note_bg(&p.bg);
    }
    for p in &nb.pages {
        let mut q = p.clone();
        if load_page(dir, &mut q).is_err() {
            return; // Unsure what is used: keep everything.
        }
        for i in q.items() {
            if let Kind::Picture(pic) = &i.kind {
                used.insert(pic.asset.clone());
            }
        }
    }
    let pages: std::collections::HashSet<String> = nb.pages.iter().map(|p| format!("{}.json.gz", p.id)).collect();
    for (sub, keep) in [("pages", &pages), ("assets", &used)] {
        for e in fs::read_dir(dir.join(sub)).into_iter().flatten().flatten() {
            if !keep.contains(&*e.file_name().to_string_lossy()) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("lekha-test-{:x}", new_id()));
        fs::create_dir_all(&d).unwrap();
        d
    }
    fn nb() -> Notebook {
        Notebook::new(A4, Background::Paper { kind: Paper::Ruled, color: [255; 4] }, 1)
    }
    fn tape() -> Arc<Item> {
        Item::new(Kind::Tape(Tape { rect: [1.0, 2.0, 3.0, 4.0], color: [9; 4], open: false }))
    }

    #[test]
    fn save_load_pack_unpack() {
        let d = tmp();
        let a = free_path(&d, "สมุด: ฟิสิกส์/1", Some(EXT));
        assert_eq!(title_of(&a), "สมุด- ฟิสิกส์-1");
        let mut n = nb();
        n.pages[0].set_items(Arc::new(vec![tape()]));
        save(&a, &mut n).unwrap();
        assert!(!n.pages[0].dirty);
        let z = d.join("x.lekha.zip");
        pack(&a, &z).unwrap();
        let b = d.join("b.lekha");
        unpack(&z, &b).unwrap();
        let mut m = load(&b).unwrap();
        load_page(&b, &mut m.pages[0]).unwrap();
        assert_eq!(m.pages[0].items(), n.pages[0].items());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn unpack_ignores_path_traversal() {
        let d = tmp();
        let z = d.join("evil.zip");
        let mut w = zip::ZipWriter::new(fs::File::create(&z).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for (n, b) in [
            ("notebook.json", serde_json::to_vec(&nb()).unwrap()),
            ("../evil.txt", b"x".to_vec()),
            ("pages/../../evil.txt", b"x".to_vec()),
        ] {
            w.start_file(n, o).unwrap();
            w.write_all(&b).unwrap();
        }
        w.finish().unwrap();
        unpack(&z, &d.join("in/out")).unwrap();
        assert!(!d.join("evil.txt").exists() && !d.join("in/evil.txt").exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn trash_restore_purge() {
        let d = tmp();
        let sub = d.join("เรียน");
        let p = sub.join("n.lekha");
        save(&p, &mut nb()).unwrap();
        trash(&d, &p).unwrap();
        assert!(!p.exists() && walk(&d).is_empty());
        let t = list_trash(&d);
        assert_eq!(t.len(), 1);
        restore(&d, &t[0].path).unwrap();
        assert!(p.exists() && list_trash(&d).is_empty());
        assert!(purge(&d, &p).is_err());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn garbage_keeps_used_files() {
        let d = tmp().join("g.lekha");
        let mut n = nb();
        let used = add_asset(&d, b"used", "png").unwrap();
        let unused = add_asset(&d, b"unused", "png").unwrap();
        n.pages[0].set_items(Arc::new(vec![Item::new(Kind::Picture(Picture { rect: [0.0; 4], asset: used.clone(), rot: 0.0 }))]));
        save(&d, &mut n).unwrap();
        collect_garbage(&d, &load(&d).unwrap());
        assert!(d.join("assets").join(used).exists() && !d.join("assets").join(unused).exists());
        fs::remove_dir_all(d.parent().unwrap()).unwrap();
    }

    #[test]
    fn reserved_names() {
        assert_eq!(safe_name("con"), "_con");
        assert_eq!(safe_name(" .. "), "Untitled");
        assert!(safe_name(&"ก".repeat(300)).len() <= 180);
    }
}
