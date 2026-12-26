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

export type StageStatus = "not_started" | "active" | "complete" | "attention";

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

  setActiveNav: (nav: NavSection) => void;
  setTheme: (theme: ThemeId) => void;
  toggleMode: () => void;
  setScanSummary: (summary: ScanSummary | null) => void;
  setIsScanning: (val: boolean) => void;
}

export const useWorkspaceStore = create<WorkspaceState>((set) => ({
  activeNav: "overview",
  theme: "mono",
  mode: "dark",
  scanSummary: null,
  isScanning: false,
  isProcessing: false,

  setActiveNav: (activeNav) => set({ activeNav }),
  setTheme: (theme) => set({ theme }),
  toggleMode: () =>
    set((s) => ({ mode: s.mode === "dark" ? "light" : "dark" })),
  setScanSummary: (scanSummary) => set({ scanSummary }),
  setIsScanning: (isScanning) => set({ isScanning }),
}));