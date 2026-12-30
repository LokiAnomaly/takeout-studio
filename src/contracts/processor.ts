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

export interface CheckpointInfo {
  partialCount?: number;
  completedCount: number;
  configMatches: boolean;
  createdUnix: number;
}

export interface PreflightInfo {
  availableBytes: number | null;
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
  warnings?: string[];
  resumedCount?: number;
  outputPath: string;
  exportedCount: number;
  metadataWritten: number;
  skippedCount: number;
  cancelled: boolean;
  hardlinksCreated: number;
  albumCopiesFallback?: number;
  errors: ProcessErrorItem[];
}