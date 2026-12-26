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

export interface ReviewDecisions {
  missingDateRule: MissingDateRule;
  duplicateRule: DuplicateRule;
  ambiguousRule: AmbiguousRule;
  approved: boolean;
}

export interface ScanSummary {
  sourcePath: string;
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
}

interface WorkspaceState {
  activeNav: NavSection;
  theme: ThemeId;
  mode: ColorMode;
  scanSummary: ScanSummary | null;
  isScanning: boolean;
  isProcessing: boolean;
  decisions: ReviewDecisions;

  setActiveNav: (nav: NavSection) => void;
  setTheme: (theme: ThemeId) => void;
  toggleMode: () => void;
  setScanSummary: (summary: ScanSummary | null) => void;
  setIsScanning: (val: boolean) => void;
  updateDecisions: (patch: Partial<ReviewDecisions>) => void;
}

export const useWorkspaceStore = create<WorkspaceState>((set) => ({
  activeNav: "overview",
  theme: "mono",
  mode: "dark",
  scanSummary: null,
  isScanning: false,
  isProcessing: false,
  decisions: {
    missingDateRule: "parse_filename",
    duplicateRule: "keep_first",
    ambiguousRule: "skip",
    approved: false,
  },

  setActiveNav: (activeNav) => set({ activeNav }),
  setTheme: (theme) => set({ theme }),
  toggleMode: () =>
    set((s) => ({ mode: s.mode === "dark" ? "light" : "dark" })),
  setScanSummary: (scanSummary) =>
    set((s) => ({
      scanSummary,
      decisions: { ...s.decisions, approved: false },
    })),
  setIsScanning: (isScanning) => set({ isScanning }),
  updateDecisions: (patch) =>
    set((s) => ({
      decisions: { ...s.decisions, ...patch },
    })),
}));