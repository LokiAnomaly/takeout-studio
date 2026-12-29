import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  FolderOutput,
  FolderTree,
  HardDrive,
  Play,
  Square,
  CheckCircle2,
  AlertTriangle,
  Loader2,
  ShieldCheck,
  ArrowRight,
  Gauge,
  Clock,
  History,
  RotateCcw,
} from "lucide-react";
import {
  useWorkspaceStore,
  ProcessReport,
  OutputMode,
  AlbumMode,
} from "../store/useWorkspaceStore";

const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
const hardlinkDesc = /Macintosh|Mac OS X/i.test(ua)
  ? "Export once to timeline & APFS-hardlink into Albums/<Name>."
  : /Windows/i.test(ua)
  ? "Export once to timeline & NTFS-hardlink into Albums/<Name>."
  : "Export once to timeline & hardlink into Albums/<Name>.";

interface CheckpointInfo {
  completedCount: number;
  configMatches: boolean;
  createdUnix: number;
}

interface PreflightInfo {
  availableBytes: number;
  exiftoolAvailable: boolean;
  checkpoint: CheckpointInfo | null;
  overlapError: string | null;
}

interface ProcessProgress {
  current: number;
  total: number;
  bytesProcessed: number;
  totalBytes: number;
  percent: number;
  currentFile: string;
  stage: string;
  filesPerSec: number;
  mbPerSec: number;
  etaSeconds: number | null;
}

function formatBytes(bytes: number): string {
  if (bytes === 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.floor(Math.log(bytes) / Math.log(1024));
  return `${(bytes / Math.pow(1024, i)).toFixed(2)} ${units[i]}`;
}

function formatEta(seconds: number): string {
  if (seconds <= 0) return "< 1s";
  const hrs = Math.floor(seconds / 3600);
  const mins = Math.floor((seconds % 3600) / 60);
  const secs = seconds % 60;
  if (hrs > 0) return `${hrs}h ${mins}m`;
  if (mins > 0) return `${mins}m ${secs}s`;
  return `${secs}s`;
}

export function ProcessExportScreen() {
  const {
    scanSummary,
    setScanSummary,
    decisions,
    updateDecisions,
    outputPath,
    setOutputPath,
    isProcessing,
    setIsProcessing,
    processReport,
    setProcessReport,
    setActiveNav,
  } = useWorkspaceStore();

  const [preflight, setPreflight] = useState<PreflightInfo | null>(null);
  const [resumeFromCheckpoint, setResumeFromCheckpoint] = useState(true);
  const [progress, setProgress] = useState<ProcessProgress | null>(null);
  const [isCancelling, setIsCancelling] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const decisionsPayload = {
    missingDateRule: decisions.missingDateRule,
    duplicateRule: decisions.duplicateRule,
    ambiguousRule: decisions.ambiguousRule,
    skipTrash: decisions.skipTrash,
    writeFavorites: decisions.writeFavorites,
    writePeopleTags: decisions.writePeopleTags,
    outputMode: decisions.outputMode,
    albumMode: decisions.albumMode,
    fixWrongExtensions: decisions.fixWrongExtensions,
    skipCorrupted: decisions.skipCorrupted,
    suspiciousDateRule: decisions.suspiciousDateRule,
    timezoneMode: decisions.timezoneMode,
  };

  const resolvedSources = scanSummary
    ? scanSummary.sourcePaths && scanSummary.sourcePaths.length > 0
      ? scanSummary.sourcePaths
      : [scanSummary.sourcePath]
    : [];

  useEffect(() => {
    const unlistenPromise = listen<ProcessProgress>("process-progress", (e) => {
      setProgress(e.payload);
    });
    return () => {
      unlistenPromise.then((fn) => fn());
    };
  }, []);

  useEffect(() => {
    if (!outputPath || isProcessing) {
      if (!outputPath) setPreflight(null);
      return;
    }
    invoke<PreflightInfo>("check_preflight", {
      sourcePaths: resolvedSources,
      outputPath,
      decisions: decisionsPayload,
    })
      .then((info) => {
        setPreflight(info);
        if (info.checkpoint) {
          setResumeFromCheckpoint(info.checkpoint.configMatches);
        }
      })
      .catch(() => setPreflight(null));
  }, [
    scanSummary,
    outputPath,
    isProcessing,
    processReport,
    decisions.outputMode,
    decisions.albumMode,
    decisions.timezoneMode,
    decisions.duplicateRule,
    decisions.missingDateRule,
    decisions.ambiguousRule,
    decisions.suspiciousDateRule,
    decisions.skipTrash,
    decisions.skipCorrupted,
    decisions.fixWrongExtensions,
    decisions.writeFavorites,
    decisions.writePeopleTags,
  ]);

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

  const activeCheckpoint = preflight?.checkpoint ?? null;
  const overlapError = preflight?.overlapError ?? null;
  const willResume = Boolean(activeCheckpoint && resumeFromCheckpoint && !overlapError);

  const hasEnoughSpace =
    preflight !== null &&
    (preflight.availableBytes >= scanSummary.totalBytes || willResume);

  const canStart =
    Boolean(outputPath) && hasEnoughSpace && !overlapError && !isProcessing;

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
    setIsCancelling(false);
    setIsProcessing(true);

    try {
      const report = await invoke<ProcessReport>("start_export", {
        sourcePaths: resolvedSources,
        outputPath,
        decisions: decisionsPayload,
        resume: willResume,
      });
      setProcessReport(report);
    } catch (err) {
      setError(typeof err === "string" ? err : "Export failed.");
    } finally {
      setIsProcessing(false);
      setIsCancelling(false);
    }
  }

  async function handleCancelExport() {
    if (!isProcessing || isCancelling) return;
    setIsCancelling(true);
    try {
      await invoke("cancel_export");
    } catch {
      // ignore
    }
  }

  function handleStartNewArchive() {
    setScanSummary(null);
    setProcessReport(null);
    setOutputPath("");
    setProgress(null);
    updateDecisions({ approved: false });
    setActiveNav("import");
  }

  const pct = progress
    ? Math.min(100, Math.max(0, Math.round(progress.percent)))
    : 0;

  const footerHint = isCancelling
    ? "Stopping ExifTool workers safely and saving checkpoint..."
    : isProcessing
    ? "Export in progress. Checkpoint is saved live so you can cancel and resume anytime."
    : processReport?.cancelled
    ? "Export paused. Checkpoint saved in destination folder — resume or start a new archive."
    : processReport
    ? "Export complete. Open Reports to inspect the full verification summary."
    : !outputPath
    ? "Select a destination folder above to run disk-space and engine checks."
    : overlapError
    ? overlapError
    : !hasEnoughSpace
    ? "Not enough free disk space on the selected drive."
    : willResume && activeCheckpoint
    ? `Ready to resume — ${activeCheckpoint.completedCount.toLocaleString()} previously exported file(s) will be skipped.`
    : "Pre-flight checks passed. Ready to export your library.";

  return (
    <div className="w-full flex-1 flex flex-col justify-between gap-6">
      <div className="space-y-5">
        <div>
          <h1 className="text-xl font-semibold tracking-tight">
            Process & Export
          </h1>
          <p className="text-sm text-[var(--text-secondary)] mt-1">
            Choose a destination folder and layout, verify disk space, and
            export your restored library. Your source archives stay read-only.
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

          {overlapError && (
            <div className="matte-surface rounded-xl p-3.5 border border-red-400/40 text-xs text-red-400 flex items-start gap-2.5">
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
              <span>{overlapError}</span>
            </div>
          )}

          {preflight && (
            <div className="grid grid-cols-1 md:grid-cols-2 gap-3 pt-1">
              <div className="matte-surface rounded-xl p-3.5 flex items-center justify-between text-xs">
                <div className="flex items-center gap-2">
                  <HardDrive className="w-4 h-4 text-[var(--text-secondary)]" />
                  <div>
                    <div className="font-semibold">Destination disk space</div>
                    <div className="text-[var(--text-muted)]">
                      Archive: {formatBytes(scanSummary.totalBytes)} ·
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
                      ? "Detected — parallel workers ready for EXIF, GPS & video tags"
                      : "Not found — files will copy without EXIF writes"}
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

          {/* Crash-Resume Checkpoint Banner */}
          {activeCheckpoint && !overlapError && !isProcessing && (
            <div className="matte-surface rounded-xl p-4 border border-[var(--accent)]/40 space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex items-center gap-2.5 min-w-0">
                  <History className="w-4 h-4 text-[var(--accent)] shrink-0" />
                  <div className="min-w-0">
                    <div className="text-xs font-semibold">
                      Interrupted export checkpoint found (
                      {activeCheckpoint.completedCount.toLocaleString()} verified{" "}
                      {activeCheckpoint.completedCount === 1 ? "file" : "files"}
                      )
                    </div>
                    <div className="text-xs text-[var(--text-muted)] mt-0.5">
                      {activeCheckpoint.configMatches
                        ? "Settings match the previous run. Resume to skip already-exported files."
                        : "Export layout, timezone, or rules changed since the previous run. Starting fresh is recommended."}
                    </div>
                  </div>
                </div>

                <div className="flex items-center gap-2 shrink-0">
                  <button
                    onClick={() => setResumeFromCheckpoint(true)}
                    className={`px-3 py-1.5 rounded-lg text-xs font-medium border cursor-pointer transition-colors ${
                      resumeFromCheckpoint
                        ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                        : "matte-surface hover:bg-[var(--surface-glass-hover)]"
                    }`}
                  >
                    Resume export
                  </button>
                  <button
                    onClick={() => setResumeFromCheckpoint(false)}
                    className={`px-3 py-1.5 rounded-lg text-xs font-medium border cursor-pointer transition-colors ${
                      !resumeFromCheckpoint
                        ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                        : "matte-surface hover:bg-[var(--surface-glass-hover)]"
                    }`}
                  >
                    Start fresh
                  </button>
                </div>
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

        {/* Output Library Organization */}
        <div className="liquid-glass rounded-2xl p-5 space-y-4">
          <div className="flex items-center gap-2 text-sm font-semibold">
            <FolderTree className="w-4 h-4 text-[var(--text-secondary)]" />
            <span>Output library organization</span>
          </div>

          <div className="space-y-3">
            <div>
              <div className="text-xs font-medium text-[var(--text-muted)] mb-2">
                Folder structure
              </div>
              <div className="grid grid-cols-1 md:grid-cols-3 gap-2.5">
                {(
                  [
                    {
                      id: "preserve",
                      title: "Preserve Takeout folders",
                      desc: "Keep the original Google Takeout folder structure intact.",
                    },
                    {
                      id: "year_month",
                      title: "Organize by YYYY/MM",
                      desc: "Sort chronologically into Year/Month folders + Unknown Date/.",
                    },
                    {
                      id: "flat",
                      title: "Flat export",
                      desc: "Place all media in one folder with safe collision renaming.",
                    },
                  ] as { id: OutputMode; title: string; desc: string }[]
                ).map((opt) => {
                  const active = decisions.outputMode === opt.id;
                  return (
                    <button
                      key={opt.id}
                      disabled={isProcessing}
                      onClick={() => updateDecisions({ outputMode: opt.id })}
                      className={`text-left p-3.5 rounded-xl border transition-colors cursor-pointer disabled:opacity-50 ${
                        active
                          ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                          : "matte-surface hover:bg-[var(--surface-glass-hover)]"
                      }`}
                    >
                      <div className="text-xs font-semibold">{opt.title}</div>
                      <div className="text-xs text-[var(--text-muted)] mt-1 leading-relaxed">
                        {opt.desc}
                      </div>
                    </button>
                  );
                })}
              </div>
            </div>

            <div>
              <div className="text-xs font-medium text-[var(--text-muted)] mb-2">
                Album handling
              </div>
              <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2.5">
                {(
                  [
                    {
                      id: "keep_separate",
                      title: "Keep albums separate",
                      desc: "Store album items in Albums/<Name> (or original folder).",
                    },
                    {
                      id: "hardlink",
                      title: "Link albums (0 extra space)",
                      desc: hardlinkDesc,
                    },
                    {
                      id: "merge",
                      title: "Merge into timeline",
                      desc: "Sort album photos into YYYY/MM or flat output with everything else.",
                    },
                    {
                      id: "skip_albums",
                      title: "Skip album folders",
                      desc: "Export only main timeline folders and omit album copies.",
                    },
                  ] as { id: AlbumMode; title: string; desc: string }[]
                ).map((opt) => {
                  const active = decisions.albumMode === opt.id;
                  return (
                    <button
                      key={opt.id}
                      disabled={isProcessing}
                      onClick={() => updateDecisions({ albumMode: opt.id })}
                      className={`text-left p-3.5 rounded-xl border transition-colors cursor-pointer disabled:opacity-50 ${
                        active
                          ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                          : "matte-surface hover:bg-[var(--surface-glass-hover)]"
                      }`}
                    >
                      <div className="text-xs font-semibold">{opt.title}</div>
                      <div className="text-xs text-[var(--text-muted)] mt-1 leading-relaxed">
                        {opt.desc}
                      </div>
                    </button>
                  );
                })}
              </div>
            </div>
          </div>
        </div>

        {/* Live Progress */}
        {isProcessing && progress && (
          <div className="liquid-glass rounded-2xl p-5 space-y-4">
            <div className="flex items-center justify-between gap-4">
              <div className="flex items-center gap-2 text-sm font-semibold">
                <Loader2 className="w-4 h-4 animate-spin text-[var(--accent)] shrink-0" />
                <span>
                  {isCancelling ? "Stopping workers..." : progress.stage}
                </span>
              </div>
              <span className="text-sm font-semibold tabular-nums">
                {pct}%
              </span>
            </div>

            <div className="w-full h-2.5 rounded-full bg-[var(--border-hairline)] overflow-hidden">
              <div
                className="h-full bg-[var(--accent)] transition-all duration-200"
                style={{ width: `${pct}%` }}
              />
            </div>

            <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5">
              <div className="matte-surface rounded-xl px-3.5 py-2.5">
                <div className="text-[11px] text-[var(--text-muted)]">
                  Files
                </div>
                <div className="text-xs font-semibold tabular-nums mt-0.5">
                  {progress.current.toLocaleString()}{" "}
                  <span className="text-[var(--text-muted)] font-normal">
                    / {progress.total.toLocaleString()}
                  </span>
                </div>
              </div>

              <div className="matte-surface rounded-xl px-3.5 py-2.5">
                <div className="text-[11px] text-[var(--text-muted)]">Data</div>
                <div className="text-xs font-semibold tabular-nums mt-0.5">
                  {progress.totalBytes > 0 ? (
                    <>
                      {formatBytes(progress.bytesProcessed)}{" "}
                      <span className="text-[var(--text-muted)] font-normal">
                        / {formatBytes(progress.totalBytes)}
                      </span>
                    </>
                  ) : (
                    "—"
                  )}
                </div>
              </div>

              <div className="matte-surface rounded-xl px-3.5 py-2.5">
                <div className="text-[11px] text-[var(--text-muted)] flex items-center gap-1">
                  <Gauge className="w-3 h-3" />
                  <span>Speed</span>
                </div>
                <div className="text-xs font-semibold tabular-nums mt-0.5">
                  {progress.mbPerSec > 0 ? (
                    <>
                      {progress.mbPerSec.toFixed(1)} MB/s{" "}
                      <span className="text-[var(--text-muted)] font-normal">
                        · {progress.filesPerSec.toFixed(1)}/s
                      </span>
                    </>
                  ) : (
                    "—"
                  )}
                </div>
              </div>

              <div className="matte-surface rounded-xl px-3.5 py-2.5">
                <div className="text-[11px] text-[var(--text-muted)] flex items-center gap-1">
                  <Clock className="w-3 h-3" />
                  <span>Remaining</span>
                </div>
                <div className="text-xs font-semibold tabular-nums mt-0.5">
                  {progress.etaSeconds !== null
                    ? formatEta(progress.etaSeconds)
                    : "Estimating..."}
                </div>
              </div>
            </div>

            <div className="flex items-center gap-2 text-xs text-[var(--text-muted)] pt-0.5">
              <span className="shrink-0">Current:</span>
              <span
                className="font-mono truncate text-[var(--text-secondary)]"
                title={progress.currentFile}
              >
                {progress.currentFile}
              </span>
            </div>
          </div>
        )}

        {/* Export Summary */}
        {processReport && !isProcessing && (
          <div className="liquid-glass rounded-2xl p-5 space-y-4">
            <div className="flex items-center gap-2 text-sm font-semibold">
              {processReport.cancelled ? (
                <>
                  <AlertTriangle className="w-4 h-4 text-amber-400" />
                  <span>Export paused (checkpoint saved)</span>
                </>
              ) : (
                <>
                  <CheckCircle2 className="w-4 h-4 text-[var(--accent)]" />
                  <span>Export complete</span>
                </>
              )}
            </div>

            <div className="grid grid-cols-2 sm:grid-cols-5 gap-3">
              {[
                { label: "Files exported", value: processReport.exportedCount },
                {
                  label: "Metadata embedded",
                  value: processReport.metadataWritten,
                },
                {
                  label: "Album hardlinks",
                  value: processReport.hardlinksCreated ?? 0,
                },
                ...(processReport.resumedCount
                  ? [
                      {
                        label: "Resumed (already done)",
                        value: processReport.resumedCount,
                      },
                    ]
                  : []),
                { label: "Skipped", value: processReport.skippedCount },
                { label: "Errors", value: processReport.errors.length },
              ].map((s) => (
                <div key={s.label} className="matte-surface rounded-xl p-3.5">
                  <div className="text-xs text-[var(--text-muted)]">
                    {s.label}
                  </div>
                  <div className="text-lg font-semibold tabular-nums mt-1">
                    {s.value.toLocaleString()}
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}
      </div>

      {/* Footer */}
      <div className="flex items-center justify-between gap-4 pt-4 border-t border-[var(--border-hairline)]">
        <span className="text-xs text-[var(--text-muted)]">{footerHint}</span>

        <div className="flex items-center gap-2.5 shrink-0">
          {isProcessing && (
            <button
              onClick={handleCancelExport}
              disabled={isCancelling}
              className="px-4 py-2.5 rounded-xl text-sm font-medium border border-red-400/40 text-red-400 hover:bg-red-500/10 flex items-center gap-2 cursor-pointer disabled:opacity-50"
            >
              <Square className="w-3.5 h-3.5 fill-current" />
              <span>{isCancelling ? "Cancelling..." : "Cancel"}</span>
            </button>
          )}

          {processReport?.cancelled && !isProcessing && (
            <button
              onClick={handleStartNewArchive}
              className="px-4 py-2.5 rounded-xl text-sm font-medium matte-surface hover:bg-[var(--surface-glass-hover)] flex items-center gap-2 cursor-pointer"
            >
              <RotateCcw className="w-4 h-4" />
              <span>Start new archive</span>
            </button>
          )}

          {processReport && !isProcessing && !processReport.cancelled ? (
            <button
              onClick={() => setActiveNav("reports")}
              className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] hover:opacity-90 flex items-center gap-2 cursor-pointer"
            >
              <span>Continue to Reports</span>
              <ArrowRight className="w-4 h-4" />
            </button>
          ) : (
            <button
              onClick={handleStartExport}
              disabled={!canStart}
              className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] flex items-center gap-2 cursor-pointer disabled:opacity-40"
            >
              {isProcessing ? (
                <>
                  <Loader2 className="w-4 h-4 animate-spin" />
                  Processing...
                </>
              ) : willResume ? (
                <>
                  <Play className="w-4 h-4" />
                  Resume processing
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
    </div>
  );
}