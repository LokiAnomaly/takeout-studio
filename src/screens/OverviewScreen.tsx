import {
  FolderOpen,
  Image,
  Film,
  CheckCircle2,
  AlertTriangle,
  CalendarX,
  Copy,
  FileQuestion,
  FileWarning,
  ShieldAlert,
  Trash2,
  ArrowRight,
} from "lucide-react";
import { useWorkspaceStore } from "../store/useWorkspaceStore";

function formatBytes(bytes: number): string {
  if (bytes === 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.floor(Math.log(bytes) / Math.log(1024));
  return `${(bytes / Math.pow(1024, i)).toFixed(2)} ${units[i]}`;
}

export function OverviewScreen() {
  const { scanSummary, setActiveNav } = useWorkspaceStore();

  if (!scanSummary) {
    return (
      <div className="m-auto max-w-md text-center space-y-4">
        <div className="w-12 h-12 rounded-2xl liquid-glass mx-auto flex items-center justify-center">
          <FolderOpen className="w-5 h-5 text-[var(--text-primary)]" />
        </div>
        <h1 className="text-xl font-semibold tracking-tight">
          No Takeout archive loaded
        </h1>
        <p className="text-sm text-[var(--text-secondary)]">
          Select an extracted Google Photos Takeout folder or multiple{" "}
          <code>.zip</code> archives to scan media files, pair JSON metadata
          across parts, and audit any flagged items before exporting.
        </p>
        <button
          onClick={() => setActiveNav("import")}
          className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] hover:opacity-90 cursor-pointer"
        >
          Import Takeout archive
        </button>
      </div>
    );
  }

  const totalMedia = scanSummary.photosFound + scanSummary.videosFound;
  const corruptedAndSuspicious =
    scanSummary.corruptedFilesFound + scanSummary.suspiciousDatesFound;
  const needsAttention =
    scanSummary.missingDates +
    scanSummary.possibleDuplicates +
    scanSummary.ambiguousMatches +
    scanSummary.wrongExtensionsFound +
    corruptedAndSuspicious;

  const reviewFindings = [
    {
      icon: CalendarX,
      title: "Missing photo details",
      desc:
        scanSummary.existingExifCount > 0
          ? `No matching JSON sidecar (${scanSummary.existingExifCount.toLocaleString()} already have camera EXIF)`
          : "No matching Google info file was found after fuzzy checks",
      count: scanSummary.missingDates,
    },
    {
      icon: Copy,
      title: "Duplicate photos & videos",
      desc: "Exact byte-identical media detected via BLAKE3 hashing",
      count: scanSummary.possibleDuplicates,
    },
    {
      icon: FileQuestion,
      title: "Uncertain photo details",
      desc: "Multiple info files could belong to the same photo",
      count: scanSummary.ambiguousMatches,
    },
    {
      icon: FileWarning,
      title: "Wrong file extensions",
      desc: "Header format disagrees with filename extension (e.g. PNG/HEIC as .JPG)",
      count: scanSummary.wrongExtensionsFound,
    },
    {
      icon: ShieldAlert,
      title: "Corrupted files & suspicious timestamps",
      desc: "0-byte/unreadable files and impossible dates (1970 epoch or future years)",
      count: corruptedAndSuspicious,
    },
    {
      icon: Trash2,
      title: "Trash / Bin items",
      desc: "Deleted Google Photos items found (skipped by default in Review)",
      count: scanSummary.trashFilesFound,
    },
  ];

  return (
    <div className="w-full flex-1 flex flex-col justify-between gap-6">
      <div className="grid grid-cols-1 lg:grid-cols-3 gap-5">
        {/* Left 2 Columns: Summary + Review Findings */}
        <div className="lg:col-span-2 space-y-5">
          <div className="flex items-start justify-between gap-4">
            <div>
              <h1 className="text-xl font-semibold tracking-tight">
                Your archive is ready for review
              </h1>
              <p className="text-sm text-[var(--text-secondary)] mt-1">
                Analysis complete. No files have been modified.
              </p>
            </div>
            <span className="matte-surface px-3 py-1 rounded-full text-xs font-medium shrink-0">
              Analysis complete
            </span>
          </div>

          {/* 4 KPI Cards */}
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
            {[
              {
                label: "Photos found",
                value: scanSummary.photosFound.toLocaleString(),
                icon: Image,
              },
              {
                label: "Videos found",
                value: scanSummary.videosFound.toLocaleString(),
                icon: Film,
              },
              {
                label: "Ready to process",
                value: scanSummary.readyToProcess.toLocaleString(),
                icon: CheckCircle2,
              },
              {
                label: "Needs attention",
                value: needsAttention.toLocaleString(),
                icon: AlertTriangle,
              },
            ].map((stat) => {
              const Icon = stat.icon;
              return (
                <div
                  key={stat.label}
                  className="liquid-glass rounded-2xl p-4 space-y-2.5"
                >
                  <div className="flex items-center justify-between text-xs text-[var(--text-muted)]">
                    <span>{stat.label}</span>
                    <Icon className="w-3.5 h-3.5 shrink-0" />
                  </div>
                  <div className="text-xl font-semibold">{stat.value}</div>
                </div>
              );
            })}
          </div>

          {/* Review Findings Card */}
          <div className="liquid-glass rounded-2xl p-5 space-y-3">
            <div>
              <h2 className="text-sm font-semibold">Review findings</h2>
              <p className="text-xs text-[var(--text-muted)] mt-0.5">
                Items and file health checks that can be configured before
                processing
              </p>
            </div>

            <div className="space-y-2">
              {reviewFindings.map((item) => {
                const Icon = item.icon;
                return (
                  <div
                    key={item.title}
                    className="matte-surface rounded-xl px-4 py-3 flex items-center justify-between gap-4"
                  >
                    <div className="flex items-center gap-3 min-w-0">
                      <Icon className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
                      <div className="min-w-0">
                        <div className="text-xs font-semibold">
                          {item.title}
                        </div>
                        <div className="text-xs text-[var(--text-muted)] truncate">
                          {item.desc}
                        </div>
                      </div>
                    </div>
                    <span className="text-sm font-semibold shrink-0">
                      {item.count.toLocaleString()}
                    </span>
                  </div>
                );
              })}
            </div>
          </div>
        </div>

        {/* Right Column: Imported Archive Details */}
        <div className="liquid-glass rounded-2xl p-5 space-y-5 h-fit">
          <h2 className="text-sm font-semibold">Imported archive</h2>

          <div className="grid grid-cols-2 gap-4">
            <div>
              <div className="text-xs text-[var(--text-muted)]">
                Total media
              </div>
              <div className="text-sm font-semibold mt-0.5">
                {totalMedia.toLocaleString()}
              </div>
            </div>
            <div>
              <div className="text-xs text-[var(--text-muted)]">
                Archive size
              </div>
              <div className="text-sm font-semibold mt-0.5">
                {formatBytes(scanSummary.totalBytes)}
              </div>
            </div>
            <div>
              <div className="text-xs text-[var(--text-muted)]">Albums</div>
              <div className="text-sm font-semibold mt-0.5">
                {scanSummary.albumsFound.toLocaleString()}
              </div>
            </div>
            <div>
              <div className="text-xs text-[var(--text-muted)]">
                JSON sidecars
              </div>
              <div className="text-sm font-semibold mt-0.5">
                {scanSummary.jsonSidecars.toLocaleString()}
              </div>
            </div>
            <div>
              <div className="text-xs text-[var(--text-muted)]">
                Ignored / non-media
              </div>
              <div className="text-sm font-semibold mt-0.5">
                {scanSummary.ignoredFiles.toLocaleString()}
              </div>
            </div>
            <div>
              <div className="text-xs text-[var(--text-muted)]">Source mode</div>
              <div className="text-sm font-semibold mt-0.5">
                {scanSummary.isZipArchive ? "Multi-ZIP" : "Folder"}
              </div>
            </div>
          </div>

          <div className="pt-4 border-t border-[var(--border-hairline)] space-y-1">
            <div className="text-xs text-[var(--text-muted)]">
              {scanSummary.isZipArchive
                ? "Source archives (read-only)"
                : "Source folder (read-only)"}
            </div>
            <div
              className="text-xs font-mono text-[var(--text-secondary)] break-all"
              title={scanSummary.sourcePath}
            >
              {scanSummary.sourcePath}
            </div>
          </div>
        </div>
      </div>

      {/* Unified Next-Step Footer */}
      <div className="flex items-center justify-between gap-4 pt-4 border-t border-[var(--border-hairline)]">
        <span className="text-xs text-[var(--text-muted)]">
          {needsAttention.toLocaleString()} item(s) flagged. Set your resolution
          rules in Review to continue.
        </span>
        <button
          onClick={() => setActiveNav("review")}
          className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] hover:opacity-90 flex items-center gap-2 cursor-pointer shrink-0"
        >
          <span>Continue to Review</span>
          <ArrowRight className="w-4 h-4" />
        </button>
      </div>
    </div>
  );
}