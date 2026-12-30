use rayon::Scope;
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::UNIX_EPOCH;

pub const MIN_SIZE: u64 = 10 * 1024 * 1024;
pub const MAX_RESULTS: usize = 5000;

// OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS: OneDrive files not stored locally.
const CLOUD_ONLY: u32 = 0x1000 | 0x4_0000 | 0x40_0000;

#[derive(Default)]
pub struct Counters {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub unreadable: AtomicU64,
    pub cloud_only: AtomicU64,
}

#[derive(Serialize, Clone)]
pub struct Progress {
    pub files: u64,
    pub bytes: u64,
    pub unreadable: u64,
}

impl Counters {
    pub fn snapshot(&self) -> Progress {
        Progress {
            files: self.files.load(Relaxed),
            bytes: self.bytes.load(Relaxed),
            unreadable: self.unreadable.load(Relaxed),
        }
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct FoundFile {
    pub path: String,
    pub size: u64,
    /// Milliseconds since the Unix epoch.
    pub modified: Option<u64>,
    /// Belongs to Windows or an installed program, so the app will not delete it.
    pub protected: bool,
}

struct Walk<'a> {
    counters: &'a Counters,
    cancel: &'a AtomicBool,
    min_size: u64,
    limit: usize,
    largest: Mutex<Largest>,
}

#[derive(Default)]
struct Largest {
    heap: BinaryHeap<Reverse<(u64, PathBuf, Option<u64>)>>,
    dropped: bool,
}

pub struct Outcome {
    pub files: Vec<FoundFile>,
    /// More files matched than `limit`; the smallest ones were left out.
    pub truncated: bool,
}

pub fn scan(
    root: &Path,
    min_size: u64,
    limit: usize,
    counters: &Counters,
    cancel: &AtomicBool,
) -> std::io::Result<Outcome> {
    // Fail loudly when the chosen folder itself cannot be opened.
    fs::read_dir(root)?;

    let walk = Walk { counters, cancel, min_size, limit, largest: Mutex::default() };
    rayon::scope(|s| visit(root.to_path_buf(), &walk, s));

    let largest = walk.largest.into_inner().unwrap();
    let files = largest
        .heap
        .into_sorted_vec()
        .into_iter()
        .map(|Reverse((size, path, modified))| FoundFile {
            protected: is_protected(&path),
            path: path.to_string_lossy().into_owned(),
            size,
            modified,
        })
        .collect();
    Ok(Outcome { files, truncated: largest.dropped })
}

fn visit<'s>(dir: PathBuf, walk: &'s Walk<'s>, scope: &Scope<'s>) {
    let Ok(entries) = fs::read_dir(&dir) else {
        walk.counters.unreadable.fetch_add(1, Relaxed);
        return;
    };
    for entry in entries {
        if walk.cancel.load(Relaxed) {
            return;
        }
        // On Windows this metadata comes from the directory listing, without opening the file.
        let Ok((entry, meta)) = entry.and_then(|e| e.metadata().map(|m| (e, m))) else {
            walk.counters.unreadable.fetch_add(1, Relaxed);
            continue;
        };
        // Symlinks and junctions are neither dir nor file here, which also prevents loops.
        if meta.is_dir() {
            let path = entry.path();
            scope.spawn(move |s| visit(path, walk, s));
        } else if meta.is_file() {
            walk.counters.files.fetch_add(1, Relaxed);
            if meta.file_attributes() & CLOUD_ONLY != 0 {
                walk.counters.cloud_only.fetch_add(1, Relaxed);
                continue;
            }
            let size = meta.len();
            walk.counters.bytes.fetch_add(size, Relaxed);
            if size >= walk.min_size {
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64);
                let mut largest = walk.largest.lock().unwrap();
                largest.heap.push(Reverse((size, entry.path(), modified)));
                if largest.heap.len() > walk.limit {
                    largest.heap.pop();
                    largest.dropped = true;
                }
            }
        }
    }
}

pub fn is_protected(path: &Path) -> bool {
    const SYSTEM_DIRS: [&str; 8] = [
        "windows",
        "program files",
        "program files (x86)",
        "programdata",
        "recovery",
        "$recycle.bin",
        "system volume information",
        "boot",
    ];
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(p) => Some(p.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    match parts.as_slice() {
        [file] => file.ends_with(".sys"),
        [top, ..] => SYSTEM_DIRS.contains(&top.as_str()),
        [] => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(dir: &Path, name: &str, size: u64) {
        fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
        fs::File::create(dir.join(name)).unwrap().set_len(size).unwrap();
    }

    #[test]
    fn finds_nested_files_largest_first_and_respects_minimum() {
        let t = tempfile::tempdir().unwrap();
        make(t.path(), "a.bin", 300);
        make(t.path(), "x/y/b.bin", 900);
        make(t.path(), "x/small.bin", 99);
        let c = Counters::default();
        let out = scan(t.path(), 100, 10, &c, &AtomicBool::new(false)).unwrap();
        assert_eq!(out.files.iter().map(|f| f.size).collect::<Vec<_>>(), [900, 300]);
        assert!(!out.truncated);
        assert_eq!((c.snapshot().files, c.snapshot().bytes), (3, 1299));
    }

    #[test]
    fn keeps_the_largest_when_over_the_limit() {
        let t = tempfile::tempdir().unwrap();
        for i in 1..=20 {
            make(t.path(), &format!("d{i}/f"), i * 10);
        }
        let out = scan(t.path(), 1, 3, &Counters::default(), &AtomicBool::new(false)).unwrap();
        assert_eq!(out.files.iter().map(|f| f.size).collect::<Vec<_>>(), [200, 190, 180]);
        assert!(out.truncated);
    }

    #[test]
    fn cancelled_scan_stops_and_missing_root_errors() {
        let t = tempfile::tempdir().unwrap();
        make(t.path(), "a", 10);
        let out = scan(t.path(), 1, 3, &Counters::default(), &AtomicBool::new(true)).unwrap();
        assert!(out.files.is_empty());
        let gone = t.path().join("gone");
        assert!(scan(&gone, 1, 3, &Counters::default(), &AtomicBool::new(false)).is_err());
    }

    #[test]
    fn protects_system_locations_only() {
        for p in [r"C:\Windows\a.dll", r"C:\pagefile.sys", r"c:\program files\x\y.exe"] {
            assert!(is_protected(Path::new(p)), "{p}");
        }
        for p in [r"C:\Users\me\film.mkv", r"E:\game\Windows\a.pak", r"E:\film.mkv"] {
            assert!(!is_protected(Path::new(p)), "{p}");
        }
    }

    /// Manual check: set SCAN_ROOT, then `cargo test --release real_folder -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_folder() {
        let root = std::env::var("SCAN_ROOT").unwrap();
        let c = Counters::default();
        let start = std::time::Instant::now();
        let out = scan(Path::new(&root), MIN_SIZE, 20, &c, &AtomicBool::new(false)).unwrap();
        let p = c.snapshot();
        eprintln!("{:?} files={} unreadable={}", start.elapsed(), p.files, p.unreadable);
        for f in out.files {
            println!("{:>10.1} MB  {}", f.size as f64 / 1048576.0, f.path);
        }
    }
}
