import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { checkPreflight, openFolder } from "../api";
import {
  FolderOpen,
  Download,
  Copy,
  Check,
  RotateCcw,
  RefreshCw,
} from "lucide-react";
import {
  useWorkspaceStore,
  areSourcesStale,
  getResolvedSources,
  toDecisionsPayload,
  type PreflightInfo,
  type LastExportParams,
} from "../store/useWorkspaceStore";
import {
  PageFrame,
  Panel,
  Button,
  Banner,
  PathText,
  StatRow,
  ContextMenu,
  type StatItem,
  type ContextMenuItem,
} from "../components/ui";
import { basename, isMac, openFolderLabel } from "../utils/format";

const modKey = isMac ? "⌘" : "Ctrl+";

export function ReportsScreen() {
  const processReport = useWorkspaceStore((s) => s.processReport);
  const scanSummary = useWorkspaceStore((s) => s.scanSummary);
  const selectedPaths = useWorkspaceStore((s) => s.selectedPaths);
  const decisions = useWorkspaceStore((s) => s.decisions);
  const lastExportParams = useWorkspaceStore((s) => s.lastExportParams);
  const isScanning = useWorkspaceStore((s) => s.isScanning);
  const isProcessing = useWorkspaceStore((s) => s.isProcessing);
  const exportError = useWorkspaceStore((s) => s.exportError);
  const runExport = useWorkspaceStore((s) => s.runExport);
  const resetSession = useWorkspaceStore((s) => s.resetSession);
  const setActiveNav = useWorkspaceStore((s) => s.setActiveNav);
  const showToast = useWorkspaceStore((s) => s.showToast);

  const [openError, setOpenError] = useState<string | null>(null);
  const [copiedReport, setCopiedReport] = useState(false);
  const [copiedErrors, setCopiedErrors] = useState(false);
  const [retryPreflight, setRetryPreflight] = useState<PreflightInfo | null>(
    null
  );
  const [errorMenu, setErrorMenu] = useState<{
    x: number;
    y: number;
    filePath: string;
  } | null>(null);

  const isBusy = isScanning || isProcessing;
  const sourcesStale = areSourcesStale(selectedPaths, scanSummary);

  const retryParams = useMemo<LastExportParams | null>(() => {
    if (lastExportParams) return lastExportParams;
    if (!processReport || !scanSummary) return null;
    return {
      sourcePaths: getResolvedSources(scanSummary),
      outputPath: processReport.outputPath,
      decisions: toDecisionsPayload(decisions),
    };
  }, [lastExportParams, processReport, scanSummary, decisions]);

  const hasErrors = Boolean(
    processReport && !processReport.cancelled && processReport.errors.length > 0
  );

  useEffect(() => {
    setOpenError(null);
  }, [processReport]);

  useEffect(() => {
    if (!hasErrors || !retryParams || isProcessing) {
      setRetryPreflight(null);
      return;
    }

    let cancelled = false;
    checkPreflight({
      sourcePaths: retryParams.sourcePaths,
      outputPath: retryParams.outputPath,
      decisions: retryParams.decisions,
    })
      .then((info) => {
        if (!cancelled) setRetryPreflight(info);
      })
      .catch(() => {
        if (!cancelled) setRetryPreflight(null);
      });

    return () => {
      cancelled = true;
    };
  }, [hasErrors, retryParams, isProcessing]);

  async function copyText(text: string, label: string) {
    try {
      await navigator.clipboard.writeText(text);
      showToast({ tone: "info", title: `${label} copied` });
    } catch {
      // Clipboard unavailable
    }
  }

  const errorMenuItems: ContextMenuItem[] = errorMenu
    ? [
        {
          label: "Copy name",
          onSelect: () =>
            void copyText(basename(errorMenu.filePath), "File name"),
        },
        {
          label: "Copy path",
          onSelect: () => void copyText(errorMenu.filePath, "File path"),
        },
      ]
    : [];

  if (!processReport) {
    return (
      <PageFrame
        title="Done"
        subtitle="Your export summary and any per-file errors will appear here."
      >
        <div className="max-w-[460px] mx-auto my-12 text-center space-y-4">
          <div className="ts-section">No export finished yet</div>
          <p className="ts-body text-[var(--text-secondary)]">
            Run an export in step 3 to see how many files were written to your
            library.
          </p>
          {exportError && (
            <Banner tone="danger" className="text-left">
              <span className="font-mono ts-caption break-all">
                {exportError}
              </span>
            </Banner>
          )}
          <Button variant="primary" onClick={() => setActiveNav("process")}>
            Go to Export
          </Button>
        </div>
      </PageFrame>
    );
  }

  const errorCount = processReport.errors.length;
  const exportWarnings = processReport.warnings ?? [];
  const resumedCount = processReport.resumedCount ?? 0;
  const totalInLibrary = processReport.exportedCount + resumedCount;
  const hardlinksCreated = processReport.hardlinksCreated ?? 0;
  const albumCopiesFallback = processReport.albumCopiesFallback ?? 0;

  const headline = processReport.cancelled
    ? "Paused"
    : errorCount > 0
    ? `Finished with ${errorCount.toLocaleString()} ${
        errorCount === 1 ? "error" : "errors"
      }`
    : `${totalInLibrary.toLocaleString()} ${
        totalInLibrary === 1 ? "file is" : "files are"
      } in your library`;

  const subtitle = processReport.cancelled
    ? `${totalInLibrary.toLocaleString()} files were written before pausing. Completed files remain intact and a checkpoint was saved.`
    : errorCount > 0
    ? `${totalInLibrary.toLocaleString()} files are in your library. Review the failed files below or retry them.`
    : resumedCount > 0
    ? `${processReport.exportedCount.toLocaleString()} this run, ${resumedCount.toLocaleString()} from before.`
    : "Your original Takeout sources were left untouched.";

  const canRetryFailed = Boolean(
    hasErrors &&
      retryParams &&
      retryPreflight?.checkpoint?.configMatches === true &&
      !retryPreflight?.overlapError &&
      !isBusy &&
      !sourcesStale
  );

  const statItems: StatItem[] = [
    {
      label: "Metadata written",
      value: processReport.metadataWritten,
    },
    {
      label: "Skipped",
      value: processReport.skippedCount,
      note: "Can include duplicates, trash, corrupted files or your skip rules.",
    },
    ...(hardlinksCreated > 0
      ? [
          {
            label: "Album links",
            value: hardlinksCreated,
            note: "Zero extra disk space (hardlinked).",
          },
        ]
      : []),
    ...(albumCopiesFallback > 0
      ? [
          {
            label: "Album copies (fallback)",
            value: albumCopiesFallback,
            note: "Destination filesystem did not support hardlinks; copied instead.",
          },
        ]
      : []),
    {
      label: "Errors",
      value: errorCount,
    },
  ];

  async function handleSaveJson() {
    if (!processReport) return;
    try {
      const targetPath = await save({
        title: "Save export report",
        defaultPath: "takeout-studio-report.json",
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (!targetPath) return;

      await invoke("save_json_report", {
        path: targetPath,
        content: JSON.stringify(processReport, null, 2),
      });
      showToast({
        tone: "success",
        title: "JSON report saved",
        description: basename(targetPath),
      });
    } catch (err) {
      showToast({
        tone: "danger",
        title: "Could not save JSON report",
        description:
          typeof err === "string"
            ? err
            : err instanceof Error
            ? err.message
            : "Failed to write report file.",
      });
    }
  }

  async function handleCopyReport() {
    if (!processReport) return;
    try {
      await navigator.clipboard.writeText(
        JSON.stringify(processReport, null, 2)
      );
      setCopiedReport(true);
      window.setTimeout(() => setCopiedReport(false), 1500);
    } catch {
      // Clipboard unavailable
    }
  }

  async function handleCopyErrors() {
    if (!processReport || processReport.errors.length === 0) return;
    const text = processReport.errors
      .map((e) => `${e.file}\t${e.reason}`)
      .join("\n");
    try {
      await navigator.clipboard.writeText(text);
      setCopiedErrors(true);
      window.setTimeout(() => setCopiedErrors(false), 1500);
    } catch {
      // Clipboard unavailable
    }
  }

  async function handleOpenOutput() {
    if (!processReport) return;
    setOpenError(null);
    try {
      await openFolder(processReport.outputPath);
    } catch (err) {
      setOpenError(
        typeof err === "string"
          ? err
          : err instanceof Error
          ? err.message
          : "Could not open export folder."
      );
    }
  }

  async function handleRetryFailed() {
    if (!canRetryFailed || !retryParams) return;
    setActiveNav("process");
    await runExport(true, retryParams);
  }

  return (
    <PageFrame
      title={headline}
      subtitle={subtitle}
      actionBarLeft={
        <span className="truncate block">
          Destination: {processReport.outputPath}
        </span>
      }
      actionBarRight={
        <>
          <Button variant="ghost" disabled={isBusy} onClick={resetSession}>
            <RotateCcw className="w-4 h-4" strokeWidth={1.5} />
            <span>Start new archive</span>
          </Button>
          <Button variant="secondary" onClick={handleCopyReport}>
            {copiedReport ? (
              <Check
                className="w-4 h-4 text-[var(--success)]"
                strokeWidth={1.75}
              />
            ) : (
              <Copy className="w-4 h-4" strokeWidth={1.5} />
            )}
            <span>{copiedReport ? "Copied" : "Copy report"}</span>
          </Button>
          <Button variant="secondary" onClick={() => void handleSaveJson()}>
            <Download className="w-4 h-4" strokeWidth={1.5} />
            <span>Save JSON log</span>
          </Button>
          {hasErrors && (
            <Button
              variant="secondary"
              disabled={!canRetryFailed}
              title={
                canRetryFailed
                  ? "Resume from the saved checkpoint to retry failed files"
                  : "Requires a matching checkpoint in the destination folder"
              }
              onClick={handleRetryFailed}
            >
              <RefreshCw className="w-4 h-4" strokeWidth={1.5} />
              <span>Retry failed files</span>
            </Button>
          )}
          <Button
            variant="primary"
            size="lg"
            data-primary-action="true"
            title={`${openFolderLabel} (${modKey}Enter)`}
            onClick={handleOpenOutput}
          >
            <FolderOpen className="w-4 h-4" strokeWidth={1.5} />
            <span>{openFolderLabel}</span>
          </Button>
        </>
      }
    >
      <div className="max-w-[920px] space-y-6">
        {openError && (
          <Banner tone="danger" title="Could not open destination folder">
            {openError}
          </Banner>
        )}

        {exportError && (
          <Banner tone="danger" title="Export error">
            <span className="font-mono ts-caption break-all">
              {exportError}
            </span>
          </Banner>
        )}

        {processReport.cancelled && (
          <Banner
            tone="warning"
            title="Export paused"
            action={
              <Button
                variant="secondary"
                disabled={isBusy}
                onClick={() => setActiveNav("process")}
              >
                Resume in Export
              </Button>
            }
          >
            Your checkpoint is saved in the destination folder. Return to Export
            to continue where you left off.
          </Banner>
        )}

        {/* Stats */}
        <StatRow
          className={
            statItems.length >= 5
              ? "lg:grid-cols-5"
              : statItems.length === 4
              ? "lg:grid-cols-4"
              : "lg:grid-cols-3"
          }
          items={statItems}
        />

        {exportWarnings.length > 0 && (
          <Banner
            tone="warning"
            title={`Export completed with ${exportWarnings.length.toLocaleString()} ${
              exportWarnings.length === 1 ? "warning" : "warnings"
            }`}
          >
            <ul className="list-disc pl-4 space-y-0.5 font-mono ts-caption">
              {exportWarnings.slice(0, 8).map((w, idx) => (
                <li key={idx} className="break-all">
                  {w}
                </li>
              ))}
            </ul>
            {exportWarnings.length > 8 && (
              <div className="mt-1 ts-caption text-[var(--text-muted)]">
                and {(exportWarnings.length - 8).toLocaleString()} more
                (included in the JSON report)
              </div>
            )}
          </Banner>
        )}

        {/* Destination Path */}
        <section className="space-y-2">
          <div className="ts-caption font-medium text-[var(--text-muted)]">
            Export destination
          </div>
          <PathText path={processReport.outputPath} maxLength={90} />
        </section>

        {/* Error Table — hidden when empty */}
        {errorCount > 0 && (
          <section className="space-y-2.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h2 className="ts-section">
                Failed files ({errorCount.toLocaleString()})
              </h2>
              <Button variant="secondary" onClick={handleCopyErrors}>
                {copiedErrors ? (
                  <Check
                    className="w-3.5 h-3.5 text-[var(--success)]"
                    strokeWidth={1.75}
                  />
                ) : (
                  <Copy className="w-3.5 h-3.5" strokeWidth={1.5} />
                )}
                <span>{copiedErrors ? "Copied" : "Copy all"}</span>
              </Button>
            </div>

            <Panel padded={false} className="overflow-hidden">
              <div className="max-h-80 overflow-y-auto">
                <table className="w-full table-fixed border-collapse text-left">
                  <thead className="sticky top-0 z-10 bg-[var(--surface-1)] border-b border-[var(--border)]">
                    <tr>
                      <th className="w-[38%] px-3 py-2 ts-caption font-medium text-[var(--text-muted)]">
                        File
                      </th>
                      <th className="w-[62%] px-3 py-2 ts-caption font-medium text-[var(--text-muted)]">
                        Reason
                      </th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-[var(--border)]">
                    {processReport.errors.map((err, i) => (
                      <tr
                        key={`${err.file}-${i}`}
                        title="Right-click to copy file name or path"
                        onContextMenu={(e) => {
                          e.preventDefault();
                          setErrorMenu({
                            x: e.clientX,
                            y: e.clientY,
                            filePath: err.file,
                          });
                        }}
                        className="hover:bg-[var(--surface-3)]"
                      >
                        <td className="px-3 py-2.5 align-top font-mono ts-caption text-[var(--text-primary)] break-all select-text">
                          {err.file}
                        </td>
                        <td className="px-3 py-2.5 align-top ts-caption text-[var(--danger)] whitespace-normal break-words select-text leading-relaxed">
                          {err.reason}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </Panel>
          </section>
        )}
      </div>

      <ContextMenu
        open={Boolean(errorMenu)}
        x={errorMenu?.x ?? 0}
        y={errorMenu?.y ?? 0}
        items={errorMenuItems}
        onClose={() => setErrorMenu(null)}
      />
    </PageFrame>
  );
}