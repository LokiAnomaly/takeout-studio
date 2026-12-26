import { invoke } from "@tauri-apps/api/core";
import {
  FileText,
  FolderOpen,
  CheckCircle2,
  AlertTriangle,
  Download,
  RotateCcw,
} from "lucide-react";
import { useWorkspaceStore } from "../store/useWorkspaceStore";

export function ReportsScreen() {
  const { scanSummary, processReport, setActiveNav, setScanSummary } =
    useWorkspaceStore();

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
          Run an export in Process & Export to generate a verification summary,
          error log, and downloadable audit report.
        </p>
        <button
          onClick={() => setActiveNav(scanSummary ? "process" : "import")}
          className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] cursor-pointer"
        >
          {scanSummary ? "Go to Process & Export" : "Go to Import & Analyze"}
        </button>
      </div>
    );
  }

  function handleOpenOutput() {
    if (!processReport) return;
    invoke("open_folder", { path: processReport.outputPath }).catch(() => {});
  }

  function handleDownloadJson() {
    if (!processReport) return;
    const payload = {
      generatedAt: new Date().toISOString(),
      sourcePath: scanSummary?.sourcePath ?? "",
      ...processReport,
    };
    const blob = new Blob([JSON.stringify(payload, null, 2)], {
      type: "application/json",
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = "takeout-studio-report.json";
    a.click();
    URL.revokeObjectURL(url);
  }

  function handleNewArchive() {
    setScanSummary(null);
    setActiveNav("import");
  }

  return (
    <div className="w-full flex-1 flex flex-col justify-between gap-6">
      <div className="space-y-6">
        <div className="flex items-start justify-between gap-4">
          <div>
            <h1 className="text-xl font-semibold tracking-tight">
              Verification & Export Report
            </h1>
            <p className="text-sm text-[var(--text-secondary)] mt-1">
              Summary of your completed export. Your original Takeout folder was
              never modified.
            </p>
          </div>
          <span className="liquid-glass px-3 py-1 rounded-full text-xs font-medium flex items-center gap-1.5 shrink-0">
            <CheckCircle2 className="w-3.5 h-3.5" />
            Verified
          </span>
        </div>

        {/* Summary Metrics */}
        <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
          {[
            { label: "Files exported", value: processReport.exportedCount },
            { label: "Metadata embedded", value: processReport.metadataWritten },
            { label: "Skipped", value: processReport.skippedCount },
            { label: "Errors", value: processReport.errors.length },
          ].map((s) => (
            <div key={s.label} className="liquid-glass rounded-xl p-4">
              <div className="text-xs text-[var(--text-muted)]">{s.label}</div>
              <div className="text-xl font-semibold mt-1">
                {s.value.toLocaleString()}
              </div>
            </div>
          ))}
        </div>

        {/* Output Path & Quick Actions */}
        <div className="liquid-glass rounded-2xl p-5 flex flex-col sm:flex-row sm:items-center justify-between gap-4">
          <div className="min-w-0">
            <div className="text-xs text-[var(--text-muted)]">
              Exported library location
            </div>
            <div
              className="text-sm font-mono text-[var(--text-primary)] truncate mt-0.5"
              title={processReport.outputPath}
            >
              {processReport.outputPath}
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <button
              onClick={handleDownloadJson}
              className="px-3.5 py-2 rounded-xl text-xs font-medium matte-surface hover:bg-[var(--surface-glass-hover)] flex items-center gap-1.5 cursor-pointer"
            >
              <Download className="w-3.5 h-3.5" />
              <span>Save JSON log</span>
            </button>
            <button
              onClick={handleOpenOutput}
              className="px-3.5 py-2 rounded-xl text-xs font-medium bg-[var(--accent)] text-[var(--accent-fg)] flex items-center gap-1.5 cursor-pointer"
            >
              <FolderOpen className="w-3.5 h-3.5" />
              <span>Open in Explorer</span>
            </button>
          </div>
        </div>

        {/* Error Log (if any) */}
        <div className="liquid-glass rounded-2xl p-5 space-y-3">
          <div className="flex items-center gap-2 text-sm font-semibold">
            {processReport.errors.length === 0 ? (
              <>
                <CheckCircle2 className="w-4 h-4 text-[var(--accent)]" />
                <span>No errors encountered</span>
              </>
            ) : (
              <>
                <AlertTriangle className="w-4 h-4 text-amber-400" />
                <span>
                  {processReport.errors.length} file(s) encountered issues
                </span>
              </>
            )}
          </div>

          {processReport.errors.length > 0 ? (
            <div className="matte-surface rounded-xl p-3 max-h-56 overflow-y-auto">
              <ul className="space-y-2 text-xs">
                {processReport.errors.map((err, i) => (
                  <li
                    key={`${err.file}-${i}`}
                    className="flex items-center justify-between gap-4 border-b border-[var(--border-hairline)] pb-1.5 last:border-none last:pb-0"
                  >
                    <span className="font-mono text-[var(--text-primary)] truncate">
                      {err.file}
                    </span>
                    <span className="text-[var(--text-muted)] shrink-0">
                      {err.reason}
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          ) : (
            <p className="text-xs text-[var(--text-muted)]">
              Every eligible media file was copied cleanly to your destination
              directory.
            </p>
          )}
        </div>
      </div>

      {/* Unified Footer */}
      <div className="flex items-center justify-between gap-4 pt-4 border-t border-[var(--border-hairline)]">
        <span className="text-xs text-[var(--text-muted)]">
          Finished with this archive? Reset the workspace to process another
          Takeout folder.
        </span>
        <button
          onClick={handleNewArchive}
          className="px-4 py-2.5 rounded-xl text-sm font-medium matte-surface hover:bg-[var(--surface-glass-hover)] flex items-center gap-2 cursor-pointer shrink-0"
        >
          <RotateCcw className="w-4 h-4" />
          <span>Start new archive</span>
        </button>
      </div>
    </div>
  );
}