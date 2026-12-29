import { create } from "zustand";
import { invoke } from "@tauri-apps/api/core";
import type { BannerTone } from "../components/ui/Banner";

export type NavSection =
  | "overview"
  | "import"
  | "review"
  | "process"
  | "reports"
  | "settings";

export type ThemeId = "mono" | "stone" | "clay" | "sage";
export type ColorMode = "dark" | "light";

export type MissingDateRule =
  | "parse_filename"
  | "use_folder_year"
  | "keep_as_is"
  | "skip";
export type DuplicateRule = "keep_first" | "keep_all";
export type AmbiguousRule = "skip" | "use_first_match";
export type OutputMode = "preserve" | "year_month" | "flat";
export type AlbumMode = "keep_separate" | "hardlink" | "merge" | "skip_albums";
export type TimezoneMode = "gps_then_local" | "local" | "utc";
export type SuspiciousDateRule =
  | "keep_as_is"
  | "fallback_filename"
  | "write_anyway";

export interface ReviewDecisions {
  missingDateRule: MissingDateRule;
  duplicateRule: DuplicateRule;
  ambiguousRule: AmbiguousRule;
  skipTrash: boolean;
  writeFavorites: boolean;
  writePeopleTags: boolean;
  outputMode: OutputMode;
  albumMode: AlbumMode;
  fixWrongExtensions: boolean;
  skipCorrupted: boolean;
  suspiciousDateRule: SuspiciousDateRule;
  approved: boolean;
  timezoneMode: TimezoneMode;
}

export type ExportDecisionsPayload = Omit<ReviewDecisions, "approved">;

export interface ScanSummary {
  sourcePath: string;
  sourcePaths: string[];
  isZipArchive: boolean;
  totalBytes: number;
  photosFound: number;
  videosFound: number;
  jsonSidecars: number;
  albumsFound: number;
  ignoredFiles: number;
  readyToProcess: number;
  missingDates: number;
  possibleDuplicates: number;
  ambiguousMatches: number;
  trashFilesFound: number;
  existingExifCount: number;
  corruptedFilesFound: number;
  suspiciousDatesFound: number;
  wrongExtensionsFound: number;
  missingFiles: string[];
  duplicateFiles: string[];
  ambiguousFiles: string[];
  trashFiles: string[];
  existingExifFiles: string[];
  corruptedFiles: string[];
  suspiciousDateFiles: string[];
  wrongExtensionFiles: string[];
  sourceMode: string;
}

export interface CheckpointInfo {
  completedCount: number;
  configMatches: boolean;
  createdUnix: number;
}

export interface PreflightInfo {
  availableBytes: number;
  exiftoolAvailable: boolean;
  checkpoint: CheckpointInfo | null;
  overlapError: string | null;
}

export interface ProcessProgress {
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

export interface ProcessErrorItem {
  file: string;
  reason: string;
}

export interface ProcessReport {
  resumedCount?: number;
  outputPath: string;
  exportedCount: number;
  metadataWritten: number;
  skippedCount: number;
  cancelled: boolean;
  hardlinksCreated: number;
  errors: ProcessErrorItem[];
}

export interface LastExportParams {
  sourcePaths: string[];
  outputPath: string;
  decisions: ExportDecisionsPayload;
}

export interface UpdateInfo {
  hasUpdate: boolean;
  currentVersion: string;
  latestVersion: string;
  changelog: string;
  downloadUrl: string | null;
  releaseUrl: string;
}

export interface ToastMessage {
  tone: BannerTone;
  title: string;
  description?: string;
  actionLabel?: string;
  actionNav?: NavSection;
}

// --- Safe localStorage helpers (never persist approved, scanSummary, or reports) ---
const LS_KEYS = {
  theme: "ts_theme",
  mode: "ts_mode",
  outputPath: "ts_output_path",
  outputMode: "ts_output_mode",
  albumMode: "ts_album_mode",
  timezoneMode: "ts_timezone_mode",
  autoCheckUpdates: "ts_auto_check_updates",
} as const;

function readStorage(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeStorage(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Ignore storage quota / privacy mode errors
  }
}

function readEnum<T extends string>(
  key: string,
  allowed: readonly T[],
  fallback: T
): T {
  const raw = readStorage(key);
  return raw && (allowed as readonly string[]).includes(raw)
    ? (raw as T)
    : fallback;
}

const initialTheme = readEnum<ThemeId>(
  LS_KEYS.theme,
  ["mono", "stone", "clay", "sage"],
  "mono"
);
const initialMode = readEnum<ColorMode>(
  LS_KEYS.mode,
  ["dark", "light"],
  "dark"
);
const initialOutputPath = readStorage(LS_KEYS.outputPath) ?? "";
const initialOutputMode = readEnum<OutputMode>(
  LS_KEYS.outputMode,
  ["preserve", "year_month", "flat"],
  "preserve"
);
const initialAlbumMode = readEnum<AlbumMode>(
  LS_KEYS.albumMode,
  ["keep_separate", "hardlink", "merge", "skip_albums"],
  "keep_separate"
);
const initialTimezoneMode = readEnum<TimezoneMode>(
  LS_KEYS.timezoneMode,
  ["gps_then_local", "local", "utc"],
  "gps_then_local"
);

const isWindowsEnv =
  typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);

export function normalizePathForCompare(raw: string): string {
  let norm = raw.trim().replace(/\\/g, "/");
  if (norm.length > 1 && !/^[a-zA-Z]:\/$/.test(norm)) {
    norm = norm.replace(/\/+$/, "");
  }
  if (isWindowsEnv || /^[a-zA-Z]:\//.test(norm)) {
    norm = norm.toLowerCase();
  }
  return norm;
}

export function getResolvedSources(scanSummary: ScanSummary | null): string[] {
  if (!scanSummary) return [];
  return scanSummary.sourcePaths && scanSummary.sourcePaths.length > 0
    ? scanSummary.sourcePaths
    : [scanSummary.sourcePath];
}

export function areSourcesStale(
  selectedPaths: string[],
  scanSummary: ScanSummary | null
): boolean {
  if (!scanSummary) return false;
  const scanned = getResolvedSources(scanSummary);
  if (selectedPaths.length !== scanned.length) return true;
  const scannedSet = new Set(scanned.map(normalizePathForCompare));
  return selectedPaths.some((p) => !scannedSet.has(normalizePathForCompare(p)));
}

export function toDecisionsPayload(
  decisions: ReviewDecisions
): ExportDecisionsPayload {
  return {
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
}

interface WorkspaceState {
  activeNav: NavSection;
  theme: ThemeId;
  mode: ColorMode;

  selectedPaths: string[];
  scanSummary: ScanSummary | null;
  isScanning: boolean;
  scanError: string | null;

  isProcessing: boolean;
  isCancelling: boolean;
  progress: ProcessProgress | null;
  exportError: string | null;
  outputPath: string;
  resumeFromCheckpoint: boolean;
  processReport: ProcessReport | null;
  lastExportParams: LastExportParams | null;

  unseenDoneBadge: boolean;
  toast: ToastMessage | null;

  decisions: ReviewDecisions;
  autoCheckUpdates: boolean;
  updateInfo: UpdateInfo | null;

  setActiveNav: (nav: NavSection) => void;
  setTheme: (theme: ThemeId) => void;
  toggleMode: () => void;

  setSelectedPaths: (paths: string[]) => void;
  addSelectedPaths: (incoming: string[]) => void;
  removeSelectedPath: (target: string) => void;
  clearSelectedPaths: () => void;
  setScanSummary: (summary: ScanSummary | null) => void;
  setIsScanning: (val: boolean) => void;
  setScanError: (err: string | null) => void;
  runScan: () => Promise<void>;

  setIsProcessing: (val: boolean) => void;
  setIsCancelling: (val: boolean) => void;
  setProgress: (progress: ProcessProgress | null) => void;
  setExportError: (err: string | null) => void;
  setOutputPath: (path: string) => void;
  setResumeFromCheckpoint: (val: boolean) => void;
  setProcessReport: (report: ProcessReport | null) => void;
  runExport: (
    resume: boolean,
    override?: LastExportParams
  ) => Promise<void>;
  cancelExport: () => Promise<void>;
  resetSession: () => void;

  showToast: (toast: ToastMessage) => void;
  dismissToast: () => void;
  clearUnseenDoneBadge: () => void;

  updateDecisions: (patch: Partial<ReviewDecisions>) => void;
  setAutoCheckUpdates: (enabled: boolean) => void;
  setUpdateInfo: (info: UpdateInfo | null) => void;
}

export const useWorkspaceStore = create<WorkspaceState>((set, get) => ({
  activeNav: "import",
  theme: initialTheme,
  mode: initialMode,

  selectedPaths: [],
  scanSummary: null,
  isScanning: false,
  scanError: null,

  isProcessing: false,
  isCancelling: false,
  progress: null,
  exportError: null,
  outputPath: initialOutputPath,
  resumeFromCheckpoint: true,
  processReport: null,
  lastExportParams: null,

  unseenDoneBadge: false,
  toast: null,

  decisions: {
    timezoneMode: initialTimezoneMode,
    missingDateRule: "parse_filename",
    duplicateRule: "keep_first",
    ambiguousRule: "skip",
    skipTrash: true,
    writeFavorites: true,
    writePeopleTags: true,
    outputMode: initialOutputMode,
    albumMode: initialAlbumMode,
    fixWrongExtensions: true,
    skipCorrupted: true,
    suspiciousDateRule: "keep_as_is",
    approved: false,
  },
  autoCheckUpdates: readStorage(LS_KEYS.autoCheckUpdates) !== "false",
  updateInfo: null,

  setActiveNav: (activeNav) =>
    set((s) => ({
      activeNav,
      unseenDoneBadge:
        activeNav === "reports" || activeNav === "process"
          ? false
          : s.unseenDoneBadge,
    })),

  setTheme: (theme) => {
    writeStorage(LS_KEYS.theme, theme);
    set({ theme });
  },

  toggleMode: () =>
    set((s) => {
      const next: ColorMode = s.mode === "dark" ? "light" : "dark";
      writeStorage(LS_KEYS.mode, next);
      return { mode: next };
    }),

  setSelectedPaths: (paths) =>
    set((s) => {
      if (s.isScanning || s.isProcessing) return s;
      const stale = areSourcesStale(paths, s.scanSummary);
      return {
        selectedPaths: paths,
        scanError: null,
        processReport: stale ? null : s.processReport,
        decisions: stale ? { ...s.decisions, approved: false } : s.decisions,
      };
    }),

  addSelectedPaths: (incoming) =>
    set((s) => {
      if (s.isScanning || s.isProcessing) return s;
      const existing = new Set(s.selectedPaths.map(normalizePathForCompare));
      const next = [...s.selectedPaths];
      for (const item of incoming) {
        const key = normalizePathForCompare(item);
        if (key && !existing.has(key)) {
          existing.add(key);
          next.push(item);
        }
      }
      const stale = areSourcesStale(next, s.scanSummary);
      return {
        selectedPaths: next,
        scanError: null,
        processReport: stale ? null : s.processReport,
        decisions: stale ? { ...s.decisions, approved: false } : s.decisions,
      };
    }),

  removeSelectedPath: (target) =>
    set((s) => {
      if (s.isScanning || s.isProcessing) return s;
      const next = s.selectedPaths.filter((p) => p !== target);
      const stale = areSourcesStale(next, s.scanSummary);
      return {
        selectedPaths: next,
        scanError: null,
        processReport: stale ? null : s.processReport,
        decisions: stale ? { ...s.decisions, approved: false } : s.decisions,
      };
    }),

  clearSelectedPaths: () =>
    set((s) => {
      if (s.isScanning || s.isProcessing) return s;
      const hadScan = s.scanSummary !== null;
      return {
        selectedPaths: [],
        scanError: null,
        processReport: hadScan ? null : s.processReport,
        decisions: hadScan
          ? { ...s.decisions, approved: false }
          : s.decisions,
      };
    }),

  setScanSummary: (scanSummary) =>
    set((s) => ({
      scanSummary,
      selectedPaths: scanSummary
        ? getResolvedSources(scanSummary)
        : s.selectedPaths,
      processReport: null,
      exportError: null,
      progress: null,
      decisions: { ...s.decisions, approved: false },
    })),

  setIsScanning: (isScanning) => set({ isScanning }),
  setScanError: (scanError) => set({ scanError }),

  runScan: async () => {
    const { selectedPaths, isScanning, isProcessing } = get();
    if (selectedPaths.length === 0 || isScanning || isProcessing) return;

    const pathsToScan = [...selectedPaths];
    set({ isScanning: true, scanError: null });

    try {
      const summary = await invoke<ScanSummary>("scan_takeout", {
        paths: pathsToScan,
      });
      set((s) => ({
        scanSummary: summary,
        selectedPaths:
          summary.sourcePaths && summary.sourcePaths.length > 0
            ? summary.sourcePaths
            : pathsToScan,
        processReport: null,
        exportError: null,
        progress: null,
        lastExportParams: null,
        decisions: { ...s.decisions, approved: false },
        isScanning: false,
      }));
    } catch (err) {
      set({
        scanError:
          typeof err === "string"
            ? err
            : err instanceof Error
            ? err.message
            : "Archive scan failed.",
        isScanning: false,
      });
    }
  },

  setIsProcessing: (isProcessing) => set({ isProcessing }),
  setIsCancelling: (isCancelling) => set({ isCancelling }),
  setProgress: (progress) => set({ progress }),
  setExportError: (exportError) => set({ exportError }),

  setOutputPath: (outputPath) =>
    set((s) => {
      if (s.isProcessing) return s;
      writeStorage(LS_KEYS.outputPath, outputPath);
      const changed = outputPath !== s.outputPath;
      return {
        outputPath,
        exportError: null,
        processReport: changed ? null : s.processReport,
      };
    }),

  setResumeFromCheckpoint: (resumeFromCheckpoint) =>
    set((s) => {
      if (s.isProcessing) return s;
      return { resumeFromCheckpoint };
    }),

  setProcessReport: (processReport) => set({ processReport }),

  runExport: async (resume, override) => {
    const state = get();
    if (state.isProcessing || state.isScanning) return;

    const params: LastExportParams | null = override
      ? override
      : state.scanSummary && state.outputPath
      ? {
          sourcePaths: getResolvedSources(state.scanSummary),
          outputPath: state.outputPath,
          decisions: toDecisionsPayload(state.decisions),
        }
      : null;

    if (!params) return;

    set({
      exportError: null,
      progress: null,
      processReport: null,
      isCancelling: false,
      isProcessing: true,
      unseenDoneBadge: false,
      lastExportParams: params,
    });

    try {
      const report = await invoke<ProcessReport>("start_export", {
        sourcePaths: params.sourcePaths,
        outputPath: params.outputPath,
        decisions: params.decisions,
        resume,
      });

      const currentNav = get().activeNav;
      const awayFromExport =
        currentNav !== "process" && currentNav !== "reports";

      const totalInLib = report.exportedCount + (report.resumedCount ?? 0);
      const finishToast: ToastMessage | null = awayFromExport
        ? report.cancelled
          ? {
              tone: "warning",
              title: "Export paused",
              description: `${totalInLib.toLocaleString()} files saved before pausing.`,
              actionLabel: "Open Export",
              actionNav: "process",
            }
          : report.errors.length > 0
          ? {
              tone: "warning",
              title: `Finished with ${report.errors.length} ${
                report.errors.length === 1 ? "error" : "errors"
              }`,
              description: `${totalInLib.toLocaleString()} files are in your library.`,
              actionLabel: "View summary",
              actionNav: "reports",
            }
          : {
              tone: "success",
              title: "Export completed",
              description: `${totalInLib.toLocaleString()} files are in your library.`,
              actionLabel: "View summary",
              actionNav: "reports",
            }
        : null;

      set({
        processReport: report,
        isProcessing: false,
        isCancelling: false,
        unseenDoneBadge: awayFromExport,
        toast: finishToast ?? get().toast,
      });
    } catch (err) {
      const msg =
        typeof err === "string"
          ? err
          : err instanceof Error
          ? err.message
          : "Export failed.";
      const currentNav = get().activeNav;
      const awayFromExport = currentNav !== "process";

      set({
        exportError: msg,
        isProcessing: false,
        isCancelling: false,
        toast: awayFromExport
          ? {
              tone: "danger",
              title: "Export failed",
              description: msg,
              actionLabel: "Open Export",
              actionNav: "process",
            }
          : get().toast,
      });
    }
  },

  cancelExport: async () => {
    const { isProcessing, isCancelling } = get();
    if (!isProcessing || isCancelling) return;
    set({ isCancelling: true });
    try {
      await invoke("cancel_export");
    } catch (err) {
      set({
        isCancelling: false,
        exportError:
          typeof err === "string" ? err : "Failed to cancel export.",
      });
    }
  },

  resetSession: () =>
    set((s) => {
      if (s.isScanning || s.isProcessing) return s;
      return {
        selectedPaths: [],
        scanSummary: null,
        scanError: null,
        processReport: null,
        progress: null,
        exportError: null,
        isCancelling: false,
        resumeFromCheckpoint: true,
        lastExportParams: null,
        unseenDoneBadge: false,
        decisions: { ...s.decisions, approved: false },
        activeNav: "import",
      };
    }),

  showToast: (toast) => set({ toast }),
  dismissToast: () => set({ toast: null }),
  clearUnseenDoneBadge: () => set({ unseenDoneBadge: false }),

  updateDecisions: (patch) =>
    set((s) => {
      if (s.isScanning || s.isProcessing) return s;
      if (patch.outputMode) writeStorage(LS_KEYS.outputMode, patch.outputMode);
      if (patch.albumMode) writeStorage(LS_KEYS.albumMode, patch.albumMode);
      if (patch.timezoneMode) {
        writeStorage(LS_KEYS.timezoneMode, patch.timezoneMode);
      }
      const changedKeys = (
        Object.keys(patch) as (keyof ReviewDecisions)[]
      ).filter((k) => patch[k] !== s.decisions[k]);
      const nonApprovalChanged = changedKeys.some((k) => k !== "approved");
      return {
        decisions: { ...s.decisions, ...patch },
        processReport: nonApprovalChanged ? null : s.processReport,
      };
    }),

  setAutoCheckUpdates: (enabled) => {
    writeStorage(LS_KEYS.autoCheckUpdates, String(enabled));
    set({ autoCheckUpdates: enabled });
  },
  setUpdateInfo: (updateInfo) => set({ updateInfo }),
}));