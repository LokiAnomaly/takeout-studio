export interface ScanWarning {
  source: string;
  entry: string | null;
  reason: string;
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
  scanWarnings: ScanWarning[];
}