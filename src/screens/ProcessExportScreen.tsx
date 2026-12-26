import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  FolderOutput,
  HardDrive,
  Play,
  CheckCircle2,
  AlertTriangle,
  Loader2,
  ShieldCheck,
  ArrowRight,
} from "lucide-react";
import {
  useWorkspaceStore,
  ProcessReport,
} from "../store/useWorkspaceStore";

interface PreflightInfo {
  availableBytes: number;
  exiftoolAvailable: boolean;
}

interface ProcessProgress {
  current: number;
  total: number;
  currentFile: string;
  stage: string;
}

function formatBytes(bytes: number): string {
  if (bytes === 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.floor(Math.log(bytes) / Math.log(1024));
  return `${(bytes / Math.pow(1024, i)).toFixed(2)} ${units[i]}`;
}

export function ProcessExportScreen() {
  const {
    scanSummary,
    decisions,
    outputPath,
    setOutputPath,
    isProcessing,
    setIsProcessing,
    processReport,
    setProcessReport,
    setActiveNav,
  } = useWorkspaceStore();

  const [preflight, setPreflight] = useState<PreflightInfo | null>(null);
  const [progress, setProgress] = useState<ProcessProgress | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const unlistenPromise = listen<ProcessProgress>("process-progress", (e) => {
      setProgress(e.payload);
    });
    return () => {
      unlistenPromise.then((fn) => fn());
    };
  }, []);

  useEffect(() => {
    if (!outputPath) {
      setPreflight(null);
      return;
    }
    invoke<PreflightInfo>("check_preflight", { outputPath })
      .then(setPreflight)
      .catch(() => setPreflight(null));
  }, [outputPath]);

  if (!scanSummary || !decisions.approved) {
    return (
      <div className="m-auto max-w-md text-center space-y-4">
        <div className="w-12 h-12 rounded-2xl liquid-glass mx-auto flex items-center justify-center">
          <ShieldCheck className="w-5 h-5 text-[var(--text-primary)]" />
        </div>
        <h1 className="text-xl font-semibold tracking-tight">
          Review required before processing
        </h1>
        <p className="text-sm text-[var(--text-secondary)]">
          Complete your archive scan and approve your resolution rules in Stage
          3 before exporting files.
        </p>
        <button
          onClick={() => setActiveNav(scanSummary ? "review" : "import")}
          className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] cursor-pointer"
        >
          {scanSummary ? "Go to Review" : "Go to Import & Analyze"}
        </button>
      </div>
    );
  }

  const hasEnoughSpace =
    preflight !== null && preflight.availableBytes >= scanSummary.totalBytes;

  const canStart = Boolean(outputPath) && hasEnoughSpace && !isProcessing;

  async function handlePickOutput() {
    setError(null);
    const chosen = await open({
      directory: true,
      multiple: false,
      title: "Select destination folder for exported library",
    });
    if (typeof chosen === "string") {
      setOutputPath(chosen);
      setProcessReport(null);
    }
  }

  async function handleStartExport() {
    if (!scanSummary || !canStart) return;
    setError(null);
    setProgress(null);
    setProcessReport(null);
    setIsProcessing(true);

    try {
      const report = await invoke<ProcessReport>("start_export", {
        sourcePath: scanSummary.sourcePath,
        outputPath,
        decisions: {
          missingDateRule: decisions.missingDateRule,
          duplicateRule: decisions.duplicateRule,
          ambiguousRule: decisions.ambiguousRule,
        },
      });
      setProcessReport(report);
    } catch (err) {
      setError(typeof err === "string" ? err : "Export failed.");
    } finally {
      setIsProcessing(false);
    }
  }

  const pct =
    progress && progress.total > 0
      ? Math.round((progress.current / progress.total) * 100)
      : 0;

  const footerHint = isProcessing
    ? "Export in progress. Please keep the app open until finished."
    : processReport
    ? "Export complete. Open Reports to inspect the full verification summary."
    : !outputPath
    ? "Select a destination folder above to run disk-space and engine checks."
    : !hasEnoughSpace
    ? "Not enough free disk space on the selected drive."
    : "Pre-flight checks passed. Ready to export your library.";

  return (
    <div className="w-full flex-1 flex flex-col justify-between gap-6">
      <div className="space-y-6">
        <div>
          <h1 className="text-xl font-semibold tracking-tight">
            Process & Export
          </h1>
          <p className="text-sm text-[var(--text-secondary)] mt-1">
            Choose a destination folder, verify disk space, and export your
            restored library. Your original Takeout folder stays read-only.
          </p>
        </div>

        {/* Destination Picker */}
        <div className="liquid-glass rounded-2xl p-5 space-y-4">
          <div className="flex items-center gap-2 text-sm font-semibold">
            <FolderOutput className="w-4 h-4 text-[var(--text-secondary)]" />
            <span>Output destination</span>
          </div>

          <div className="flex items-center gap-3">
            <div className="flex-1 matte-surface rounded-xl px-3.5 py-2.5 text-sm truncate text-[var(--text-secondary)]">
              {outputPath || "No destination folder selected..."}
            </div>
            <button
              onClick={handlePickOutput}
              disabled={isProcessing}
              className="px-4 py-2.5 rounded-xl text-sm font-medium matte-surface hover:bg-[var(--surface-glass-hover)] cursor-pointer disabled:opacity-50"
            >
              Choose folder
            </button>
          </div>

          {/* Pre-flight Disk Space & ExifTool Check */}
          {preflight && (
            <div className="grid grid-cols-1 md:grid-cols-2 gap-3 pt-1">
              <div className="matte-surface rounded-xl p-3.5 flex items-center justify-between text-xs">
                <div className="flex items-center gap-2">
                  <HardDrive className="w-4 h-4 text-[var(--text-secondary)]" />
                  <div>
                    <div className="font-semibold">Destination disk space</div>
                    <div className="text-[var(--text-muted)]">
                      Required: {formatBytes(scanSummary.totalBytes)} ·
                      Available: {formatBytes(preflight.availableBytes)}
                    </div>
                  </div>
                </div>
                {hasEnoughSpace ? (
                  <CheckCircle2 className="w-4 h-4 text-[var(--accent)] shrink-0" />
                ) : (
                  <AlertTriangle className="w-4 h-4 text-red-400 shrink-0" />
                )}
              </div>

              <div className="matte-surface rounded-xl p-3.5 flex items-center justify-between text-xs">
                <div>
                  <div className="font-semibold">ExifTool metadata engine</div>
                  <div className="text-[var(--text-muted)]">
                    {preflight.exiftoolAvailable
                      ? "Detected — EXIF dates & GPS will be embedded"
                      : "Not found in PATH — files will copy without EXIF writes"}
                  </div>
                </div>
                {preflight.exiftoolAvailable ? (
                  <CheckCircle2 className="w-4 h-4 text-[var(--accent)] shrink-0" />
                ) : (
                  <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0" />
                )}
              </div>
            </div>
          )}

          {error && (
            <div className="text-xs text-red-400 flex items-center gap-2">
              <AlertTriangle className="w-4 h-4 shrink-0" />
              <span>{error}</span>
            </div>
          )}
        </div>

        {/* Live Progress (ONLY shown while actively processing) */}
        {isProcessing && progress && (
          <div className="liquid-glass rounded-2xl p-5 space-y-3">
            <div className="flex items-center justify-between text-xs">
              <span className="font-medium">{progress.stage}</span>
              <span className="text-[var(--text-secondary)]">
                {progress.current.toLocaleString()} /{" "}
                {progress.total.toLocaleString()} ({pct}%)
              </span>
            </div>
            <div className="w-full h-2 rounded-full bg-[var(--border-hairline)] overflow-hidden">
              <div
                className="h-full bg-[var(--accent)] transition-all duration-150"
                style={{ width: `${pct}%` }}
              />
            </div>
            <div className="text-xs font-mono text-[var(--text-muted)] truncate">
              {progress.currentFile}
            </div>
          </div>
        )}

        {/* Stage 5: Verify & Export Summary */}
        {processReport && !isProcessing && (
          <div className="liquid-glass rounded-2xl p-5 space-y-4">
            <div className="flex items-center gap-2 text-sm font-semibold">
              <CheckCircle2 className="w-4 h-4 text-[var(--accent)]" />
              <span>Export complete</span>
            </div>

            <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
              {[
                { label: "Files exported", value: processReport.exportedCount },
                {
                  label: "Metadata embedded",
                  value: processReport.metadataWritten,
                },
                { label: "Skipped", value: processReport.skippedCount },
                { label: "Errors", value: processReport.errors.length },
              ].map((s) => (
                <div key={s.label} className="matte-surface rounded-xl p-3.5">
                  <div className="text-xs text-[var(--text-muted)]">
                    {s.label}
                  </div>
                  <div className="text-lg font-semibold mt-1">
                    {s.value.toLocaleString()}
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}
      </div>

      {/* Unified Next-Step Footer */}
      <div className="flex items-center justify-between gap-4 pt-4 border-t border-[var(--border-hairline)]">
        <span className="text-xs text-[var(--text-muted)]">{footerHint}</span>

        {processReport && !isProcessing ? (
          <button
            onClick={() => setActiveNav("reports")}
            className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] hover:opacity-90 flex items-center gap-2 cursor-pointer shrink-0"
          >
            <span>Continue to Reports</span>
            <ArrowRight className="w-4 h-4" />
          </button>
        ) : (
          <button
            onClick={handleStartExport}
            disabled={!canStart}
            className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] flex items-center gap-2 cursor-pointer disabled:opacity-40 shrink-0"
          >
            {isProcessing ? (
              <>
                <Loader2 className="w-4 h-4 animate-spin" />
                Processing...
              </>
            ) : (
              <>
                <Play className="w-4 h-4" />
                Start processing
              </>
            )}
          </button>
        )}
      </div>
    </div>
  );
}