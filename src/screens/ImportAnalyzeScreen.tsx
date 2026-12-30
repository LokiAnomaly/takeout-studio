import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  FileArchive,
  FolderPlus,
  FolderOpen,
  X,
  Search,
  ArrowRight,
  Copy,
  Check,
  RefreshCw,
} from "lucide-react";
import {
  useWorkspaceStore,
  areSourcesStale,
} from "../store/useWorkspaceStore";
import { onScanProgress, type ScanProgress } from "../api/events";
import {
  PageFrame,
  Panel,
  Button,
  Banner,
  PathText,
  StatRow,
  ProgressBar,
  ContextMenu,
  type ContextMenuItem,
} from "../components/ui";
import {
  basename,
  formatBytes,
  formatElapsed,
  isArchivePath,
  isMac,
  SOURCE_MODE_LABELS,
} from "../utils/format";

const modKey = isMac ? "⌘" : "Ctrl+";

export function ImportAnalyzeScreen() {
  const selectedPaths = useWorkspaceStore((s) => s.selectedPaths);
  const scanSummary = useWorkspaceStore((s) => s.scanSummary);
  const isScanning = useWorkspaceStore((s) => s.isScanning);
  const scanError = useWorkspaceStore((s) => s.scanError);
  const isProcessing = useWorkspaceStore((s) => s.isProcessing);
  const addSelectedPaths = useWorkspaceStore((s) => s.addSelectedPaths);
  const removeSelectedPath = useWorkspaceStore((s) => s.removeSelectedPath);
  const clearSelectedPaths = useWorkspaceStore((s) => s.clearSelectedPaths);
  const setScanError = useWorkspaceStore((s) => s.setScanError);
  const runScan = useWorkspaceStore((s) => s.runScan);
  const setActiveNav = useWorkspaceStore((s) => s.setActiveNav);
  const showToast = useWorkspaceStore((s) => s.showToast);

  const [elapsedSeconds, setElapsedSeconds] = useState(0);
  const [scanProgress, setScanProgress] = useState<ScanProgress | null>(null);
  const [copiedError, setCopiedError] = useState(false);
  const [contextMenu, setContextMenu] = useState<{
    x: number;
    y: number;
    path: string;
  } | null>(null);

  const rowRefs = useRef<Array<HTMLDivElement | null>>([]);

  const isBusy = isScanning || isProcessing;
  const sourcesStale = areSourcesStale(selectedPaths, scanSummary);
  const hasValidScan = Boolean(scanSummary && !sourcesStale && !isScanning);

  useEffect(() => {
    if (!isScanning) {
      setElapsedSeconds(0);
      return;
    }
    const started = Date.now();
    const timer = window.setInterval(() => {
      setElapsedSeconds(Math.floor((Date.now() - started) / 1000));
    }, 500);
    return () => window.clearInterval(timer);
  }, [isScanning]);

  useEffect(() => {
    if (!isScanning) {
      setScanProgress(null);
      return;
    }
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    void onScanProgress((p) => {
      if (!cancelled) setScanProgress(p);
    }).then((fn) => {
      if (cancelled) fn();
      else unlisten = fn;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [isScanning]);

  async function handleAddArchives() {
    if (isBusy) return;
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
      setScanError("Only .zip, .tgz, and .tar.gz archives are supported.");
      return;
    }
    addSelectedPaths(valid);
  }

  async function handleAddFolders() {
    if (isBusy) return;
    const chosen = await open({
      directory: true,
      multiple: true,
      title: "Select one or more extracted Takeout folders",
    });
    if (!chosen) return;
    addSelectedPaths(Array.isArray(chosen) ? chosen : [chosen]);
  }

  async function handleCopyText(value: string, label: string) {
    try {
      await navigator.clipboard.writeText(value);
      showToast({ tone: "info", title: `${label} copied` });
    } catch {
      // Clipboard unavailable
    }
  }

  async function handleCopyError() {
    if (!scanError) return;
    try {
      await navigator.clipboard.writeText(scanError);
      setCopiedError(true);
      window.setTimeout(() => setCopiedError(false), 1500);
    } catch {
      // Clipboard unavailable
    }
  }

  function handleRowKeyDown(
    e: KeyboardEvent<HTMLDivElement>,
    idx: number,
    path: string
  ) {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      rowRefs.current[Math.min(selectedPaths.length - 1, idx + 1)]?.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      rowRefs.current[Math.max(0, idx - 1)]?.focus();
    } else if ((e.key === "Delete" || e.key === "Backspace") && !isBusy) {
      e.preventDefault();
      removeSelectedPath(path);
      const nextFocus = Math.min(selectedPaths.length - 2, idx);
      window.requestAnimationFrame(() => {
        if (nextFocus >= 0) rowRefs.current[nextFocus]?.focus();
      });
    }
  }

  const contextItems: ContextMenuItem[] = contextMenu
    ? [
        {
          label: "Copy path",
          onSelect: () => void handleCopyText(contextMenu.path, "Path"),
        },
        {
          label: "Remove",
          danger: true,
          disabled: isBusy,
          onSelect: () => removeSelectedPath(contextMenu.path),
        },
      ]
    : [];

  const totalMedia = scanSummary
    ? scanSummary.photosFound + scanSummary.videosFound
    : 0;
  const sourceTypeLabel = scanSummary
    ? SOURCE_MODE_LABELS[scanSummary.sourceMode] ??
      (scanSummary.isZipArchive ? "Archive" : "Folder")
    : "";

  const sourceCountLabel = `${selectedPaths.length} ${
    selectedPaths.length === 1 ? "source" : "sources"
  }`;

  const actionBarLeft = isScanning
    ? `Reading ${sourceCountLabel}… (${formatElapsed(elapsedSeconds)})`
    : isProcessing
    ? "Export is running. Source changes are locked until it finishes."
    : sourcesStale
    ? "Sources changed. Analyze again to update results."
    : hasValidScan && scanSummary
    ? `${totalMedia.toLocaleString()} files analyzed from ${sourceCountLabel}.`
    : selectedPaths.length > 0
    ? `${sourceCountLabel} ready for read-only analysis.`
    : "Add at least one Takeout archive or folder to begin.";

  const actionBarRight = hasValidScan ? (
    <>
      <Button variant="secondary" disabled={isBusy} onClick={runScan}>
        <RefreshCw className="w-4 h-4" strokeWidth={1.5} />
        <span>Analyze again</span>
      </Button>
      <Button
        variant="primary"
        size="lg"
        data-primary-action="true"
        title={`Review findings (${modKey}Enter)`}
        disabled={isBusy}
        onClick={() => setActiveNav("review")}
      >
        <span>Review findings</span>
        <ArrowRight className="w-4 h-4" strokeWidth={1.5} />
      </Button>
    </>
  ) : (
    <Button
      variant="primary"
      size="lg"
      data-primary-action="true"
      title={`Analyze sources (${modKey}Enter)`}
      disabled={selectedPaths.length === 0 || isBusy}
      onClick={runScan}
    >
      <Search className="w-4 h-4" strokeWidth={1.5} />
      <span>
        {isScanning
          ? "Analyzing…"
          : selectedPaths.length > 0
          ? `Analyze ${sourceCountLabel}`
          : "Analyze sources"}
      </span>
    </Button>
  );

  return (
    <PageFrame
      title="Sources"
      subtitle="Add your Google Takeout folders or archives to scan media and metadata."
      actionBarLeft={actionBarLeft}
      actionBarRight={actionBarRight}
    >
      <div className="space-y-6">
        {isProcessing && (
          <Banner tone="info" title="Export in progress">
            Source editing and re-analysis are locked until the active export
            finishes.
          </Banner>
        )}

        {sourcesStale && !isBusy && (
          <Banner tone="warning" title="Sources changed. Analyze again">
            Your source list no longer matches the previous scan. Analyze again
            before opening Review or Export.
          </Banner>
        )}

        {scanError && !isScanning && (
          <Banner
            tone="danger"
            title="Could not analyze sources"
            action={
              <div className="flex items-center gap-2">
                <Button variant="secondary" onClick={handleCopyError}>
                  {copiedError ? (
                    <Check className="w-3.5 h-3.5" strokeWidth={1.75} />
                  ) : (
                    <Copy className="w-3.5 h-3.5" strokeWidth={1.5} />
                  )}
                  <span>{copiedError ? "Copied" : "Copy"}</span>
                </Button>
                <Button
                  variant="secondary"
                  disabled={selectedPaths.length === 0 || isBusy}
                  onClick={runScan}
                >
                  <span>Try again</span>
                </Button>
              </div>
            }
          >
            <span className="font-mono ts-caption break-all">{scanError}</span>
          </Banner>
        )}

        {/* Empty State vs. Source List */}
        {selectedPaths.length === 0 ? (
          <div className="max-w-[640px] mx-auto my-8 border border-dashed border-[var(--border-strong)] rounded-[8px] bg-[var(--surface-2)] px-6 py-12 text-center space-y-4">
            <div className="space-y-1.5">
              <div className="ts-section text-[var(--text-primary)]">
                Drop Takeout folders or archives here
              </div>
              <p className="ts-body text-[var(--text-secondary)]">
                Add every part of your Takeout together. Files are only read.
              </p>
            </div>

            <div className="flex flex-wrap items-center justify-center gap-2 pt-1">
              <Button
                variant="primary"
                size="lg"
                title={`Add archives (${modKey}O)`}
                disabled={isBusy}
                onClick={handleAddArchives}
              >
                <FileArchive className="w-4 h-4" strokeWidth={1.5} />
                <span>Add archives</span>
              </Button>
              <Button
                variant="secondary"
                size="lg"
                title={`Add folder (${modKey}Shift+O)`}
                disabled={isBusy}
                onClick={handleAddFolders}
              >
                <FolderPlus className="w-4 h-4" strokeWidth={1.5} />
                <span>Add folder</span>
              </Button>
            </div>

            <div className="ts-caption text-[var(--text-muted)]">
              Supports extracted folders, <code>.zip</code>, <code>.tgz</code>,
              and <code>.tar.gz</code> archives.
            </div>
          </div>
        ) : (
          <section className="space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="ts-section text-[var(--text-primary)]">
                Selected sources ({selectedPaths.length})
              </div>
              <div className="flex items-center gap-2">
                <Button
                  variant="secondary"
                  title={`Add archives (${modKey}O)`}
                  disabled={isBusy}
                  onClick={handleAddArchives}
                >
                  <FileArchive className="w-4 h-4" strokeWidth={1.5} />
                  <span>Add archives</span>
                </Button>
                <Button
                  variant="secondary"
                  title={`Add folder (${modKey}Shift+O)`}
                  disabled={isBusy}
                  onClick={handleAddFolders}
                >
                  <FolderPlus className="w-4 h-4" strokeWidth={1.5} />
                  <span>Add folder</span>
                </Button>
                <Button
                  variant="ghost"
                  disabled={isBusy}
                  onClick={clearSelectedPaths}
                >
                  <span>Clear all</span>
                </Button>
              </div>
            </div>

            <Panel
              padded={false}
              role="list"
              aria-label="Selected Takeout sources"
              className="divide-y divide-[var(--border)] overflow-hidden"
            >
              {selectedPaths.map((p, idx) => {
                const archive = isArchivePath(p);
                return (
                  <div
                    key={p}
                    ref={(el) => {
                      rowRefs.current[idx] = el;
                    }}
                    role="listitem"
                    tabIndex={0}
                    onKeyDown={(e) => handleRowKeyDown(e, idx, p)}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      setContextMenu({ x: e.clientX, y: e.clientY, path: p });
                    }}
                    title="Press Delete to remove, or right-click for options"
                    className="h-10 px-3 flex items-center gap-3 hover:bg-[var(--surface-3)] focus:bg-[var(--surface-3)] transition-colors duration-120"
                  >
                    {archive ? (
                      <FileArchive
                        className="w-4 h-4 text-[var(--text-muted)] shrink-0"
                        strokeWidth={1.5}
                      />
                    ) : (
                      <FolderOpen
                        className="w-4 h-4 text-[var(--text-muted)] shrink-0"
                        strokeWidth={1.5}
                      />
                    )}

                    <span className="text-[13px] font-medium text-[var(--text-primary)] shrink-0 max-w-[220px] truncate">
                      {basename(p)}
                    </span>

                    <div className="flex-1 min-w-0">
                      <PathText
                        path={p}
                        boxed={false}
                        maxLength={70}
                        showCopy={true}
                      />
                    </div>

                    <button
                      type="button"
                      disabled={isBusy}
                      onClick={() => removeSelectedPath(p)}
                      aria-label={`Remove ${basename(p)}`}
                      title="Remove source (Delete)"
                      className="p-1 rounded-[4px] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-2)] disabled:opacity-45 disabled:cursor-not-allowed cursor-pointer shrink-0"
                    >
                      <X className="w-4 h-4" strokeWidth={1.5} />
                    </button>
                  </div>
                );
              })}
            </Panel>
          </section>
        )}

        {/* Active Scan Status */}
        {isScanning && (
          <Panel className="space-y-3" aria-live="polite">
            <div className="flex items-center justify-between gap-4">
              <div className="ts-section text-[var(--text-primary)]">
                {scanProgress?.stage ?? `Reading ${sourceCountLabel}`}
              </div>
              <span className="ts-caption tabular-nums text-[var(--text-muted)]">
                {scanProgress && scanProgress.total > 0
                  ? `${Math.round(scanProgress.percent)}% · ${formatElapsed(
                      elapsedSeconds
                    )}`
                  : `Elapsed ${formatElapsed(elapsedSeconds)}`}
              </span>
            </div>
            <ProgressBar
              indeterminate={!scanProgress || scanProgress.total === 0}
              value={
                scanProgress && scanProgress.total > 0
                  ? scanProgress.percent
                  : undefined
              }
              label={scanProgress?.stage ?? `Reading ${sourceCountLabel}`}
            />
            <p className="ts-caption text-[var(--text-muted)]">
              {scanProgress?.detail ??
                "Indexing media, pairing sidecar files, and auditing file health. Originals are not modified."}
            </p>
          </Panel>
        )}

        {/* Inline Scan Summary */}
        {hasValidScan && scanSummary && (
          <section className="space-y-4">
            <div>
              <div className="ts-hero text-[var(--text-primary)]">
                {totalMedia.toLocaleString()}{" "}
                {totalMedia === 1 ? "file" : "files"} found
              </div>
              <div className="ts-body text-[var(--text-secondary)] mt-1">
                {scanSummary.photosFound.toLocaleString()} photos,{" "}
                {scanSummary.videosFound.toLocaleString()} videos,{" "}
                {formatBytes(scanSummary.totalBytes)} total content size
              </div>
            </div>

            {scanSummary.scanWarnings && scanSummary.scanWarnings.length > 0 && (
              <Banner
                tone="warning"
                title={`Scan completed with ${scanSummary.scanWarnings.length.toLocaleString()} ${
                  scanSummary.scanWarnings.length === 1 ? "warning" : "warnings"
                }`}
              >
                <div className="space-y-1.5">
                  <p>
                    Some folders or archive entries could not be read and were
                    excluded from this scan:
                  </p>
                  <ul className="list-disc pl-4 space-y-0.5 font-mono ts-caption">
                    {scanSummary.scanWarnings.slice(0, 5).map((w, idx) => (
                      <li key={idx} className="break-all">
                        {w.entry ?? w.source} — {w.reason}
                      </li>
                    ))}
                  </ul>
                  {scanSummary.scanWarnings.length > 5 && (
                    <div className="ts-caption text-[var(--text-muted)]">
                      and {(scanSummary.scanWarnings.length - 5).toLocaleString()} more
                    </div>
                  )}
                </div>
              </Banner>
            )}

            <StatRow
              items={[
                {
                  label: "Matched with Google details",
                  value: scanSummary.readyToProcess,
                },
                {
                  label: "Without Google details",
                  value: scanSummary.missingDates,
                  note:
                    scanSummary.existingExifCount > 0
                      ? `${scanSummary.existingExifCount.toLocaleString()} have camera date`
                      : undefined,
                },
                {
                  label: "Albums",
                  value: scanSummary.albumsFound,
                },
                {
                  label: "JSON files",
                  value: scanSummary.jsonSidecars,
                },
                {
                  label: "Ignored",
                  value: scanSummary.ignoredFiles,
                },
                {
                  label: "Source type",
                  value: sourceTypeLabel,
                },
              ]}
            />
          </section>
        )}
      </div>

      <ContextMenu
        open={Boolean(contextMenu)}
        x={contextMenu?.x ?? 0}
        y={contextMenu?.y ?? 0}
        items={contextItems}
        onClose={() => setContextMenu(null)}
      />
    </PageFrame>
  );
}