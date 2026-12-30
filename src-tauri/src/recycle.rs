//! Windows permanently deletes files that do not fit in the Recycle Bin, and the
//! silent delete used by the `trash` crate may not ask first. Check the bin before using it.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

const DRIVE_FIXED: u32 = 3;
const BIN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume";

pub fn move_to_bin(path: &Path) -> Result<(), String> {
    let size = std::fs::symlink_metadata(path)
        .map_err(|e| format!("File tidak bisa dibaca: {e}"))?
        .len();
    ensure_fits(size, bin_capacity(path))?;
    trash::delete(path).map_err(|e| {
        format!("Gagal memindahkan ke Recycle Bin. File mungkin sedang dipakai program lain. ({e})")
    })
}

fn ensure_fits(size: u64, capacity: Option<u64>) -> Result<(), String> {
    match capacity {
        Some(cap) if size < cap => Ok(()),
        Some(_) => Err("File ini lebih besar dari kapasitas Recycle Bin, jadi Windows akan menghapusnya permanen. Hapus lewat File Explorer kalau kamu yakin.".into()),
        None => Err("Recycle Bin tidak tersedia untuk drive ini, jadi file bisa terhapus permanen. Hapus lewat File Explorer kalau kamu yakin.".into()),
    }
}

/// Bin capacity in bytes for the volume holding `path`, or None when it has no usable bin.
fn bin_capacity(path: &Path) -> Option<u64> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut mount = vec![0u16; wide.len().max(261)];
    let mut volume = [0u16; 64];
    // SAFETY: inputs are NUL-terminated and each output buffer is passed with its own length.
    unsafe {
        if GetVolumePathNameW(wide.as_ptr(), mount.as_mut_ptr(), mount.len() as u32) == 0
            || GetDriveTypeW(mount.as_ptr()) != DRIVE_FIXED
            || GetVolumeNameForVolumeMountPointW(
                mount.as_ptr(),
                volume.as_mut_ptr(),
                volume.len() as u32,
            ) == 0
        {
            return None;
        }
    }
    let volume = String::from_utf16_lossy(&volume);
    let guid = &volume[volume.find('{')?..=volume.find('}')?];
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(format!(r"{BIN_KEY}\{guid}")).ok()?;
    if key.get_value::<u32, _>("NukeOnDelete").unwrap_or(0) != 0 {
        return None;
    }
    let megabytes: u32 = key.get_value("MaxCapacity").ok()?;
    Some(u64::from(megabytes) * 1024 * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_files_that_would_be_deleted_permanently() {
        assert!(ensure_fits(10, Some(100)).is_ok());
        assert!(ensure_fits(100, Some(100)).is_err());
        assert!(ensure_fits(10, None).is_err());
        assert_eq!(bin_capacity(Path::new(r"\\nohost\share\a.bin")), None);
    }

    /// Puts one small file in the real Recycle Bin, then removes only that item again.
    #[test]
    #[ignore]
    fn round_trip_through_real_bin() {
        let dir = tempfile::Builder::new()
            .prefix("dbf-test-")
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))
            .unwrap();
        let file = dir.path().join("dbf-recycle-check.bin");
        std::fs::write(&file, b"test").unwrap();
        println!("capacity: {:?}", bin_capacity(&file));
        move_to_bin(&file).unwrap();
        assert!(!file.exists());
        let mine: Vec<_> = trash::os_limited::list()
            .unwrap()
            .into_iter()
            .filter(|i| i.original_path() == file)
            .collect();
        assert_eq!(mine.len(), 1);
        trash::os_limited::purge_all(mine).unwrap();
    }
}
