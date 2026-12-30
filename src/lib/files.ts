export type Drive = { path: string; total: number; free: number };
export type Progress = { files: number; bytes: number; unreadable: number };
export type FoundFile = {
  path: string;
  size: number;
  modified: number | null;
  protected: boolean;
};
export type ScanResult = {
  files: FoundFile[];
  truncated: boolean;
  cancelled: boolean;
  totals: Progress;
  cloud_only: number;
  elapsed_ms: number;
};

const EXTENSIONS: Record<string, string[]> = {
  Video: ["mp4", "mkv", "avi", "mov", "webm", "wmv", "flv", "m4v", "ts"],
  Gambar: ["jpg", "jpeg", "png", "gif", "webp", "psd", "raw", "cr2", "nef", "tif", "tiff", "heic", "bmp"],
  Audio: ["mp3", "wav", "flac", "m4a", "aac", "ogg", "wma"],
  Dokumen: ["pdf", "doc", "docx", "ppt", "pptx", "xls", "xlsx", "csv", "txt", "epub"],
  Arsip: ["zip", "rar", "7z", "tar", "gz", "xz", "zst", "bz2"],
  "Installer dan image": ["exe", "msi", "iso", "img", "msix", "appx", "vhd", "vhdx", "vmdk", "vdi", "apk"],
};
const OTHER = "Lainnya";
export const TYPES = [...Object.keys(EXTENSIONS), OTHER];

export function typeOf(path: string): string {
  const name = nameOf(path);
  const ext = name.includes(".") ? name.split(".").pop()!.toLowerCase() : "";
  return Object.keys(EXTENSIONS).find((t) => EXTENSIONS[t].includes(ext)) ?? OTHER;
}

export const nameOf = (path: string) => path.slice(path.lastIndexOf("\\") + 1);
export const folderOf = (path: string) => path.slice(0, path.lastIndexOf("\\") + 1);

const decimal = new Intl.NumberFormat("id-ID", { maximumFractionDigits: 1 });
const integer = new Intl.NumberFormat("id-ID");
const day = new Intl.DateTimeFormat("id-ID", { dateStyle: "medium" });

export const MB = 1024 ** 2;
export function formatSize(bytes: number): string {
  if (bytes >= 1024 ** 4) return `${decimal.format(bytes / 1024 ** 4)} TB`;
  if (bytes >= 1024 ** 3) return `${decimal.format(bytes / 1024 ** 3)} GB`;
  return `${decimal.format(bytes / MB)} MB`;
}
export const formatCount = (n: number) => integer.format(n);
export const formatDate = (ms: number | null) => (ms === null ? "" : day.format(ms));
