# Detection Big File (DBF)

A Windows app that finds the largest files on your laptop, then lets you open their location or move them to the Recycle Bin.

Built with Tauri 2, Rust, Svelte, and TypeScript.

## Run

```powershell
npm install
npm run tauri dev
```

## Build the installer

```powershell
npm run tauri build
```

The output is in `src-tauri/target/release/bundle/nsis/`.

## Test

```powershell
npm run check
cargo test --manifest-path src-tauri/Cargo.toml
```

## Behavior

- Only files of 10 MB and above are listed, up to the 5,000 largest.
- Files that belong to Windows or installed programs cannot be deleted from the app.
- Files that do not fit in the Recycle Bin are refused, because Windows would delete them permanently.
- OneDrive files that exist only in the cloud are skipped, because they take up no disk space.

`search-file.cjs` is the original script: `node search-file.cjs "E:\folder"`.
