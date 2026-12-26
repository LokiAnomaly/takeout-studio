import {
  FolderOpen,
  Image,
  Film,
  CheckCircle2,
  AlertTriangle,
  ArrowRight,
  Copy,
  CalendarX,
  FileQuestion,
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
          Select an extracted Google Photos Takeout folder to scan media files,
          pair JSON metadata, and review any flagged items before writing to a
          new output directory.
        </p>
        <button
          onClick={() => setActiveNav("import")}
          className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] hover:opacity-90 transition-opacity cursor-pointer"
        >
          Import Takeout folder
        </button>
      </div>
    );
  }

  const totalAttention =
    scanSummary.missingDates +
    scanSummary.possibleDuplicates +
    scanSummary.ambiguousMatches;

  return (
    <div className="w-full flex-1 flex flex-col justify-between gap-6">
      <div className="w-full grid grid-cols-1 lg:grid-cols-3 gap-5">
        {/* Main Left 2 Columns */}
        <div className="lg:col-span-2 space-y-5">
          <div className="flex items-start justify-between gap-4">
            <div>
              <h1 className="text-xl font-semibold tracking-tight">
                Your archive is ready for review
              </h1>
              <p className="text-sm text-[var(--text-secondary)] mt-0.5">
                Analysis complete. No files have been modified.
              </p>
            </div>
            <span className="liquid-glass px-3 py-1 rounded-full text-xs font-medium shrink-0">
              Analysis complete
            </span>
          </div>

          {/* 4 Summary Metrics */}
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
            {[
              { label: "Photos found", value: scanSummary.photosFound, icon: Image },
              { label: "Videos found", value: scanSummary.videosFound, icon: Film },
              {
                label: "Ready to process",
                value: scanSummary.readyToProcess,
                icon: CheckCircle2,
              },
              {
                label: "Needs attention",
                value: totalAttention,
                icon: AlertTriangle,
              },
            ].map(({ label, value, icon: Icon }) => (
              <div key={label} className="liquid-glass rounded-xl p-4">
                <div className="flex items-center justify-between text-xs text-[var(--text-muted)]">
                  <span>{label}</span>
                  <Icon className="w-3.5 h-3.5" />
                </div>
                <div className="text-xl font-semibold mt-2">
                  {value.toLocaleString()}
                </div>
              </div>
            ))}
          </div>

          {/* Review Findings */}
          <div className="liquid-glass rounded-2xl p-5 space-y-3">
            <div>
              <h2 className="text-sm font-semibold">Review findings</h2>
              <p className="text-xs text-[var(--text-muted)]">
                Items that need a decision before processing
              </p>
            </div>

            <div className="space-y-2 pt-1">
              {[
                {
                  icon: CalendarX,
                  title: "Missing photo details",
                  desc: "No matching Google info file was found after fuzzy checks",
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
              ].map(({ icon: Icon, title, desc, count }) => (
                <div
                  key={title}
                  className="matte-surface rounded-xl px-4 py-3 flex items-center justify-between gap-4"
                >
                  <div className="flex items-center gap-3 min-w-0">
                    <Icon className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
                    <div className="min-w-0">
                      <div className="text-sm font-medium">{title}</div>
                      <div className="text-xs text-[var(--text-muted)] truncate">
                        {desc}
                      </div>
                    </div>
                  </div>
                  <span className="text-sm font-semibold shrink-0">
                    {count.toLocaleString()}
                  </span>
                </div>
              ))}
            </div>
          </div>
        </div>

        {/* Right Rail: Archive Summary */}
        <aside className="liquid-glass rounded-2xl p-5 space-y-4 h-fit">
          <div className="text-sm font-semibold">Imported archive</div>

          <div className="grid grid-cols-2 gap-3 text-xs">
            <div>
              <div className="text-[var(--text-muted)]">Total media</div>
              <div className="text-sm font-semibold mt-0.5">
                {(
                  scanSummary.photosFound + scanSummary.videosFound
                ).toLocaleString()}
              </div>
            </div>
            <div>
              <div className="text-[var(--text-muted)]">Archive size</div>
              <div className="text-sm font-semibold mt-0.5">
                {formatBytes(scanSummary.totalBytes)}
              </div>
            </div>
            <div>
              <div className="text-[var(--text-muted)]">Albums</div>
              <div className="text-sm font-semibold mt-0.5">
                {scanSummary.albumsFound.toLocaleString()}
              </div>
            </div>
            <div>
              <div className="text-[var(--text-muted)]">JSON sidecars</div>
              <div className="text-sm font-semibold mt-0.5">
                {scanSummary.jsonSidecars.toLocaleString()}
              </div>
            </div>
            <div>
              <div className="text-[var(--text-muted)]">
                Ignored / non-media
              </div>
              <div className="text-sm font-semibold mt-0.5">
                {scanSummary.ignoredFiles.toLocaleString()}
              </div>
            </div>
          </div>

          <div className="pt-3 border-t border-[var(--border-hairline)]">
            <div className="text-xs text-[var(--text-muted)] mb-1">
              Source folder (read-only)
            </div>
            <div
              className="text-xs font-mono text-[var(--text-secondary)] break-all"
              title={scanSummary.sourcePath}
            >
              {scanSummary.sourcePath}
            </div>
          </div>
        </aside>
      </div>

      {/* Unified Next-Step Footer */}
      <div className="flex items-center justify-between gap-4 pt-4 border-t border-[var(--border-hairline)]">
        <span className="text-xs text-[var(--text-muted)]">
          {totalAttention > 0
            ? `${totalAttention.toLocaleString()} item(s) flagged. Set your resolution rules in Review to continue.`
            : "No flagged items detected. Confirm your rules in Review to unlock export."}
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