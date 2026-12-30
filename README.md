# Detection Big File

Aplikasi Windows untuk mencari file terbesar di laptop, lalu membuka lokasinya atau memindahkannya ke Recycle Bin.

Dibuat dengan Tauri 2, Rust, Svelte, dan TypeScript.

## Menjalankan

```powershell
npm install
npm run tauri dev
```

## Membuat installer

```powershell
npm run tauri build
```

Hasilnya ada di `src-tauri/target/release/bundle/nsis/`.

## Tes

```powershell
npm run check
cargo test --manifest-path src-tauri/Cargo.toml
```

## Perilaku

- Hanya file 10 MB ke atas yang ditampilkan, maksimal 5.000 file terbesar.
- File milik Windows dan program terpasang tidak bisa dihapus dari aplikasi.
- File yang tidak muat di Recycle Bin ditolak, karena Windows akan menghapusnya permanen.
- File OneDrive yang hanya ada di cloud dilewati, karena tidak memakai ruang disk.

`search-file.cjs` adalah script awal: `node search-file.cjs "E:\folder"`.
