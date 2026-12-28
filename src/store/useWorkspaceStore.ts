import { create } from "zustand";

export type NavSection =
  | "overview"
  | "import"
  | "review"
  | "process"
  | "reports"
  | "settings";

export type ThemeId = "mono" | "stone" | "clay" | "sage";
export type ColorMode = "dark" | "light";

export type MissingDateRule = "parse_filename" | "use_folder_year" | "skip";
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

export interface UpdateInfo {
  hasUpdate: boolean;
  currentVersion: string;
  latestVersion: string;
  changelog: string;
  downloadUrl: string | null;
  releaseUrl: string;
}

interface WorkspaceState {
  activeNav: NavSection;
  theme: ThemeId;
  mode: ColorMode;
  scanSummary: ScanSummary | null;
  isScanning: boolean;
  isProcessing: boolean;
  outputPath: string;
  processReport: ProcessReport | null;
  decisions: ReviewDecisions;
  autoCheckUpdates: boolean;
  updateInfo: UpdateInfo | null;

  setActiveNav: (nav: NavSection) => void;
  setTheme: (theme: ThemeId) => void;
  toggleMode: () => void;
  setScanSummary: (summary: ScanSummary | null) => void;
  setIsScanning: (val: boolean) => void;
  setIsProcessing: (val: boolean) => void;
  setOutputPath: (path: string) => void;
  setProcessReport: (report: ProcessReport | null) => void;
  updateDecisions: (patch: Partial<ReviewDecisions>) => void;
  setAutoCheckUpdates: (enabled: boolean) => void;
  setUpdateInfo: (info: UpdateInfo | null) => void;
}

export const useWorkspaceStore = create<WorkspaceState>((set) => ({
  activeNav: "overview",
  theme: "mono",
  mode: "dark",
  scanSummary: null,
  isScanning: false,
  isProcessing: false,
  outputPath: "",
  processReport: null,
  decisions: {
    timezoneMode: "gps_then_local",
    missingDateRule: "parse_filename",
    duplicateRule: "keep_first",
    ambiguousRule: "skip",
    skipTrash: true,
    writeFavorites: true,
    writePeopleTags: true,
    outputMode: "preserve",
    albumMode: "keep_separate",
    fixWrongExtensions: true,
    skipCorrupted: true,
    suspiciousDateRule: "keep_as_is",
    approved: false,
  },
  autoCheckUpdates: localStorage.getItem("ts_auto_check_updates") !== "false",
  updateInfo: null,

  setActiveNav: (activeNav) => set({ activeNav }),
  setTheme: (theme) => set({ theme }),
  toggleMode: () =>
    set((s) => ({ mode: s.mode === "dark" ? "light" : "dark" })),
  setScanSummary: (scanSummary) =>
    set((s) => ({
      scanSummary,
      processReport: null,
      decisions: { ...s.decisions, approved: false },
    })),
  setIsScanning: (isScanning) => set({ isScanning }),
  setIsProcessing: (isProcessing) => set({ isProcessing }),
  setOutputPath: (outputPath) => set({ outputPath }),
  setProcessReport: (processReport) => set({ processReport }),
  updateDecisions: (patch) =>
    set((s) => ({
      decisions: { ...s.decisions, ...patch },
    })),
  setAutoCheckUpdates: (enabled) => {
    localStorage.setItem("ts_auto_check_updates", String(enabled));
    set({ autoCheckUpdates: enabled });
  },
  setUpdateInfo: (updateInfo) => set({ updateInfo }),
})); 