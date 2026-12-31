<script lang="ts">
  import "../app.css";
  import { onMount } from "svelte";
  import { Channel, invoke } from "@tauri-apps/api/core";
  import { open } from "@tauri-apps/plugin-dialog";
  import {
    MB, TYPES, folderOf, formatCount, formatDate, formatSize, nameOf, typeOf,
    type Drive, type FoundFile, type Progress, type ScanResult,
  } from "$lib/files";

  const PAGE = 200;
  const SIZES = [10, 50, 100, 500, 1024];

  let drives = $state<Drive[]>([]);
  let refreshing = $state(false);
  let folders = $state<string[]>([]);
  // Holds only drives or only folders, never both.
  let selected = $state<string[]>([]);
  let scanning = $state(false);
  let cancelling = $state(false);
  let progress = $state<Progress>({ files: 0, bytes: 0, unreadable: 0 });
  // Finished scans by location, so switching back does not scan again.
  let results = $state.raw<Record<string, ScanResult>>({});
  let queue = $state<string[]>([]);
  let scanningRoot = $state("");
  let error = $state("");
  let notice = $state("");

  let minMb = $state(10);
  let type = $state("");
  let query = $state("");
  let shown = $state(PAGE);

  let dialog: HTMLDialogElement;
  let target = $state<FoundFile | null>(null);
  let deleting = $state(false);
  let deleteError = $state("");

  const scanned = $derived(selected.filter((p) => results[p]));
  const unscanned = $derived(selected.filter((p) => !results[p]));
  const pending = $derived(selected.filter((p) => !results[p] || results[p].cancelled));
  const result = $derived(scanned.length ? merge(scanned) : null);

  function merge(roots: string[]): ScanResult {
    if (roots.length === 1) return results[roots[0]];
    // A folder inside another selected folder must not be counted twice.
    const outer = roots
      .filter((p) => !roots.some((o) => o !== p && p.startsWith(`${o}\\`)))
      .map((p) => results[p]);
    const all = roots.map((p) => results[p]);
    const files = new Map(all.flatMap((r) => r.files).map((f) => [f.path, f]));
    const sum = (pick: (r: ScanResult) => number) => outer.reduce((n, r) => n + pick(r), 0);
    return {
      files: [...files.values()].sort((a, b) => b.size - a.size),
      truncated: all.some((r) => r.truncated),
      cancelled: all.some((r) => r.cancelled),
      totals: {
        files: sum((r) => r.totals.files),
        bytes: sum((r) => r.totals.bytes),
        unreadable: sum((r) => r.totals.unreadable),
      },
      cloud_only: sum((r) => r.cloud_only),
      elapsed_ms: all.reduce((n, r) => n + r.elapsed_ms, 0),
    };
  }

  const matches = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return (result?.files ?? []).filter(
      (f) =>
        f.size >= minMb * MB &&
        (!type || typeOf(f.path) === type) &&
        (!q || f.path.toLowerCase().includes(q)),
    );
  });
  const largest = $derived(result?.files[0]?.size ?? 1);
  const matchedBytes = $derived(matches.reduce((sum, f) => sum + f.size, 0));

  $effect(() => {
    void [minMb, type, query, result];
    shown = PAGE;
  });

  onMount(() => {
    autoRefresh();
    const refresh = () => document.hidden || autoRefresh();
    const timer = setInterval(refresh, 3000);
    window.addEventListener("focus", refresh);
    return () => {
      clearInterval(timer);
      window.removeEventListener("focus", refresh);
    };
  });

  let pendingDrives: Promise<void> | null = null;

  // A manual refresh during an automatic one waits for the same read.
  function loadDrives() {
    return (pendingDrives ??= readDrives().finally(() => (pendingDrives = null)));
  }

  async function readDrives() {
    const before = drives;
    drives = await invoke<Drive[]>("list_drives");
    if (!before.length && !selected.length && drives.length) selected = [drives[0].path];
    // Another disk may come back under the same letter, so its old result goes too.
    for (const { path } of before) if (!isDrive(path)) forget(path);
  }

  const isDrive = (path: string) => drives.some((d) => d.path === path);

  function forget(path: string) {
    selected = selected.filter((p) => p !== path);
    const { [path]: _, ...rest } = results;
    results = rest;
  }

  function select(paths: string[]) {
    const kept = selected.filter((p) => isDrive(p) === isDrive(paths[0]));
    selected = [...new Set([...kept, ...paths])];
  }

  function toggle(path: string) {
    if (selected.includes(path)) selected = selected.filter((p) => p !== path);
    else select([path]);
  }

  function removeFolder(path: string) {
    folders = folders.filter((p) => p !== path);
    forget(path);
  }

  async function autoRefresh() {
    try {
      await loadDrives();
    } catch (e) {
      // Keep the last known numbers; the next refresh tries again.
      if (!drives.length) error = `Daftar drive tidak bisa dibaca: ${e}`;
    }
  }

  async function refreshDrives() {
    error = notice = "";
    refreshing = true;
    try {
      await loadDrives();
      notice = `Info drive diperbarui pukul ${new Date().toLocaleTimeString("id-ID")}.`;
    } catch (e) {
      error = `Info drive tidak bisa diperbarui: ${e}`;
    } finally {
      refreshing = false;
    }
  }

  async function addFolders() {
    try {
      const picked = await open({ directory: true, multiple: true, title: "Pilih folder untuk dipindai" });
      if (!picked?.length) return;
      // The picker also allows a whole drive, which already has its own card.
      const added = picked.filter((p) => !isDrive(p));
      folders = [...new Set([...folders, ...added])];
      select(added.length ? added : picked);
    } catch (e) {
      error = `Pemilih folder tidak bisa dibuka: ${e}`;
    }
  }

  async function scan() {
    error = notice = "";
    queue = pending.length ? pending : selected;
    scanning = true;
    const errors: string[] = [];
    for (const root of queue) {
      if (cancelling) break;
      scanningRoot = root;
      progress = { files: 0, bytes: 0, unreadable: 0 };
      const onProgress = new Channel<Progress>();
      onProgress.onmessage = (p) => (progress = p);
      try {
        const found = await invoke<ScanResult>("start_scan", { root, onProgress });
        if (found.cancelled && results[root] && !results[root].cancelled) {
          notice = "Scan ulang dihentikan. Hasil sebelumnya tetap ditampilkan.";
        } else {
          results = { ...results, [root]: found };
        }
      } catch (e) {
        errors.push(`${root}: ${e}`);
      }
    }
    error = errors.join(" ");
    scanning = cancelling = false;
  }

  function cancel() {
    cancelling = true;
    invoke("cancel_scan");
  }

  async function reveal(file: FoundFile) {
    error = notice = "";
    try {
      await invoke("reveal_file", { path: file.path });
    } catch (e) {
      error = String(e);
    }
  }

  function askDelete(file: FoundFile) {
    target = file;
    deleteError = "";
    dialog.showModal();
  }

  async function confirmDelete() {
    if (!target) return;
    const { path, size } = target;
    deleting = true;
    deleteError = "";
    try {
      await invoke("trash_file", { path });
      results = Object.fromEntries(
        Object.entries(results).map(([root, r]) => [
          root,
          { ...r, files: r.files.filter((f) => f.path !== path) },
        ]),
      );
      notice = `${nameOf(path)} (${formatSize(size)}) dipindahkan ke Recycle Bin. Ruang disk baru bertambah setelah Recycle Bin dikosongkan.`;
      dialog.close();
    } catch (e) {
      deleteError = String(e);
    } finally {
      deleting = false;
    }
  }

  function resetFilters() {
    minMb = 10;
    type = query = "";
  }
</script>

<header>
  <h1>Detection Big File</h1>
  <fieldset disabled={scanning}>
    <legend>Pilih satu atau beberapa drive, atau beberapa folder. Drive dan folder tidak bisa dicampur.</legend>
    <div class="places">
      {#each drives as d (d.path)}
        <label class="place">
          <input type="checkbox" checked={selected.includes(d.path)} onchange={() => toggle(d.path)} />
          <span class="place-name">Drive {d.path.slice(0, 2)}</span>
          <span class="muted">{formatSize(d.free)} kosong dari {formatSize(d.total)}</span>
          <span class="bar" aria-hidden="true">
            <span style:width="{((d.total - d.free) / d.total) * 100}%"></span>
          </span>
        </label>
      {/each}
      {#each folders as path (path)}
        <div class="folder">
          <label class="place">
            <input type="checkbox" checked={selected.includes(path)} onchange={() => toggle(path)} />
            <span class="place-name path">{nameOf(path)}</span>
            <span class="muted path" title={path}>{path}</span>
          </label>
          <button class="remove" onclick={() => removeFolder(path)} title="Hilangkan dari daftar" aria-label="Hilangkan {path} dari daftar">&times;</button>
        </div>
      {/each}
    </div>
  </fieldset>
  <div class="actions">
    {#if scanning}
      <button class="primary" onclick={cancel} disabled={cancelling}>
        {cancelling ? "Menghentikan..." : "Hentikan scan"}
      </button>
    {:else}
      <button class="primary" onclick={scan} disabled={!selected.length}>
        {selected.length && !pending.length ? "Scan ulang" : "Cari file besar"}
      </button>
    {/if}
    <button onclick={addFolders} disabled={scanning}>Tambah folder</button>
    <button onclick={refreshDrives} disabled={refreshing}>
      {refreshing ? "Memperbarui..." : "Refresh"}
    </button>
  </div>
</header>

<main>
  <div aria-live="polite">
    {#if notice}<p class="message">{notice}</p>{/if}
  </div>
  {#if error}<p class="message error" role="alert">{error}</p>{/if}

  {#if scanning}
    <section class="state">
      <h2>Memindai {scanningRoot}</h2>
      {#if queue.length > 1}<p class="muted">Lokasi {queue.indexOf(scanningRoot) + 1} dari {queue.length}</p>{/if}
      <p class="total">{formatSize(progress.bytes)}</p>
      <p class="muted">{formatCount(progress.files)} file sudah diperiksa</p>
    </section>
  {:else if result}
    <section aria-labelledby="results">
      <div class="summary">
        <h2 id="results">{formatCount(matches.length)} file besar, total {formatSize(matchedBytes)}</h2>
        <p class="muted">
          {scanned.join(", ")}: {formatCount(result.totals.files)} file diperiksa dalam
          {(result.elapsed_ms / 1000).toLocaleString("id-ID", { maximumFractionDigits: 1 })} detik.
          {#if result.cancelled}Scan dihentikan, jadi hasilnya belum lengkap.{/if}
          {#if result.totals.unreadable}{formatCount(result.totals.unreadable)} lokasi tidak bisa dibaca karena izin atau terkunci.{/if}
          {#if result.cloud_only}{formatCount(result.cloud_only)} file yang hanya ada di cloud dilewati.{/if}
          {#if result.truncated}Hanya {formatCount(5000)} file terbesar per lokasi yang disimpan.{/if}
        </p>
        {#if unscanned.length}<p>Belum dipindai: {unscanned.join(", ")}. Tekan "Cari file besar" untuk menambahkannya.</p>{/if}
      </div>

      {#if result.files.length === 0}
        <div class="state">
          <h2>Tidak ada file 10 MB ke atas</h2>
          <p class="muted">Coba pindai drive atau folder lain.</p>
        </div>
      {:else}
        <div class="filters">
          <label>Ukuran minimum
            <select bind:value={minMb}>
              {#each SIZES as s}<option value={s}>{formatSize(s * MB)}</option>{/each}
            </select>
          </label>
          <label>Tipe
            <select bind:value={type}>
              <option value="">Semua tipe</option>
              {#each TYPES as t}<option>{t}</option>{/each}
            </select>
          </label>
          <label class="search">Nama atau folder
            <input type="search" bind:value={query} />
          </label>
        </div>

        {#if matches.length === 0}
          <div class="state">
            <h2>Tidak ada file yang cocok</h2>
            <button onclick={resetFilters}>Hapus filter</button>
          </div>
        {:else}
          <ul>
            {#each matches.slice(0, shown) as f (f.path)}
              <li>
                <div class="size">
                  {formatSize(f.size)}
                  <span class="bar" aria-hidden="true">
                    <span style:width="{(f.size / largest) * 100}%"></span>
                  </span>
                </div>
                <div class="file">
                  <span class="name" title={f.path}>{nameOf(f.path)}</span>
                  <span class="muted path" title={f.path}>{folderOf(f.path)}</span>
                </div>
                <span class="muted date">{formatDate(f.modified)}</span>
                <div class="row-actions">
                  <button onclick={() => reveal(f)} aria-label="Buka lokasi {nameOf(f.path)}">Buka lokasi</button>
                  {#if f.protected}
                    <span class="muted system" title="Milik Windows atau program terpasang">File sistem</span>
                  {:else}
                    <button class="danger" onclick={() => askDelete(f)} aria-label="Hapus {nameOf(f.path)}">Hapus</button>
                  {/if}
                </div>
              </li>
            {/each}
          </ul>
          {#if matches.length > shown}
            <button class="more" onclick={() => (shown += PAGE)}>
              Tampilkan {formatCount(Math.min(PAGE, matches.length - shown))} file berikutnya
            </button>
          {/if}
        {/if}
      {/if}
    </section>
  {:else if !error}
    <section class="state">
      <h2>Pilih lokasi, lalu cari file besar</h2>
      <p class="muted">File 10 MB ke atas akan diurutkan dari yang terbesar. Scan tidak mengubah file apa pun.</p>
    </section>
  {/if}
</main>

<dialog bind:this={dialog} aria-labelledby="confirm" oncancel={(e) => deleting && e.preventDefault()}>
  {#if target}
    <h2 id="confirm">Pindahkan ke Recycle Bin?</h2>
    <p class="name">{nameOf(target.path)} ({formatSize(target.size)})</p>
    <p class="muted full-path">{folderOf(target.path)}</p>
    {#if deleteError}<p class="error" role="alert">{deleteError}</p>{/if}
    <div class="actions">
      <button onclick={() => dialog.close()} disabled={deleting}>Batal</button>
      <button class="danger" onclick={confirmDelete} disabled={deleting}>
        {deleting ? "Memindahkan..." : "Pindahkan ke Recycle Bin"}
      </button>
    </div>
  {/if}
</dialog>

<style>
  header { padding: 20px 24px; background: var(--surface); border-bottom: 1px solid var(--line); display: grid; gap: 14px; }
  h1 { font-size: 20px; font-weight: 600; }
  h2 { font-size: 17px; font-weight: 600; }
  main { padding: 20px 24px 40px; }
  .muted { color: var(--muted); }
  .error { color: var(--danger); }

  fieldset { border: 0; padding: 0; margin: 0; min-width: 0; }
  legend { padding: 0; margin-bottom: 8px; color: var(--muted); }
  .places { display: flex; flex-wrap: wrap; gap: 10px; }
  .place { display: grid; grid-template-columns: auto 1fr; gap: 2px 8px; width: 250px; max-width: 100%; padding: 10px 12px; border: 1px solid var(--control-line); border-radius: 6px; }
  .place:hover { background: var(--hover); }
  .place:has(:checked) { border-color: var(--accent); box-shadow: inset 0 0 0 1px var(--accent); }
  .place:has(:focus-visible) { outline: 2px solid var(--accent); outline-offset: 2px; }
  .place:has(:disabled) { cursor: not-allowed; opacity: 0.7; }
  .folder { position: relative; width: 250px; max-width: 100%; }
  .folder .place { width: 100%; padding-right: 52px; }
  .remove { position: absolute; top: 50%; right: 8px; width: 36px; padding: 0; translate: 0 -50%; border-color: transparent; font-size: 18px; }
  .place input { accent-color: var(--accent); margin: 0; align-self: center; }
  .place-name { font-weight: 600; }
  .place .muted, .place .bar { grid-column: 1 / -1; }

  .bar { display: block; height: 5px; margin-top: 4px; background: var(--track); border-radius: 2px; overflow: hidden; }
  .bar span { display: block; height: 100%; min-width: 2px; background: var(--accent); }

  button { min-height: 36px; padding: 6px 14px; background: transparent; border: 1px solid var(--control-line); border-radius: 4px; }
  button:hover:enabled { background: var(--hover); }
  button:active:enabled { transform: translateY(1px); }
  button:disabled { opacity: 0.6; border-style: dashed; }
  .primary { background: var(--accent); border-color: var(--accent); color: var(--on-accent); font-weight: 600; }
  .primary:hover:enabled { background: var(--accent-hover); }
  .danger { color: var(--danger); border-color: var(--danger); }
  .actions { display: flex; flex-wrap: wrap; gap: 10px; }

  .message { padding: 10px 12px; margin-bottom: 16px; background: var(--surface); border: 1px solid var(--line); border-radius: 4px; overflow-wrap: anywhere; }
  .state { padding: 56px 0; display: grid; gap: 8px; justify-items: start; }
  .total { font-size: 44px; line-height: 1.1; font-weight: 600; font-variant-numeric: tabular-nums; }
  .summary { display: grid; gap: 4px; margin-bottom: 18px; }

  .filters { display: flex; flex-wrap: wrap; gap: 12px; margin-bottom: 12px; }
  .filters label { display: grid; gap: 4px; color: var(--muted); }
  .search { flex: 1 1 200px; }
  select, input[type="search"] { min-height: 36px; padding: 6px 8px; width: 100%; color: var(--text); background: var(--surface); border: 1px solid var(--control-line); border-radius: 4px; }
  select:hover, input[type="search"]:hover { border-color: var(--text); }

  ul { list-style: none; margin: 0; padding: 0; border-top: 1px solid var(--line); }
  li { display: grid; grid-template-columns: 96px minmax(0, 1fr) 96px 200px; gap: 16px; align-items: center; padding: 10px 0; border-bottom: 1px solid var(--line); }
  .size { font-weight: 600; font-variant-numeric: tabular-nums; }
  .file { display: grid; min-width: 0; }
  .file span, .path { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .name { font-weight: 600; overflow-wrap: anywhere; }
  .row-actions { display: flex; gap: 8px; align-items: center; }
  .system { padding: 0 4px; }
  .more { margin-top: 16px; }

  dialog { width: min(480px, calc(100vw - 32px)); padding: 22px; color: var(--text); background: var(--surface); border: 1px solid var(--control-line); border-radius: 8px; }
  dialog::backdrop { background: rgb(0 0 0 / 0.5); }
  dialog p { margin-top: 10px; }
  .full-path { overflow-wrap: anywhere; }
  dialog .actions { margin-top: 20px; justify-content: flex-end; }

  @media (max-width: 720px) {
    header, main { padding-inline: 16px; }
    .place, .folder { width: 100%; }
    .folder .place { padding-right: 60px; }
    .remove { width: 44px; }
    button, select, input[type="search"] { min-height: 44px; }
    li { grid-template-columns: 90px minmax(0, 1fr); gap: 8px 14px; }
    .date { display: none; }
    .row-actions { grid-column: 2; }
  }
</style>
