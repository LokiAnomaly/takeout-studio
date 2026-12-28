import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import {
  FolderPlus,
  FileArchive,
  FolderOpen,
  X,
  Search,
  Loader2,
  CheckCircle2,
  AlertTriangle,
  ArrowRight,
  Trash2,
} from "lucide-react";
import { useWorkspaceStore, ScanSummary } from "../store/useWorkspaceStore";

function formatBytes(bytes: number): string {
  if (bytes === 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.floor(Math.log(bytes) / Math.log(1024));
  return `${(bytes / Math.pow(1024, i)).toFixed(2)} ${units[i]}`;
}

function isArchivePath(p: string): boolean {
  const lower = p.toLowerCase();
  return (
    lower.endsWith(".zip") ||
    lower.endsWith(".tgz") ||
    lower.endsWith(".tar.gz")
  );
}

function basename(p: string): string {
  const parts = p.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] || p;
}

export function ImportAnalyzeScreen() {
  const {
    scanSummary,
    setScanSummary,
    setProcessReport,
    updateDecisions,
    setActiveNav,
  } = useWorkspaceStore();

  const [selectedPaths, setSelectedPaths] = useState<string[]>(
    scanSummary?.sourcePaths ?? []
  );
  const [isScanning, setIsScanning] = useState(false);
  const [error, setError] = useState<string | null>(null);

  function addUniquePaths(incoming: string[]) {
    setError(null);
    setSelectedPaths((prev) => {
      const existing = new Set(prev.map((p) => p.toLowerCase()));
      const next = [...prev];
      for (const item of incoming) {
        if (!existing.has(item.toLowerCase())) {
          existing.add(item.toLowerCase());
          next.push(item);
        }
      }
      return next;
    });
  }

  async function handleAddFolders() {
    const chosen = await open({
      directory: true,
      multiple: true,
      title: "Select one or more extracted Takeout folders",
    });
    if (!chosen) return;
    addUniquePaths(Array.isArray(chosen) ? chosen : [chosen]);
  }

  async function handleAddArchives() {
    const chosen = await open({
      directory: false,
      multiple: true,
      title: "Select Google Takeout .zip or .tgz/.tar.gz archives",
      filters: [
        {
          name: "Takeout Archives",
          extensions: ["zip", "tgz", "gz"],
        },
      ],
    });
    if (!chosen) return;
    const list = Array.isArray(chosen) ? chosen : [chosen];
    const valid = list.filter(isArchivePath);
    if (valid.length === 0) {
      setError("Only .zip, .tgz, and .tar.gz archives are supported.");
      return;
    }
    addUniquePaths(valid);
  }

  function handleRemovePath(target: string) {
    setSelectedPaths((prev) => prev.filter((p) => p !== target));
  }

  function handleClearAll() {
    setSelectedPaths([]);
    setError(null);
  }

  async function handleAnalyze() {
    if (selectedPaths.length === 0 || isScanning) return;
    setError(null);
    setIsScanning(true);

    try {
      const summary = await invoke<ScanSummary>("scan_takeout", {
        paths: selectedPaths,
      });
      setScanSummary(summary);
      setProcessReport(null);
      updateDecisions({ approved: false });
    } catch (err) {
      setError(typeof err === "string" ? err : "Archive scan failed.");
    } finally {
      setIsScanning(false);
    }
  }

  return (
    <div className="w-full flex-1 flex flex-col justify-between gap-6">
      <div className="space-y-5">
        <div>
          <h1 className="text-xl font-semibold tracking-tight">
            Import & Analyze
          </h1>
          <p className="text-sm text-[var(--text-secondary)] mt-1">
            Add one or more extracted Takeout folders, <code>.zip</code> parts,
            or <code>.tgz</code> / <code>.tar.gz</code> archives. Sidecars match
            automatically across parts, and sources stay strictly read-only.
          </p>
        </div>

        {/* Source Picker Card */}
        <div className="liquid-glass rounded-2xl p-5 space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h2 className="text-sm font-semibold">Takeout sources</h2>
              <p className="text-xs text-[var(--text-muted)] mt-0.5">
                Combine multiple folders (e.g. <code>Takeout</code>,{" "}
                <code>Takeout 2</code>) or multi-part archives in one scan.
              </p>
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <button
                onClick={handleAddFolders}
                disabled={isScanning}
                className="px-3.5 py-2 rounded-xl text-xs font-medium matte-surface hover:bg-[var(--surface-glass-hover)] flex items-center gap-2 cursor-pointer disabled:opacity-50"
              >
                <FolderPlus className="w-4 h-4" />
                <span>Add folder(s)</span>
              </button>

              <button
                onClick={handleAddArchives}
                disabled={isScanning}
                className="px-3.5 py-2 rounded-xl text-xs font-medium matte-surface hover:bg-[var(--surface-glass-hover)] flex items-center gap-2 cursor-pointer disabled:opacity-50"
              >
                <FileArchive className="w-4 h-4" />
                <span>Add .zip / .tgz</span>
              </button>

              {selectedPaths.length > 0 && (
                <button
                  onClick={handleClearAll}
                  disabled={isScanning}
                  className="px-3 py-2 rounded-xl text-xs font-medium text-[var(--text-muted)] hover:text-red-400 flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  <span>Clear</span>
                </button>
              )}
            </div>
          </div>

          {selectedPaths.length === 0 ? (
            <div className="matte-surface rounded-xl p-6 text-center space-y-2 border border-dashed border-[var(--border-hairline)]">
              <FolderOpen className="w-5 h-5 mx-auto text-[var(--text-muted)]" />
              <div className="text-xs font-medium text-[var(--text-secondary)]">
                No folders or archives added yet
              </div>
              <div className="text-xs text-[var(--text-muted)]">
                Use the buttons above to add extracted Takeout folders or
                multi-part <code>.zip</code> / <code>.tgz</code> files.
              </div>
            </div>
          ) : (
            <div className="space-y-2 max-h-56 overflow-y-auto pr-1">
              {selectedPaths.map((p) => {
                const archive = isArchivePath(p);
                return (
                  <div
                    key={p}
                    className="matte-surface rounded-xl px-3.5 py-2.5 flex items-center justify-between gap-3"
                  >
                    <div className="flex items-center gap-2.5 min-w-0">
                      {archive ? (
                        <FileArchive className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
                      ) : (
                        <FolderOpen className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
                      )}
                      <div className="min-w-0">
                        <div className="text-xs font-semibold truncate">
                          {basename(p)}
                        </div>
                        <div
                          className="text-[11px] font-mono text-[var(--text-muted)] truncate"
                          title={p}
                        >
                          {p}
                        </div>
                      </div>
                    </div>

                    <button
                      onClick={() => handleRemovePath(p)}
                      disabled={isScanning}
                      className="p-1 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-glass-hover)] cursor-pointer disabled:opacity-40 shrink-0"
                      title="Remove source"
                    >
                      <X className="w-3.5 h-3.5" />
                    </button>
                  </div>
                );
              })}
            </div>
          )}

          {error && (
            <div className="text-xs text-red-400 flex items-center gap-2">
              <AlertTriangle className="w-4 h-4 shrink-0" />
              <span>{error}</span>
            </div>
          )}

          <div className="flex items-center justify-between gap-4 pt-1">
            <span className="text-xs text-[var(--text-muted)]">
              {selectedPaths.length > 0
                ? `${selectedPaths.length} source${
                    selectedPaths.length === 1 ? "" : "s"
                  } queued for read-only analysis`
                : "Your original files are never modified."}
            </span>

            <button
              onClick={handleAnalyze}
              disabled={selectedPaths.length === 0 || isScanning}
              className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] hover:opacity-90 flex items-center gap-2 cursor-pointer disabled:opacity-40 shrink-0"
            >
              {isScanning ? (
                <>
                  <Loader2 className="w-4 h-4 animate-spin" />
                  <span>Analyzing...</span>
                </>
              ) : (
                <>
                  <Search className="w-4 h-4" />
                  <span>Analyze archive</span>
                </>
              )}
            </button>
          </div>
        </div>

        {/* Scan Result Preview */}
        {scanSummary && !isScanning && (
          <div className="liquid-glass rounded-2xl p-5 space-y-4">
            <div className="flex items-center justify-between gap-4">
              <div className="flex items-center gap-2 text-sm font-semibold">
                <CheckCircle2 className="w-4 h-4 text-[var(--accent)]" />
                <span>Analysis complete</span>
              </div>
              <span className="text-xs font-mono text-[var(--text-muted)] truncate max-w-md">
                {scanSummary.sourcePath}
              </span>
            </div>

            <div className="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-6 gap-2.5">
              {[
                {
                  label: "Photos",
                  value: scanSummary.photosFound.toLocaleString(),
                },
                {
                  label: "Videos",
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
                  label: "Albums",
                  value: scanSummary.albumsFound.toLocaleString(),
                },
                {
                  label: "Ignored",
                  value: scanSummary.ignoredFiles.toLocaleString(),
                },
              ].map((stat) => (
                <div
                  key={stat.label}
                  className="matte-surface rounded-xl px-3.5 py-2.5"
                >
                  <div className="text-[11px] text-[var(--text-muted)]">
                    {stat.label}
                  </div>
                  <div className="text-sm font-semibold tabular-nums mt-0.5">
                    {stat.value}
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}
      </div>

      {/* Footer */}
      <div className="flex items-center justify-between gap-4 pt-4 border-t border-[var(--border-hairline)]">
        <span className="text-xs text-[var(--text-muted)]">
          {scanSummary
            ? "Scan complete. Review your summary in Overview or jump straight to Review."
            : "Add your Google Takeout sources and click Analyze archive to begin."}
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