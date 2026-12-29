import { normalizePathForCompare } from "../store/useWorkspaceStore";

const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";

export const isWindows = /Windows/i.test(ua);
export const isMac = /Macintosh|Mac OS X/i.test(ua);

export const openFolderLabel = isMac
  ? "Open in Finder"
  : isWindows
  ? "Open in Explorer"
  : "Open folder";

export const hardlinkDesc = isMac
  ? "Export once to timeline & APFS-hardlink into Albums/<Name>."
  : isWindows
  ? "Export once to timeline & NTFS-hardlink into Albums/<Name>."
  : "Export once to timeline & hardlink into Albums/<Name>.";

export const SOURCE_MODE_LABELS: Record<string, string> = {
  folder: "Folder",
  multi_folder: "Multi-Folder",
  zip: "ZIP archive",
  multi_zip: "Multi-ZIP",
  tgz: "TGZ archive",
  multi_tgz: "Multi-TGZ",
  mixed: "Mixed sources",
};

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(
    units.length - 1,
    Math.floor(Math.log(bytes) / Math.log(1024))
  );
  return `${(bytes / Math.pow(1024, i)).toFixed(i === 0 ? 0 : 2)} ${units[i]}`;
}

export function formatEta(seconds: number): string {
  if (seconds <= 0) return "< 1s";
  const hrs = Math.floor(seconds / 3600);
  const mins = Math.floor((seconds % 3600) / 60);
  const secs = seconds % 60;
  if (hrs > 0) return `${hrs}h ${mins}m`;
  if (mins > 0) return `${mins}m ${secs}s`;
  return `${secs}s`;
}

export function formatElapsed(seconds: number): string {
  const mins = Math.floor(seconds / 60);
  const secs = seconds % 60;
  if (mins > 0) return `${mins}m ${secs}s`;
  return `${secs}s`;
}

export function isArchivePath(p: string): boolean {
  const lower = p.toLowerCase();
  return (
    lower.endsWith(".zip") ||
    lower.endsWith(".tgz") ||
    lower.endsWith(".tar.gz")
  );
}

export function basename(p: string): string {
  const parts = p.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] || p;
}

export function getParentDir(normalizedPath: string): string {
  const idx = normalizedPath.lastIndexOf("/");
  if (idx <= 0) return "";
  if (idx === 2 && /^[a-z]:\//i.test(normalizedPath)) {
    return normalizedPath.slice(0, 3);
  }
  return normalizedPath.slice(0, idx);
}

export function hasSourceFileInDestination(
  sourcePaths: string[],
  outputPath: string
): boolean {
  if (!outputPath.trim()) return false;
  const normDest = normalizePathForCompare(outputPath);
  if (!normDest) return false;
  const destPrefix = normDest.endsWith("/") ? normDest : `${normDest}/`;

  for (const src of sourcePaths) {
    if (!isArchivePath(src)) continue;
    const normSrc = normalizePathForCompare(src);
    const parent = getParentDir(normSrc);
    if (parent === normDest || normSrc.startsWith(destPrefix)) {
      return true;
    }
  }
  return false;
}

export function truncateMiddle(text: string, maxLength = 56): string {
  if (text.length <= maxLength) return text;
  const half = Math.floor((maxLength - 1) / 2);
  const start = text.slice(0, half);
  const end = text.slice(text.length - (maxLength - 1 - half));
  return `${start}…${end}`;
}