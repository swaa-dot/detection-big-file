mod recycle;
mod scan;

use scan::{Counters, FoundFile, Progress};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use tauri::{State, ipc::Channel};
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

#[derive(Default)]
struct AppState {
    cancel: Mutex<Arc<AtomicBool>>,
    /// Paths from every scan since the app started. Only these can be opened or deleted from the UI.
    listed: Mutex<HashSet<String>>,
}

#[derive(Serialize)]
struct Drive {
    path: String,
    total: u64,
    free: u64,
}

#[derive(Serialize)]
struct ScanResult {
    files: Vec<FoundFile>,
    truncated: bool,
    cancelled: bool,
    totals: Progress,
    cloud_only: u64,
    elapsed_ms: u64,
}

#[tauri::command]
async fn list_drives() -> Vec<Drive> {
    ('A'..='Z')
        .filter_map(|letter| {
            let path = format!("{letter}:\\");
            let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
            let (mut free, mut total) = (0u64, 0u64);
            // SAFETY: `wide` is NUL-terminated and the out pointers are valid u64s.
            let ok = unsafe {
                GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, std::ptr::null_mut())
            };
            (ok != 0 && total > 0).then_some(Drive { path, total, free })
        })
        .collect()
}

#[tauri::command]
async fn start_scan(
    root: String,
    on_progress: Channel<Progress>,
    state: State<'_, AppState>,
) -> Result<ScanResult, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    // Replacing the flag also stops a scan that is still running.
    std::mem::replace(&mut *state.cancel.lock().unwrap(), cancel.clone()).store(true, Relaxed);

    let result = tauri::async_runtime::spawn_blocking(move || {
        run_scan(&PathBuf::from(root), &cancel, |p| {
            let _ = on_progress.send(p);
        })
    })
    .await
    .map_err(|e| e.to_string())??;

    state.listed.lock().unwrap().extend(result.files.iter().map(|f| f.path.clone()));
    Ok(result)
}

fn run_scan(
    root: &Path,
    cancel: &AtomicBool,
    report: impl Fn(Progress) + Send,
) -> Result<ScanResult, String> {
    let started = Instant::now();
    let counters = Counters::default();
    let (done, finished) = mpsc::channel::<()>();

    let outcome = std::thread::scope(|s| {
        let counters = &counters;
        s.spawn(move || {
            while finished.recv_timeout(Duration::from_millis(150))
                == Err(mpsc::RecvTimeoutError::Timeout)
            {
                report(counters.snapshot());
            }
        });
        let outcome = scan::scan(root, scan::MIN_SIZE, scan::MAX_RESULTS, counters, cancel);
        drop(done);
        outcome
    })
    .map_err(|e| format!("Folder tidak bisa dibuka: {e}"))?;

    Ok(ScanResult {
        files: outcome.files,
        truncated: outcome.truncated,
        cancelled: cancel.load(Relaxed),
        totals: counters.snapshot(),
        cloud_only: counters.cloud_only.load(Relaxed),
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

#[tauri::command]
fn cancel_scan(state: State<'_, AppState>) {
    state.cancel.lock().unwrap().store(true, Relaxed);
}

#[tauri::command]
async fn reveal_file(path: String, state: State<'_, AppState>) -> Result<(), String> {
    ensure_listed(&path, &state)?;
    tauri_plugin_opener::reveal_item_in_dir(&path)
        .map_err(|e| format!("Lokasi file tidak bisa dibuka: {e}"))
}

#[tauri::command]
async fn trash_file(path: String, state: State<'_, AppState>) -> Result<(), String> {
    ensure_listed(&path, &state)?;
    if scan::is_protected(Path::new(&path)) {
        return Err("File ini milik Windows atau program terpasang, jadi tidak dihapus dari sini.".into());
    }
    let target = PathBuf::from(&path);
    tauri::async_runtime::spawn_blocking(move || recycle::move_to_bin(&target))
        .await
        .map_err(|e| e.to_string())??;
    state.listed.lock().unwrap().remove(&path);
    Ok(())
}

fn ensure_listed(path: &str, state: &AppState) -> Result<(), String> {
    if state.listed.lock().unwrap().contains(path) {
        Ok(())
    } else {
        Err("File ini tidak ada di hasil scan.".into())
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            list_drives,
            start_scan,
            cancel_scan,
            reveal_file,
            trash_file
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
