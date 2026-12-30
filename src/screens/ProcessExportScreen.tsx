import { useEffect, useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { checkPreflight } from "../api";
import {
  Play,
  Square,
  CheckCircle2,
  AlertTriangle,
  AlertCircle,
  ArrowRight,
  RotateCcw,
  RefreshCw,
  FolderOpen,
  Files,
  HardDrive,
  Gauge,
  Clock,
  ShieldCheck,
} from "lucide-react";
import {
  useWorkspaceStore,
  areSourcesStale,
  getResolvedSources,
  toDecisionsPayload,
  type PreflightInfo,
  type OutputMode,
  type AlbumMode,
} from "../store/useWorkspaceStore";
import {
  PageFrame,
  Panel,
  Button,
  RadioGroup,
  Banner,
  PathText,
  ProgressBar,
} from "../components/ui";
import {
  basename,
  formatBytes,
  formatEta,
  hardlinkDesc,
  hasSourceFileInDestination,
  isMac,
} from "../utils/format";

type ResumeChoice = "resume" | "fresh";

const modKey = isMac ? "⌘" : "Ctrl+";

const OUTPUT_MODE_LABELS: Record<OutputMode, string> = {
  preserve: "Preserve Takeout folders",
  year_month: "YYYY/MM",
  flat: "Flat export",
};

const ALBUM_MODE_LABELS: Record<AlbumMode, string> = {
  keep_separate: "Keep albums separate",
  hardlink: "Link albums (0 extra space)",
  merge: "Merge into timeline",
  skip_albums: "Skip album folders",
};

function formatSpeedMetric(
  mbPerSec: number,
  filesPerSec: number
): {
  primary: string;
  secondary?: string;
} {
  if (mbPerSec >= 0.1) {
    return {
      primary: `${mbPerSec.toFixed(1)} MB/s`,
      secondary:
        filesPerSec > 0 ? `${filesPerSec.toFixed(1)} files/s` : undefined,
    };
  }
  if (filesPerSec > 0) {
    const kbPerSec = Math.round(mbPerSec * 1024);
    return {
      primary: `${filesPerSec.toFixed(1)} files/s`,
      secondary:
        kbPerSec > 0 ? `${kbPerSec.toLocaleString()} KB/s` : "Small files",
    };
  }
  return {
    primary: "Calculating…",
    secondary: "Warming up workers",
  };
}

export function ProcessExportScreen() {
  const scanSummary = useWorkspaceStore((s) => s.scanSummary);
  const selectedPaths = useWorkspaceStore((s) => s.selectedPaths);
  const decisions = useWorkspaceStore((s) => s.decisions);
  const updateDecisions = useWorkspaceStore((s) => s.updateDecisions);
  const outputPath = useWorkspaceStore((s) => s.outputPath);
  const setOutputPath = useWorkspaceStore((s) => s.setOutputPath);
  const isScanning = useWorkspaceStore((s) => s.isScanning);
  const isProcessing = useWorkspaceStore((s) => s.isProcessing);
  const isCancelling = useWorkspaceStore((s) => s.isCancelling);
  const progress = useWorkspaceStore((s) => s.progress);
  const exportError = useWorkspaceStore((s) => s.exportError);
  const setExportError = useWorkspaceStore((s) => s.setExportError);
  const resumeFromCheckpoint = useWorkspaceStore((s) => s.resumeFromCheckpoint);
  const setResumeFromCheckpoint = useWorkspaceStore(
    (s) => s.setResumeFromCheckpoint
  );
  const processReport = useWorkspaceStore((s) => s.processReport);
  const setProcessReport = useWorkspaceStore((s) => s.setProcessReport);
  const lastExportParams = useWorkspaceStore((s) => s.lastExportParams);
  const runExport = useWorkspaceStore((s) => s.runExport);
  const cancelExport = useWorkspaceStore((s) => s.cancelExport);
  const resetSession = useWorkspaceStore((s) => s.resetSession);
  const setActiveNav = useWorkspaceStore((s) => s.setActiveNav);

  const [preflight, setPreflight] = useState<PreflightInfo | null>(null);
  const [preflightError, setPreflightError] = useState<string | null>(null);
  const [showAlbumOptions, setShowAlbumOptions] = useState(false);

  const isBusy = isScanning || isProcessing;
  const sourcesStale = areSourcesStale(selectedPaths, scanSummary);

  const resolvedSources = useMemo(
    () => getResolvedSources(scanSummary),
    [scanSummary]
  );

  const decisionsPayload = useMemo(
    () => toDecisionsPayload(decisions),
    [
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
    ]
  );

  useEffect(() => {
    if (!outputPath || isProcessing || !scanSummary || sourcesStale) {
      if (!outputPath) {
        setPreflight(null);
        setPreflightError(null);
      }
      return;
    }

    let cancelled = false;
    setPreflight(null);
    setPreflightError(null);

    checkPreflight({
      sourcePaths: resolvedSources,
      outputPath,
      decisions: decisionsPayload,
    })
      .then((info) => {
        if (cancelled) return;
        setPreflight(info);
        setPreflightError(null);
        if (info.checkpoint) {
          setResumeFromCheckpoint(info.checkpoint.configMatches);
        }
      })
      .catch((err) => {
        console.error("checkPreflight failed:", err);
        if (!cancelled) {
          setPreflight(null);
          setPreflightError(
            err instanceof Error ? err.message : String(err)
          );
        }
      });

    return () => {
      cancelled = true;
    };
  }, [
    scanSummary,
    sourcesStale,
    resolvedSources,
    outputPath,
    isProcessing,
    processReport,
    decisionsPayload,
    setResumeFromCheckpoint,
  ]);

  if (sourcesStale && !isProcessing) {
    return (
      <PageFrame
        title="Export"
        subtitle="Choose a destination folder and layout, then export your restored library."
      >
        <div className="max-w-[460px] mx-auto my-12 text-center space-y-4">
          <AlertTriangle
            className="w-6 h-6 mx-auto text-[var(--warning)]"
            strokeWidth={1.5}
          />
          <div className="ts-section">Sources changed. Analyze again</div>
          <p className="ts-body text-[var(--text-secondary)]">
            Your selected Takeout sources changed after the last scan. Analyze
            them again and confirm your review rules before exporting.
          </p>
          <Button variant="primary" onClick={() => setActiveNav("import")}>
            Go to Sources
          </Button>
        </div>
      </PageFrame>
    );
  }

  if ((!scanSummary || !decisions.approved) && !isProcessing) {
    return (
      <PageFrame
        title="Export"
        subtitle="Choose a destination folder and layout, then export your restored library."
      >
        <div className="max-w-[460px] mx-auto my-12 text-center space-y-4">
          <AlertTriangle
            className="w-6 h-6 mx-auto text-[var(--text-muted)]"
            strokeWidth={1.5}
          />
          <div className="ts-section">Review required before exporting</div>
          <p className="ts-body text-[var(--text-secondary)]">
            {scanSummary
              ? "Confirm your findings and rules in Review to unlock Export."
              : "Add and analyze your Takeout sources first."}
          </p>
          <Button
            variant="primary"
            onClick={() => setActiveNav(scanSummary ? "review" : "import")}
          >
            {scanSummary ? "Go to Review" : "Go to Sources"}
          </Button>
        </div>
      </PageFrame>
    );
  }

  const activeCheckpoint = preflight?.checkpoint ?? null;
  const overlapError = preflight?.overlapError ?? null;
  const archiveFolderWarning =
    !overlapError && hasSourceFileInDestination(resolvedSources, outputPath);

  const willResume = Boolean(
    activeCheckpoint && resumeFromCheckpoint && !overlapError
  );

  const availableBytes = preflight?.availableBytes ?? null;
  const diskSpaceUnknown = preflight !== null && availableBytes === null;
  const hasEnoughSpace =
    preflight !== null &&
    scanSummary !== null &&
    (availableBytes === null ||
      availableBytes >= scanSummary.totalBytes ||
      willResume);

  const canStart =
    Boolean(outputPath) &&
    hasEnoughSpace &&
    !overlapError &&
    !isBusy &&
    !sourcesStale;

  const hasErrors = Boolean(
    processReport && !processReport.cancelled && processReport.errors.length > 0
  );
  const canRetryFailed = Boolean(
    hasErrors &&
      activeCheckpoint?.configMatches &&
      !overlapError &&
      !isBusy &&
      !sourcesStale
  );

  const destFolderName = outputPath ? basename(outputPath) : "";
  const totalMedia = scanSummary
    ? scanSummary.photosFound + scanSummary.videosFound
    : 0;
  const hasZeroAlbums = Boolean(scanSummary && scanSummary.albumsFound === 0);

  async function handlePickOutput() {
    if (isBusy) return;
    setExportError(null);
    const chosen = await open({
      directory: true,
      multiple: false,
      title: "Select destination folder for exported library",
    });
    if (typeof chosen === "string") {
      setOutputPath(chosen);
    }
  }

  async function handleStartExport() {
    if (!scanSummary || !canStart) return;
    await runExport(willResume);
  }

  async function handleRetryFailed() {
    if (!canRetryFailed) return;
    await runExport(true, lastExportParams ?? undefined);
  }

  const albumLabel =
    hasZeroAlbums && !showAlbumOptions
      ? "No albums"
      : ALBUM_MODE_LABELS[decisions.albumMode];

  const settingsSummary = `${OUTPUT_MODE_LABELS[decisions.outputMode]} · ${albumLabel} · ${
    destFolderName || outputPath
  }`;

  if (isProcessing) {
    const isExtracting = Boolean(progress && progress.totalBytes > 0);
    const hasStageProgress = Boolean(progress && progress.total > 0);
    const rawPct = progress
      ? Math.min(100, Math.max(0, progress.percent))
      : 0;
    const formattedPct =
      rawPct > 0 && rawPct < 100
        ? rawPct.toFixed(1)
        : Math.round(rawPct).toString();
    const speedMetric = progress
      ? formatSpeedMetric(progress.mbPerSec, progress.filesPerSec)
      : { primary: "Calculating…" };
    const remainingFiles = progress
      ? Math.max(0, progress.total - progress.current)
      : 0;

    return (
      <PageFrame
        title="Export"
        subtitle="Writing your restored library to the destination folder. Originals are untouched."
        actionBarLeft={
          isCancelling
            ? "Stopping safely… checkpoint is preserved so you can resume later."
            : "Checkpoint is saved continuously. You can pause and resume at any time."
        }
        actionBarRight={
          <Button
            variant="danger"
            size="lg"
            disabled={isCancelling}
            onClick={cancelExport}
          >
            <Square className="w-3.5 h-3.5 fill-current" strokeWidth={1.5} />
            <span>{isCancelling ? "Stopping safely…" : "Cancel"}</span>
          </Button>
        }
      >
        <div className="max-w-[960px] space-y-4" aria-live="polite">
          {/* Primary Stage & Progress Card */}
          <Panel className="space-y-4">
            <div className="flex items-start justify-between gap-4">
              <div className="min-w-0 space-y-1">
                <div className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-[4px] border border-[var(--border)] bg-[var(--surface-3)] ts-caption text-[var(--text-secondary)]">
                  <span
                    className={`w-1.5 h-1.5 rounded-full ${
                      isCancelling
                        ? "bg-[var(--warning)]"
                        : "bg-[var(--success)] animate-pulse"
                    }`}
                  />
                  <span>
                    {isCancelling ? "Stopping safely" : "In progress"}
                  </span>
                </div>
                <h2 className="ts-section text-[var(--text-primary)] truncate pt-0.5">
                  {isCancelling
                    ? "Stopping safely…"
                    : progress?.stage || "Preparing export…"}
                </h2>
              </div>

              {hasStageProgress && (
                <div className="text-right shrink-0">
                  <div className="ts-hero tabular-nums text-[var(--text-primary)]">
                    {formattedPct}%
                  </div>
                  <div className="ts-caption text-[var(--text-muted)]">
                    {isExtracting ? "of estimated work" : "stage progress"}
                  </div>
                </div>
              )}
            </div>

            <div className="space-y-2">
              <ProgressBar
                indeterminate={!hasStageProgress}
                value={rawPct}
                label={progress?.stage || "Export progress"}
              />

              {hasStageProgress && progress && (
                <div className="flex items-center justify-between gap-4 ts-caption tabular-nums text-[var(--text-muted)]">
                  <span>
                    {progress.current.toLocaleString()} of{" "}
                    {progress.total.toLocaleString()} files
                  </span>
                  {isExtracting && (
                    <span>
                      {formatBytes(progress.bytesProcessed)} of{" "}
                      {formatBytes(progress.totalBytes)}
                    </span>
                  )}
                </div>
              )}
            </div>

            <div className="pt-3 border-t border-[var(--border)] flex items-center justify-between gap-3">
              <span className="ts-caption text-[var(--text-muted)] shrink-0">
                {isExtracting ? "Current file" : "Status"}
              </span>
              <span
                className={`${
                  isExtracting ? "font-mono" : ""
                } ts-caption text-[var(--text-secondary)] truncate select-text text-right`}
                title={progress?.currentFile}
              >
                {progress?.currentFile ||
                  "Indexing sources and checking duplicates…"}
              </span>
            </div>
          </Panel>

          {/* Separated 2x2 Metric Containers during Extraction */}
          {isExtracting && progress && (
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div className="rounded-[8px] border border-[var(--border)] bg-[var(--surface-2)] p-4 space-y-1.5">
                <div className="flex items-center justify-between text-[var(--text-muted)]">
                  <span className="ts-caption">Files</span>
                  <Files className="w-3.5 h-3.5" strokeWidth={1.5} />
                </div>
                <div className="flex items-baseline gap-1.5 tabular-nums flex-wrap">
                  <span className="text-[20px] leading-[26px] font-semibold text-[var(--text-primary)]">
                    {progress.current.toLocaleString()}
                  </span>
                  <span className="ts-body text-[var(--text-muted)]">
                    / {progress.total.toLocaleString()}
                  </span>
                </div>
                <div className="ts-caption tabular-nums text-[var(--text-muted)]">
                  {remainingFiles.toLocaleString()}{" "}
                  {remainingFiles === 1 ? "file" : "files"} remaining
                </div>
              </div>

              <div className="rounded-[8px] border border-[var(--border)] bg-[var(--surface-2)] p-4 space-y-1.5">
                <div className="flex items-center justify-between text-[var(--text-muted)]">
                  <span className="ts-caption">Data transferred</span>
                  <HardDrive className="w-3.5 h-3.5" strokeWidth={1.5} />
                </div>
                <div className="flex items-baseline gap-1.5 tabular-nums flex-wrap">
                  <span className="text-[20px] leading-[26px] font-semibold text-[var(--text-primary)]">
                    {formatBytes(progress.bytesProcessed)}
                  </span>
                  <span className="ts-body text-[var(--text-muted)]">
                    / {formatBytes(progress.totalBytes)}
                  </span>
                </div>
                <div className="ts-caption tabular-nums text-[var(--text-muted)]">
                  {formatBytes(
                    Math.max(0, progress.totalBytes - progress.bytesProcessed)
                  )}{" "}
                  left to write
                </div>
              </div>

              <div className="rounded-[8px] border border-[var(--border)] bg-[var(--surface-2)] p-4 space-y-1.5">
                <div className="flex items-center justify-between text-[var(--text-muted)]">
                  <span className="ts-caption">Speed</span>
                  <Gauge className="w-3.5 h-3.5" strokeWidth={1.5} />
                </div>
                <div className="text-[20px] leading-[26px] font-semibold tabular-nums text-[var(--text-primary)]">
                  {speedMetric.primary}
                </div>
                <div className="ts-caption tabular-nums text-[var(--text-muted)]">
                  {speedMetric.secondary ?? "Active throughput"}
                </div>
              </div>

              <div className="rounded-[8px] border border-[var(--border)] bg-[var(--surface-2)] p-4 space-y-1.5">
                <div className="flex items-center justify-between text-[var(--text-muted)]">
                  <span className="ts-caption">Time left</span>
                  <Clock className="w-3.5 h-3.5" strokeWidth={1.5} />
                </div>
                <div className="text-[20px] leading-[26px] font-semibold tabular-nums text-[var(--text-primary)]">
                  {progress.etaSeconds !== null
                    ? formatEta(progress.etaSeconds)
                    : "Estimating…"}
                </div>
                <div className="ts-caption text-[var(--text-muted)]">
                  {progress.etaSeconds !== null
                    ? "Estimated time remaining"
                    : "Measuring export pace"}
                </div>
              </div>
            </div>
          )}

          <div className="ts-caption text-[var(--text-muted)] truncate">
            Settings: {settingsSummary}
          </div>
        </div>
      </PageFrame>
    );
  }

  const blockingReason = !outputPath
    ? "Choose a destination folder to continue."
    : preflightError
    ? `Pre-flight check failed: ${preflightError}`
    : overlapError
    ? overlapError
    : !preflight
    ? "Checking destination folder…"
    : !hasEnoughSpace && availableBytes !== null
    ? `Not enough free disk space (${formatBytes(
        availableBytes
      )} available, ${formatBytes(scanSummary?.totalBytes ?? 0)} needed).`
    : willResume && activeCheckpoint
    ? `Resuming from checkpoint (${activeCheckpoint.completedCount.toLocaleString()} completed files skipped).`
    : `Export ${totalMedia.toLocaleString()} files to ${destFolderName}.`;

  const actionBarRight = processReport?.cancelled ? (
    <>
      <Button variant="ghost" disabled={isBusy} onClick={resetSession}>
        <RotateCcw className="w-4 h-4" strokeWidth={1.5} />
        <span>Start new archive</span>
      </Button>
      <Button
        variant="secondary"
        disabled={isBusy}
        onClick={() => setProcessReport(null)}
      >
        <span>Change settings</span>
      </Button>
      <Button
        variant="primary"
        size="lg"
        data-primary-action="true"
        title={`Resume export (${modKey}Enter)`}
        disabled={!canStart}
        onClick={() => runExport(true)}
      >
        <Play className="w-4 h-4" strokeWidth={1.5} />
        <span>Resume export</span>
      </Button>
    </>
  ) : processReport ? (
    <>
      {hasErrors && (
        <Button
          variant="secondary"
          disabled={!canRetryFailed}
          title={
            canRetryFailed
              ? "Retry failed files using the saved checkpoint"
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
        title={`View summary (${modKey}Enter)`}
        onClick={() => setActiveNav("reports")}
      >
        <span>View summary</span>
        <ArrowRight className="w-4 h-4" strokeWidth={1.5} />
      </Button>
    </>
  ) : (
    <Button
      variant="primary"
      size="lg"
      data-primary-action="true"
      title={`${willResume ? "Resume export" : "Start export"} (${modKey}Enter)`}
      disabled={!canStart}
      onClick={handleStartExport}
    >
      <Play className="w-4 h-4" strokeWidth={1.5} />
      <span>
        {willResume
          ? "Resume export"
          : destFolderName
          ? `Export to ${destFolderName}`
          : "Export"}
      </span>
    </Button>
  );

  return (
    <PageFrame
      title="Export"
      subtitle="Choose where and how to write your restored photo library. Source files stay read-only."
      actionBarLeft={
        processReport?.cancelled
          ? "Paused. Your checkpoint is saved in the destination folder."
          : processReport
          ? hasErrors
            ? `Finished with ${processReport.errors.length} ${
                processReport.errors.length === 1 ? "error" : "errors"
              }.`
            : "Completed. Open Done to view the full summary."
          : blockingReason
      }
      actionBarRight={actionBarRight}
    >
      <div className="max-w-[1160px] space-y-6">
        {exportError && (
          <Banner tone="danger" title="Export failed">
            <span className="font-mono ts-caption break-all">
              {exportError}
            </span>
          </Banner>
        )}

        {processReport?.cancelled && (
          <Banner tone="warning" title="Paused">
            {processReport.exportedCount.toLocaleString()} files were exported
            before pausing. Your progress is saved in a checkpoint so you can
            resume anytime.
          </Banner>
        )}

        {processReport && !processReport.cancelled && (
          <Banner
            tone={hasErrors ? "warning" : "success"}
            title={
              hasErrors
                ? `Finished with ${processReport.errors.length} ${
                    processReport.errors.length === 1 ? "error" : "errors"
                  }`
                : "Completed"
            }
          >
            {(
              processReport.exportedCount + (processReport.resumedCount ?? 0)
            ).toLocaleString()}{" "}
            files are in your library. Change any setting below to start a new
            export, or open Done for details.
          </Banner>
        )}

        <div className="grid grid-cols-1 xl:grid-cols-[minmax(0,1fr)_340px] gap-6 items-start">
          {/* Left Column: Export Configuration */}
          <div className="space-y-6 min-w-0">
            {/* 1. Destination */}
            <section className="space-y-3">
              <h2 className="ts-section">Destination folder</h2>

              <div className="flex items-center gap-2">
                <PathText
                  path={outputPath}
                  placeholder="No destination folder selected"
                  maxLength={72}
                  className="flex-1"
                />
                <Button
                  variant="secondary"
                  disabled={isBusy}
                  onClick={handlePickOutput}
                >
                  <FolderOpen className="w-4 h-4" strokeWidth={1.5} />
                  <span>Choose folder</span>
                </Button>
              </div>

              {overlapError && <Banner tone="danger">{overlapError}</Banner>}

              {archiveFolderWarning && (
                <Banner tone="warning">
                  This folder also holds your Takeout archives. A separate,
                  empty folder is easier to manage.
                </Banner>
              )}
            </section>

            {/* 2. Checkpoint Resume */}
            {activeCheckpoint && !overlapError && (
              <section className="space-y-3">
                <Banner
                  tone={activeCheckpoint.configMatches ? "info" : "warning"}
                  title={`Previous export checkpoint found (${activeCheckpoint.completedCount.toLocaleString()} completed ${
                    activeCheckpoint.completedCount === 1 ? "file" : "files"
                  })`}
                >
                  {activeCheckpoint.configMatches
                    ? "Your settings match the previous run. You can resume to skip files already on disk."
                    : "Your layout, timezone, or review rules changed since the previous run. Starting fresh is recommended."}
                </Banner>

                <RadioGroup<ResumeChoice>
                  name="checkpoint-resume"
                  label="Resume or start fresh"
                  disabled={isBusy}
                  value={resumeFromCheckpoint ? "resume" : "fresh"}
                  onChange={(v) => setResumeFromCheckpoint(v === "resume")}
                  options={[
                    {
                      value: "resume",
                      label: "Resume export",
                      description: `Skip ${activeCheckpoint.completedCount.toLocaleString()} already-exported files and continue where the last run stopped.`,
                    },
                    {
                      value: "fresh",
                      label: "Start fresh",
                      description:
                        "Ignore the saved checkpoint and export all files from the beginning.",
                    },
                  ]}
                />
              </section>
            )}

            {/* 3. Folder Structure */}
            <section className="space-y-3">
              <h2 className="ts-section">Folder structure</h2>
              <RadioGroup<OutputMode>
                name="output-mode"
                label="Output folder structure"
                disabled={isBusy}
                value={decisions.outputMode}
                onChange={(v) => updateDecisions({ outputMode: v })}
                options={[
                  {
                    value: "preserve",
                    label: "Preserve Takeout folders",
                    description:
                      "Keep the original Google Takeout folder structure intact.",
                  },
                  {
                    value: "year_month",
                    label: "Organize by YYYY/MM",
                    description:
                      "Sort chronologically into Year/Month folders plus Unknown Date/.",
                  },
                  {
                    value: "flat",
                    label: "Flat export",
                    description:
                      "Place all media into one folder with collision-safe renaming.",
                  },
                ]}
              />
            </section>

            {/* 4. Album Handling */}
            <section className="space-y-3">
              <div className="flex items-center justify-between gap-2">
                <h2 className="ts-section">
                  Album handling{" "}
                  <abbr
                    title="A hardlink lets the same photo appear inside both your timeline and an Album folder without using extra disk space. Falls back to copying on exFAT/FAT32 drives."
                    className="ts-caption font-normal text-[var(--text-muted)] underline decoration-dotted underline-offset-2 cursor-help ml-1"
                  >
                    What is a hardlink?
                  </abbr>
                </h2>
                {hasZeroAlbums && showAlbumOptions && (
                  <Button
                    variant="ghost"
                    onClick={() => setShowAlbumOptions(false)}
                  >
                    Collapse
                  </Button>
                )}
              </div>

              {hasZeroAlbums && !showAlbumOptions ? (
                <Panel className="flex items-center justify-between gap-4">
                  <div className="ts-body text-[var(--text-secondary)]">
                    No albums found in your scanned sources.
                  </div>
                  <Button
                    variant="ghost"
                    disabled={isBusy}
                    onClick={() => setShowAlbumOptions(true)}
                  >
                    Change
                  </Button>
                </Panel>
              ) : (
                <RadioGroup<AlbumMode>
                  name="album-mode"
                  label="Album handling"
                  disabled={isBusy}
                  value={decisions.albumMode}
                  onChange={(v) => updateDecisions({ albumMode: v })}
                  options={[
                    {
                      value: "keep_separate",
                      label: "Keep albums separate",
                      description:
                        "Store album items in Albums/<Name> (or their original folder).",
                    },
                    {
                      value: "hardlink",
                      label: "Link albums (0 extra space)",
                      description: hardlinkDesc,
                    },
                    {
                      value: "merge",
                      label: "Merge into timeline",
                      description:
                        "Sort album photos into YYYY/MM or flat output with everything else.",
                    },
                    {
                      value: "skip_albums",
                      label: "Skip album folders",
                      description:
                        "Export only main timeline folders and omit album copies.",
                    },
                  ]}
                />
              )}
            </section>
          </div>

          {/* Right Column: Sticky Summary & Pre-flight Checks */}
          <aside className="xl:sticky xl:top-6 space-y-4">
            <Panel className="space-y-4">
              <div className="flex items-center justify-between gap-2">
                <h2 className="ts-section text-[var(--text-primary)]">
                  Export summary
                </h2>
                <ShieldCheck
                  className="w-4 h-4 text-[var(--text-muted)] shrink-0"
                  strokeWidth={1.5}
                />
              </div>

              <dl className="space-y-2.5 ts-caption">
                <div className="flex items-center justify-between gap-3">
                  <dt className="text-[var(--text-muted)]">Media scanned</dt>
                  <dd className="tabular-nums font-medium text-[var(--text-primary)]">
                    {totalMedia.toLocaleString()}{" "}
                    {totalMedia === 1 ? "file" : "files"}
                  </dd>
                </div>

                {scanSummary && (
                  <div className="flex items-center justify-between gap-3">
                    <dt className="text-[var(--text-muted)]">Content size</dt>
                    <dd className="tabular-nums font-medium text-[var(--text-primary)]">
                      {formatBytes(scanSummary.totalBytes)}
                    </dd>
                  </div>
                )}

                <div className="flex items-center justify-between gap-3">
                  <dt className="text-[var(--text-muted)]">Folder layout</dt>
                  <dd className="font-medium text-[var(--text-primary)] text-right truncate">
                    {OUTPUT_MODE_LABELS[decisions.outputMode]}
                  </dd>
                </div>

                <div className="flex items-center justify-between gap-3">
                  <dt className="text-[var(--text-muted)]">Albums</dt>
                  <dd className="font-medium text-[var(--text-primary)] text-right truncate">
                    {albumLabel}
                  </dd>
                </div>

                <div className="flex items-center justify-between gap-3">
                  <dt className="text-[var(--text-muted)]">Destination</dt>
                  <dd
                    className="font-medium text-[var(--text-primary)] text-right truncate max-w-[180px]"
                    title={outputPath || undefined}
                  >
                    {destFolderName || "Not selected"}
                  </dd>
                </div>
              </dl>

              <div className="pt-3 border-t border-[var(--border)] space-y-2.5">
                <div className="ts-caption font-medium text-[var(--text-secondary)]">
                  Pre-flight checks
                </div>

                {!outputPath ? (
                  <p className="ts-caption text-[var(--text-muted)]">
                    Select a destination folder to verify disk space, ExifTool
                    availability, and source isolation.
                  </p>
                ) : preflightError ? (
                  <div className="flex items-start gap-2 ts-caption text-[var(--danger)]">
                    <AlertCircle
                      className="w-4 h-4 shrink-0 mt-0.5"
                      strokeWidth={1.5}
                    />
                    <span className="font-mono break-all">
                      {preflightError}
                    </span>
                  </div>
                ) : preflight && scanSummary ? (
                  <div className="space-y-2">
                    <div className="flex items-start gap-2 ts-caption">
                      {diskSpaceUnknown ? (
                        <AlertTriangle
                          className="w-4 h-4 text-[var(--warning)] shrink-0 mt-0.5"
                          strokeWidth={1.5}
                        />
                      ) : hasEnoughSpace ? (
                        <CheckCircle2
                          className="w-4 h-4 text-[var(--success)] shrink-0 mt-0.5"
                          strokeWidth={1.5}
                        />
                      ) : (
                        <AlertCircle
                          className="w-4 h-4 text-[var(--danger)] shrink-0 mt-0.5"
                          strokeWidth={1.5}
                        />
                      )}
                      <span
                        className={
                          diskSpaceUnknown
                            ? "text-[var(--warning)]"
                            : "text-[var(--text-secondary)]"
                        }
                      >
                        {diskSpaceUnknown
                          ? `Could not verify free space on this drive · make sure at least ${formatBytes(
                              scanSummary.totalBytes
                            )} is available.`
                          : `${formatBytes(availableBytes!)} free · ${formatBytes(
                              scanSummary.totalBytes
                            )} content size`}
                      </span>
                    </div>

                    <div className="flex items-start gap-2 ts-caption">
                      {preflight.exiftoolAvailable ? (
                        <CheckCircle2
                          className="w-4 h-4 text-[var(--success)] shrink-0 mt-0.5"
                          strokeWidth={1.5}
                        />
                      ) : (
                        <AlertTriangle
                          className="w-4 h-4 text-[var(--warning)] shrink-0 mt-0.5"
                          strokeWidth={1.5}
                        />
                      )}
                      <span
                        className={
                          preflight.exiftoolAvailable
                            ? "text-[var(--text-secondary)]"
                            : "text-[var(--warning)]"
                        }
                      >
                        {preflight.exiftoolAvailable
                          ? "ExifTool ready for EXIF, GPS, and QuickTime writes."
                          : "ExifTool not found — metadata writes will fail."}
                      </span>
                    </div>

                    <div className="flex items-start gap-2 ts-caption">
                      {!overlapError ? (
                        <CheckCircle2
                          className="w-4 h-4 text-[var(--success)] shrink-0 mt-0.5"
                          strokeWidth={1.5}
                        />
                      ) : (
                        <AlertCircle
                          className="w-4 h-4 text-[var(--danger)] shrink-0 mt-0.5"
                          strokeWidth={1.5}
                        />
                      )}
                      <span
                        className={
                          !overlapError
                            ? "text-[var(--text-secondary)]"
                            : "text-[var(--danger)]"
                        }
                      >
                        {!overlapError
                          ? "Destination is separate from read-only sources."
                          : "Destination overlaps with a source folder."}
                      </span>
                    </div>
                  </div>
                ) : (
                  <p className="ts-caption text-[var(--text-muted)]">
                    Checking destination folder…
                  </p>
                )}
              </div>
            </Panel>
          </aside>
        </div>
      </div>
    </PageFrame>
  );
}