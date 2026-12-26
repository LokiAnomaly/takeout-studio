import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import {
  FolderSearch,
  Loader2,
  CheckCircle2,
  AlertCircle,
  ArrowRight,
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

export function ImportAnalyzeScreen() {
  const {
    scanSummary,
    setScanSummary,
    isScanning,
    setIsScanning,
    setActiveNav,
  } = useWorkspaceStore();

  const [selectedPath, setSelectedPath] = useState<string>(
    scanSummary?.sourcePath ?? ""
  );
  const [error, setError] = useState<string | null>(null);

  async function handlePickFolder() {
    setError(null);
    const chosen = await open({
      directory: true,
      multiple: false,
      title: "Select extracted Google Photos Takeout folder",
    });

    if (typeof chosen === "string") {
      setSelectedPath(chosen);
    }
  }

  async function handleAnalyze() {
    if (!selectedPath) return;
    setError(null);
    setIsScanning(true);

    try {
      const result = await invoke<ScanSummary>("scan_takeout", {
        path: selectedPath,
      });
      setScanSummary(result);
    } catch (err) {
      setError(typeof err === "string" ? err : "Failed to scan folder.");
    } finally {
      setIsScanning(false);
    }
  }

  return (
    <div className="w-full flex-1 flex flex-col justify-between gap-6">
      <div className="space-y-6">
        <div>
          <h1 className="text-xl font-semibold tracking-tight">
            Import & Analyze
          </h1>
          <p className="text-sm text-[var(--text-secondary)] mt-1">
            Choose your extracted Google Photos Takeout folder. Your source
            folder is strictly read-only and will never be modified.
          </p>
        </div>

        {/* Folder Picker Card */}
        <div className="liquid-glass rounded-2xl p-5 space-y-4">
          <div className="flex items-center gap-3">
            <div className="flex-1 matte-surface rounded-xl px-3.5 py-2.5 text-sm truncate text-[var(--text-secondary)]">
              {selectedPath || "No folder selected yet..."}
            </div>
            <button
              onClick={handlePickFolder}
              disabled={isScanning}
              className="px-4 py-2.5 rounded-xl text-sm font-medium matte-surface hover:bg-[var(--surface-glass-hover)] transition-colors cursor-pointer disabled:opacity-50"
            >
              Browse
            </button>
          </div>

          <div className="flex items-center justify-between gap-4">
            <span className="text-xs text-[var(--text-muted)]">
              Point to either the root <code>Takeout</code> folder or{" "}
              <code>Google Photos</code> inside it.
            </span>

            <button
              onClick={handleAnalyze}
              disabled={!selectedPath || isScanning}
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
            <div className="flex items-center gap-2 text-sm font-medium">
              <CheckCircle2 className="w-4 h-4 text-[var(--accent)]" />
              <span>Analysis complete</span>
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
          </div>
        )}
      </div>

      {/* Unified Next-Step Footer */}
      <div className="flex items-center justify-between gap-4 pt-4 border-t border-[var(--border-hairline)]">
        <span className="text-xs text-[var(--text-muted)]">
          {scanSummary
            ? "Archive scanned. Continue to Overview to inspect findings before setting rules."
            : "Select and analyze a Takeout folder to continue to Overview."}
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