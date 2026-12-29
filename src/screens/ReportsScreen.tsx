import { invoke } from "@tauri-apps/api/core";
import {
  FileText,
  FolderOpen,
  Download,
  CheckCircle2,
  AlertTriangle,
  RotateCcw,
} from "lucide-react";
import { useWorkspaceStore } from "../store/useWorkspaceStore";

const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
const openFolderLabel = /Macintosh|Mac OS X/i.test(ua)
  ? "Open in Finder"
  : /Windows/i.test(ua)
  ? "Open in Explorer"
  : "Open folder";

export function ReportsScreen() {
  const {
    processReport,
    setScanSummary,
    setOutputPath,
    setProcessReport,
    setActiveNav,
  } = useWorkspaceStore();

  if (!processReport) {
    return (
      <div className="m-auto max-w-md text-center space-y-4">
        <div className="w-12 h-12 rounded-2xl liquid-glass mx-auto flex items-center justify-center">
          <FileText className="w-5 h-5 text-[var(--text-primary)]" />
        </div>
        <h1 className="text-xl font-semibold tracking-tight">
          No export report yet
        </h1>
        <p className="text-sm text-[var(--text-secondary)]">
          Run an export in Stage 4 to view verification totals, hardlink counts,
          and per-file error logs here.
        </p>
        <button
          onClick={() => setActiveNav("process")}
          className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] cursor-pointer"
        >
          Go to Process & Export
        </button>
      </div>
    );
  }

  function handleSaveJson() {
    if (!processReport) return;
    const blob = new Blob([JSON.stringify(processReport, null, 2)], {
      type: "application/json",
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = "takeout-studio-report.json";
    a.click();
    URL.revokeObjectURL(url);
  }

  async function handleOpenOutput() {
    if (!processReport) return;
    await invoke("open_folder", { path: processReport.outputPath });
  }

  function handleStartNewArchive() {
    setScanSummary(null);
    setProcessReport(null);
    setOutputPath("");
    setActiveNav("import");
  }

  return (
    <div className="w-full flex-1 flex flex-col justify-between gap-6">
      <div className="space-y-5">
        <div className="flex items-start justify-between gap-4">
          <div>
            <h1 className="text-xl font-semibold tracking-tight">
              Verification & Export Report
            </h1>
            <p className="text-sm text-[var(--text-secondary)] mt-1">
              {processReport.cancelled
                ? "Export was cancelled early. Completed files remain intact."
                : "Your restored Google Photos library has been exported."}
            </p>
          </div>
          <span className="matte-surface px-3 py-1 rounded-full text-xs font-medium flex items-center gap-1.5 shrink-0">
            {processReport.cancelled ? (
              <>
                <AlertTriangle className="w-3.5 h-3.5 text-amber-400" />
                <span>Cancelled</span>
              </>
            ) : (
              <>
                <CheckCircle2 className="w-3.5 h-3.5 text-[var(--accent)]" />
                <span>Verified</span>
              </>
            )}
          </span>
        </div>

        <div
          className={`grid grid-cols-2 gap-3 ${
            processReport.resumedCount
              ? "sm:grid-cols-3 lg:grid-cols-6"
              : "sm:grid-cols-5"
          }`}
        >
          {[
            {
              label: "Files exported",
              value: processReport.exportedCount.toLocaleString(),
            },
            {
              label: "Metadata embedded",
              value: processReport.metadataWritten.toLocaleString(),
            },
            {
              label: "Album hardlinks",
              value: (processReport.hardlinksCreated ?? 0).toLocaleString(),
            },
            ...(processReport.resumedCount
              ? [
                  {
                    label: "Resumed",
                    value: processReport.resumedCount.toLocaleString(),
                  },
                ]
              : []),
            {
              label: "Skipped",
              value: processReport.skippedCount.toLocaleString(),
            },
            {
              label: "Errors",
              value: processReport.errors.length.toLocaleString(),
            },
          ].map((stat) => (
            <div
              key={stat.label}
              className="liquid-glass rounded-2xl p-4 space-y-1.5"
            >
              <div className="text-xs text-[var(--text-muted)]">
                {stat.label}
              </div>
              <div className="text-xl font-semibold tabular-nums">
                {stat.value}
              </div>
            </div>
          ))}
        </div>

        {/* Output path */}
        <div className="liquid-glass rounded-2xl p-5 flex flex-wrap items-center justify-between gap-4">
          <div className="min-w-0">
            <div className="text-xs text-[var(--text-muted)]">
              Export destination
            </div>
            <div className="text-xs font-mono text-[var(--text-secondary)] break-all mt-1">
              {processReport.outputPath}
            </div>
          </div>

          <div className="flex items-center gap-2.5 shrink-0">
            <button
              onClick={handleSaveJson}
              className="px-3.5 py-2 rounded-xl text-xs font-medium matte-surface hover:bg-[var(--surface-glass-hover)] flex items-center gap-2 cursor-pointer"
            >
              <Download className="w-3.5 h-3.5" />
              <span>Save JSON log</span>
            </button>
            <button
              onClick={handleOpenOutput}
              className="px-3.5 py-2 rounded-xl text-xs font-medium bg-[var(--accent)] text-[var(--accent-fg)] hover:opacity-90 flex items-center gap-2 cursor-pointer"
            >
              <FolderOpen className="w-3.5 h-3.5" />
              <span>{openFolderLabel}</span>
            </button>
          </div>
        </div>

        {/* Per-file Error Log */}
        <div className="liquid-glass rounded-2xl p-5 space-y-3">
          <div className="text-sm font-semibold">
            Per-file error log ({processReport.errors.length})
          </div>
          {processReport.errors.length === 0 ? (
            <div className="text-xs text-[var(--text-muted)]">
              No errors encountered during export.
            </div>
          ) : (
            <div className="space-y-2 max-h-60 overflow-y-auto pr-1">
              {processReport.errors.map((err, i) => (
                <div
                  key={`${err.file}-${i}`}
                  className="matte-surface rounded-xl px-3.5 py-2.5 text-xs flex items-center justify-between gap-4"
                >
                  <span className="font-mono truncate">{err.file}</span>
                  <span className="text-red-400 shrink-0">{err.reason}</span>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>

      {/* Unified Footer */}
      <div className="flex items-center justify-between gap-4 pt-4 border-t border-[var(--border-hairline)]">
        <span className="text-xs text-[var(--text-muted)]">
          Done with this archive? Clear the current session to import another
          Takeout export.
        </span>
        <button
          onClick={handleStartNewArchive}
          className="px-4 py-2.5 rounded-xl text-sm font-medium matte-surface hover:bg-[var(--surface-glass-hover)] flex items-center gap-2 cursor-pointer shrink-0"
        >
          <RotateCcw className="w-4 h-4" />
          <span>Start new archive</span>
        </button>
      </div>
    </div>
  );
}