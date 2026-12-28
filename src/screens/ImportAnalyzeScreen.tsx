import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import {
  FolderSearch,
  FolderOpen,
  FileArchive,
  Loader2,
  CheckCircle2,
  AlertCircle,
  ArrowRight,
  X,
} from "lucide-react";
import {
  useWorkspaceStore,
  ScanSummary,
} from "../store/useWorkspaceStore";

function formatBytes(bytes: number): string {
  if (bytes === 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.floor(Math.log(bytes) / Math.log(1024));
  return `${(bytes / Math.pow(1024, i)).toFixed(2)} ${units[i]}`;
}

function baseName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

export function ImportAnalyzeScreen() {
  const {
    scanSummary,
    setScanSummary,
    isScanning,
    setIsScanning,
    setActiveNav,
  } = useWorkspaceStore();

  const [selectedPaths, setSelectedPaths] = useState<string[]>(
    scanSummary?.sourcePaths?.length
      ? scanSummary.sourcePaths
      : scanSummary?.sourcePath
      ? [scanSummary.sourcePath]
      : []
  );
  const [error, setError] = useState<string | null>(null);

  const isZipSelection =
    selectedPaths.length > 0 &&
    selectedPaths.every((p) => p.toLowerCase().endsWith(".zip"));

  async function handlePickFolder() {
    setError(null);
    const chosen = await open({
      directory: true,
      multiple: false,
      title: "Select extracted Google Photos Takeout folder",
    });

    if (typeof chosen === "string") {
      setSelectedPaths([chosen]);
    }
  }

  async function handlePickZips() {
    setError(null);
    const chosen = await open({
      directory: false,
      multiple: true,
      title: "Select one or more Google Takeout .zip archives",
      filters: [{ name: "ZIP Archives", extensions: ["zip"] }],
    });

    if (Array.isArray(chosen) && chosen.length > 0) {
      setSelectedPaths((prev) => {
        const existingZips = prev.filter((p) =>
          p.toLowerCase().endsWith(".zip")
        );
        const merged = Array.from(new Set([...existingZips, ...chosen]));
        return merged;
      });
    } else if (typeof chosen === "string") {
      setSelectedPaths((prev) => {
        const existingZips = prev.filter((p) =>
          p.toLowerCase().endsWith(".zip")
        );
        return Array.from(new Set([...existingZips, chosen]));
      });
    }
  }

  function removePath(target: string) {
    setSelectedPaths((prev) => prev.filter((p) => p !== target));
  }

  async function handleAnalyze() {
    if (selectedPaths.length === 0) return;
    setError(null);
    setIsScanning(true);

    try {
      const result = await invoke<ScanSummary>("scan_takeout", {
        paths: selectedPaths,
      });
      setScanSummary(result);
    } catch (err) {
      setError(typeof err === "string" ? err : "Failed to scan archive.");
    } finally {
      setIsScanning(false);
    }
  }

  const displayLabel =
    selectedPaths.length === 0
      ? "No folder or ZIP archives selected yet..."
      : selectedPaths.length === 1
      ? selectedPaths[0]
      : `${selectedPaths.length} ZIP archives queued for cross-ZIP matching`;

  return (
    <div className="w-full flex-1 flex flex-col justify-between gap-6">
      <div className="space-y-6">
        <div>
          <h1 className="text-xl font-semibold tracking-tight">
            Import & Analyze
          </h1>
          <p className="text-sm text-[var(--text-secondary)] mt-1">
            Select an extracted Takeout folder or pick multiple{" "}
            <code>takeout-*.zip</code> archives directly—no manual unzipping
            required. Your sources remain strictly read-only.
          </p>
        </div>

        {/* Source Picker Card */}
        <div className="liquid-glass rounded-2xl p-5 space-y-4">
          <div className="flex flex-wrap items-center gap-2.5">
            <div className="flex-1 min-w-[220px] matte-surface rounded-xl px-3.5 py-2.5 text-sm truncate text-[var(--text-secondary)]">
              {displayLabel}
            </div>
            <button
              onClick={handlePickFolder}
              disabled={isScanning}
              className="px-3.5 py-2.5 rounded-xl text-sm font-medium matte-surface hover:bg-[var(--surface-glass-hover)] transition-colors flex items-center gap-2 cursor-pointer disabled:opacity-50"
            >
              <FolderOpen className="w-4 h-4" />
              <span>Select folder</span>
            </button>
            <button
              onClick={handlePickZips}
              disabled={isScanning}
              className="px-3.5 py-2.5 rounded-xl text-sm font-medium matte-surface hover:bg-[var(--surface-glass-hover)] transition-colors flex items-center gap-2 cursor-pointer disabled:opacity-50"
            >
              <FileArchive className="w-4 h-4" />
              <span>Select ZIPs</span>
            </button>
          </div>

          {/* Selected ZIP pills */}
          {isZipSelection && (
            <div className="space-y-2">
              <div className="flex items-center justify-between text-xs text-[var(--text-muted)]">
                <span>
                  Direct multi-ZIP mode — photos in one ZIP automatically match
                  JSON sidecars in another.
                </span>
                <button
                  onClick={() => setSelectedPaths([])}
                  disabled={isScanning}
                  className="hover:text-[var(--text-primary)] cursor-pointer disabled:opacity-50"
                >
                  Clear all
                </button>
              </div>
              <div className="flex flex-wrap gap-2 max-h-28 overflow-y-auto">
                {selectedPaths.map((zipPath) => (
                  <span
                    key={zipPath}
                    title={zipPath}
                    className="matte-surface inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs font-mono text-[var(--text-secondary)]"
                  >
                    <FileArchive className="w-3.5 h-3.5 text-[var(--accent)] shrink-0" />
                    <span className="max-w-[220px] truncate">
                      {baseName(zipPath)}
                    </span>
                    {!isScanning && (
                      <button
                        onClick={() => removePath(zipPath)}
                        aria-label={`Remove ${baseName(zipPath)}`}
                        className="text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
                      >
                        <X className="w-3 h-3" />
                      </button>
                    )}
                  </span>
                ))}
              </div>
            </div>
          )}

          <div className="flex items-center justify-between gap-4">
            <span className="text-xs text-[var(--text-muted)]">
              {isZipSelection
                ? "Click Select ZIPs again to add more parts before scanning."
                : "Point to an extracted Takeout folder, or drop straight into your takeout-*.zip files."}
            </span>

            <button
              onClick={handleAnalyze}
              disabled={selectedPaths.length === 0 || isScanning}
              className="px-4 py-2 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] hover:opacity-90 transition-opacity flex items-center gap-2 cursor-pointer disabled:opacity-40 shrink-0"
            >
              {isScanning ? (
                <>
                  <Loader2 className="w-4 h-4 animate-spin" />
                  Scanning...
                </>
              ) : (
                <>
                  <FolderSearch className="w-4 h-4" />
                  Analyze archive
                </>
              )}
            </button>
          </div>

          {error && (
            <div className="flex items-center gap-2 text-xs text-red-400 pt-1">
              <AlertCircle className="w-4 h-4 shrink-0" />
              <span>{error}</span>
            </div>
          )}
        </div>

        {/* Real Scan Results */}
        {scanSummary && (
          <div className="space-y-4">
            <div className="flex items-center justify-between gap-3">
              <div className="flex items-center gap-2 text-sm font-medium">
                <CheckCircle2 className="w-4 h-4 text-[var(--accent)]" />
                <span>Analysis complete</span>
              </div>
              {scanSummary.isZipArchive && (
                <span className="matte-surface px-2.5 py-1 rounded-full text-xs text-[var(--text-secondary)]">
                  Multi-ZIP virtual index ({scanSummary.sourcePaths.length}{" "}
                  {scanSummary.sourcePaths.length === 1 ? "file" : "files"})
                </span>
              )}
            </div>

            <div className="grid grid-cols-3 gap-3">
              {[
                {
                  label: "Photos found",
                  value: scanSummary.photosFound.toLocaleString(),
                },
                {
                  label: "Videos found",
                  value: scanSummary.videosFound.toLocaleString(),
                },
                {
                  label: "Archive size",
                  value: formatBytes(scanSummary.totalBytes),
                },
                {
                  label: "JSON sidecars",
                  value: scanSummary.jsonSidecars.toLocaleString(),
                },
                {
                  label: "Albums detected",
                  value: scanSummary.albumsFound.toLocaleString(),
                },
                {
                  label: "Ignored / non-media",
                  value: scanSummary.ignoredFiles.toLocaleString(),
                },
              ].map((stat) => (
                <div key={stat.label} className="matte-surface rounded-xl p-4">
                  <div className="text-xs text-[var(--text-muted)]">
                    {stat.label}
                  </div>
                  <div className="text-lg font-semibold mt-1">{stat.value}</div>
                </div>
              ))}
            </div>

            {(scanSummary.wrongExtensionsFound > 0 ||
              scanSummary.corruptedFilesFound > 0 ||
              scanSummary.suspiciousDatesFound > 0) && (
              <div className="matte-surface rounded-xl px-4 py-3 text-xs text-[var(--text-secondary)] flex flex-wrap items-center gap-x-5 gap-y-1">
                <span className="font-semibold text-[var(--text-primary)]">
                  Health audit findings:
                </span>
                {scanSummary.wrongExtensionsFound > 0 && (
                  <span>
                    {scanSummary.wrongExtensionsFound.toLocaleString()} wrong
                    extensions
                  </span>
                )}
                {scanSummary.corruptedFilesFound > 0 && (
                  <span>
                    {scanSummary.corruptedFilesFound.toLocaleString()} corrupted
                    / 0-byte files
                  </span>
                )}
                {scanSummary.suspiciousDatesFound > 0 && (
                  <span>
                    {scanSummary.suspiciousDatesFound.toLocaleString()}{" "}
                    suspicious timestamps
                  </span>
                )}
              </div>
            )}
          </div>
        )}
      </div>

      {/* Unified Next-Step Footer */}
      <div className="flex items-center justify-between gap-4 pt-4 border-t border-[var(--border-hairline)]">
        <span className="text-xs text-[var(--text-muted)]">
          {scanSummary
            ? "Archive scanned. Continue to Overview to inspect findings before setting rules."
            : "Select and analyze a Takeout folder or ZIP archives to continue."}
        </span>
        <button
          onClick={() => setActiveNav("overview")}
          disabled={!scanSummary || isScanning}
          className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] hover:opacity-90 flex items-center gap-2 cursor-pointer disabled:opacity-40 shrink-0"
        >
          <span>Continue to Overview</span>
          <ArrowRight className="w-4 h-4" />
        </button>
      </div>
    </div>
  );
}