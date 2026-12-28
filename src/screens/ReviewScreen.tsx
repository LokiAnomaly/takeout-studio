import { useState } from "react";
import {
  CalendarX,
  Copy,
  FileQuestion,
  FileWarning,
  ShieldAlert,
  Trash2,
  Globe,
  Heart,
  Users,
  ChevronDown,
  ChevronUp,
  CheckCircle2,
  FolderOpen,
} from "lucide-react";
import {
  useWorkspaceStore,
  TimezoneMode,
} from "../store/useWorkspaceStore";

export function ReviewScreen() {
  const { scanSummary, decisions, updateDecisions, setActiveNav } =
    useWorkspaceStore();
  const [expandedList, setExpandedList] = useState<string | null>(null);

  if (!scanSummary) {
    return (
      <div className="m-auto max-w-md text-center space-y-4">
        <div className="w-12 h-12 rounded-2xl liquid-glass mx-auto flex items-center justify-center">
          <FolderOpen className="w-5 h-5 text-[var(--text-primary)]" />
        </div>
        <h1 className="text-xl font-semibold tracking-tight">
          No archive analyzed yet
        </h1>
        <p className="text-sm text-[var(--text-secondary)]">
          Import and analyze your Google Takeout folder or archives first to
          review flagged items.
        </p>
        <button
          onClick={() => setActiveNav("import")}
          className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] cursor-pointer"
        >
          Go to Import & Analyze
        </button>
      </div>
    );
  }

  function toggleList(key: string) {
    setExpandedList((prev) => (prev === key ? null : key));
  }

  function handleApprove() {
    updateDecisions({ approved: true });
    setActiveNav("process");
  }

  return (
    <div className="w-full flex-1 flex flex-col justify-between gap-6">
      <div className="space-y-4">
        <div>
          <h1 className="text-xl font-semibold tracking-tight">
            Review & Resolution Rules
          </h1>
          <p className="text-sm text-[var(--text-secondary)] mt-1">
            Inspect flagged items and configure how Takeout Studio should handle
            missing metadata, duplicates, timezones, and file health issues.
          </p>
        </div>

        {/* Timezone Conversion Engine */}
        <div className="liquid-glass rounded-2xl p-5 space-y-3">
          <div className="flex items-center gap-2.5">
            <Globe className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
            <div>
              <div className="text-sm font-semibold">
                Timestamp timezone conversion
              </div>
              <div className="text-xs text-[var(--text-muted)]">
                Google Takeout stores UTC timestamps, while photo viewers expect
                local camera time and EXIF offset tags.
              </div>
            </div>
          </div>

          <div className="grid grid-cols-1 md:grid-cols-3 gap-2.5">
            {(
              [
                {
                  id: "gps_then_local",
                  title: "GPS → Local fallback",
                  desc: "Offline GPS lookup with historical DST; falls back to PC local time. Writes OffsetTimeOriginal.",
                },
                {
                  id: "local",
                  title: "System local timezone",
                  desc: "Convert all Takeout UTC timestamps to this computer's local timezone.",
                },
                {
                  id: "utc",
                  title: "Keep raw UTC (+00:00)",
                  desc: "Write UTC timestamps directly without shifting to local time.",
                },
              ] as { id: TimezoneMode; title: string; desc: string }[]
            ).map((opt) => {
              const active = decisions.timezoneMode === opt.id;
              return (
                <button
                  key={opt.id}
                  onClick={() => updateDecisions({ timezoneMode: opt.id })}
                  className={`text-left p-3.5 rounded-xl border transition-colors cursor-pointer ${
                    active
                      ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                      : "matte-surface hover:bg-[var(--surface-glass-hover)]"
                  }`}
                >
                  <div className="text-xs font-semibold">{opt.title}</div>
                  <div className="text-xs text-[var(--text-muted)] mt-1 leading-relaxed">
                    {opt.desc}
                  </div>
                </button>
              );
            })}
          </div>
        </div>

        {/* 1. Missing Photo Details */}
        <div className="liquid-glass rounded-2xl p-5 space-y-3">
          <div className="flex items-center justify-between gap-4">
            <div className="flex items-center gap-2.5 min-w-0">
              <CalendarX className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
              <div className="min-w-0">
                <div className="text-sm font-semibold">
                  Missing photo details
                </div>
                <div className="text-xs text-[var(--text-muted)]">
                  No matching JSON sidecar found
                  {scanSummary.existingExifCount > 0 &&
                    ` (${scanSummary.existingExifCount.toLocaleString()} already have embedded camera EXIF)`}
                </div>
              </div>
            </div>

            <button
              onClick={() => toggleList("missing")}
              disabled={scanSummary.missingFiles.length === 0}
              className="matte-surface px-3 py-1.5 rounded-lg text-xs font-semibold tabular-nums flex items-center gap-1.5 cursor-pointer disabled:opacity-50 shrink-0"
            >
              <span>{scanSummary.missingDates.toLocaleString()} items</span>
              {scanSummary.missingFiles.length > 0 &&
                (expandedList === "missing" ? (
                  <ChevronUp className="w-3.5 h-3.5" />
                ) : (
                  <ChevronDown className="w-3.5 h-3.5" />
                ))}
            </button>
          </div>

          {expandedList === "missing" && (
            <div className="matte-surface rounded-xl p-3 max-h-40 overflow-y-auto space-y-1 font-mono text-[11px] text-[var(--text-secondary)]">
              {scanSummary.missingFiles.slice(0, 200).map((f) => (
                <div key={f} className="truncate">
                  {f}
                </div>
              ))}
              {scanSummary.missingFiles.length > 200 && (
                <div className="text-[var(--text-muted)] pt-1">
                  ...and {(scanSummary.missingFiles.length - 200).toLocaleString()} more
                </div>
              )}
            </div>
          )}

          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2">
            {[
              { id: "parse_filename", label: "Parse date from filename" },
              { id: "use_folder_year", label: "Fallback to folder year" },
              { id: "keep_as_is", label: "Copy file as-is" },
              { id: "skip", label: "Skip unmatched files" },
            ].map((opt) => (
              <button
                key={opt.id}
                onClick={() =>
                  updateDecisions({ missingDateRule: opt.id as any })
                }
                className={`px-3 py-2 rounded-xl text-xs font-medium border text-left cursor-pointer transition-colors ${
                  decisions.missingDateRule === opt.id
                    ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                    : "matte-surface hover:bg-[var(--surface-glass-hover)]"
                }`}
              >
                {opt.label}
              </button>
            ))}
          </div>
        </div>

        {/* 2. Exact Duplicates */}
        <div className="liquid-glass rounded-2xl p-5 space-y-3">
          <div className="flex items-center justify-between gap-4">
            <div className="flex items-center gap-2.5 min-w-0">
              <Copy className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
              <div className="min-w-0">
                <div className="text-sm font-semibold">
                  Duplicate photos & videos
                </div>
                <div className="text-xs text-[var(--text-muted)]">
                  Exact byte-identical copies detected via BLAKE3 hashing
                </div>
              </div>
            </div>

            <button
              onClick={() => toggleList("duplicates")}
              disabled={scanSummary.duplicateFiles.length === 0}
              className="matte-surface px-3 py-1.5 rounded-lg text-xs font-semibold tabular-nums flex items-center gap-1.5 cursor-pointer disabled:opacity-50 shrink-0"
            >
              <span>
                {scanSummary.possibleDuplicates.toLocaleString()} items
              </span>
              {scanSummary.duplicateFiles.length > 0 &&
                (expandedList === "duplicates" ? (
                  <ChevronUp className="w-3.5 h-3.5" />
                ) : (
                  <ChevronDown className="w-3.5 h-3.5" />
                ))}
            </button>
          </div>

          {expandedList === "duplicates" && (
            <div className="matte-surface rounded-xl p-3 max-h-40 overflow-y-auto space-y-1 font-mono text-[11px] text-[var(--text-secondary)]">
              {scanSummary.duplicateFiles.slice(0, 200).map((f) => (
                <div key={f} className="truncate">
                  {f}
                </div>
              ))}
            </div>
          )}

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            {[
              { id: "keep_first", label: "Keep one copy (remove duplicates)" },
              { id: "keep_all", label: "Keep all duplicate copies" },
            ].map((opt) => (
              <button
                key={opt.id}
                onClick={() =>
                  updateDecisions({ duplicateRule: opt.id as any })
                }
                className={`px-3 py-2 rounded-xl text-xs font-medium border text-left cursor-pointer transition-colors ${
                  decisions.duplicateRule === opt.id
                    ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                    : "matte-surface hover:bg-[var(--surface-glass-hover)]"
                }`}
              >
                {opt.label}
              </button>
            ))}
          </div>
        </div>

        {/* 3. Uncertain Matches */}
        <div className="liquid-glass rounded-2xl p-5 space-y-3">
          <div className="flex items-center justify-between gap-4">
            <div className="flex items-center gap-2.5 min-w-0">
              <FileQuestion className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
              <div className="min-w-0">
                <div className="text-sm font-semibold">
                  Uncertain photo details
                </div>
                <div className="text-xs text-[var(--text-muted)]">
                  Multiple JSON sidecars could belong to the same file
                </div>
              </div>
            </div>

            <button
              onClick={() => toggleList("ambiguous")}
              disabled={scanSummary.ambiguousFiles.length === 0}
              className="matte-surface px-3 py-1.5 rounded-lg text-xs font-semibold tabular-nums flex items-center gap-1.5 cursor-pointer disabled:opacity-50 shrink-0"
            >
              <span>{scanSummary.ambiguousMatches.toLocaleString()} items</span>
              {scanSummary.ambiguousFiles.length > 0 &&
                (expandedList === "ambiguous" ? (
                  <ChevronUp className="w-3.5 h-3.5" />
                ) : (
                  <ChevronDown className="w-3.5 h-3.5" />
                ))}
            </button>
          </div>

          {expandedList === "ambiguous" && (
            <div className="matte-surface rounded-xl p-3 max-h-40 overflow-y-auto space-y-1 font-mono text-[11px] text-[var(--text-secondary)]">
              {scanSummary.ambiguousFiles.slice(0, 200).map((f) => (
                <div key={f} className="truncate">
                  {f}
                </div>
              ))}
            </div>
          )}

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            {[
              { id: "skip", label: "Keep original file as-is (safe)" },
              { id: "use_first_match", label: "Use closest matching sidecar" },
            ].map((opt) => (
              <button
                key={opt.id}
                onClick={() =>
                  updateDecisions({ ambiguousRule: opt.id as any })
                }
                className={`px-3 py-2 rounded-xl text-xs font-medium border text-left cursor-pointer transition-colors ${
                  decisions.ambiguousRule === opt.id
                    ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                    : "matte-surface hover:bg-[var(--surface-glass-hover)]"
                }`}
              >
                {opt.label}
              </button>
            ))}
          </div>
        </div>

        {/* 4. Health Audit & Extra Metadata */}
        <div className="liquid-glass rounded-2xl p-5 space-y-4">
          <div className="text-sm font-semibold">
            File health & metadata options
          </div>

          <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
            {/* Wrong extensions */}
            <label className="matte-surface rounded-xl p-3.5 flex items-start justify-between gap-3 cursor-pointer">
              <div className="flex items-start gap-2.5 min-w-0">
                <FileWarning className="w-4 h-4 text-[var(--text-secondary)] mt-0.5 shrink-0" />
                <div>
                  <div className="text-xs font-semibold">
                    Auto-fix wrong extensions (
                    {scanSummary.wrongExtensionsFound.toLocaleString()})
                  </div>
                  <div className="text-xs text-[var(--text-muted)] mt-0.5">
                    Rename mismatched files (e.g. PNG saved as .JPG) via binary
                    magic bytes
                  </div>
                </div>
              </div>
              <input
                type="checkbox"
                checked={decisions.fixWrongExtensions}
                onChange={(e) =>
                  updateDecisions({ fixWrongExtensions: e.target.checked })
                }
                className="mt-1 accent-[var(--accent)]"
              />
            </label>

            {/* Corrupted files */}
            <label className="matte-surface rounded-xl p-3.5 flex items-start justify-between gap-3 cursor-pointer">
              <div className="flex items-start gap-2.5 min-w-0">
                <ShieldAlert className="w-4 h-4 text-[var(--text-secondary)] mt-0.5 shrink-0" />
                <div>
                  <div className="text-xs font-semibold">
                    Skip corrupted / 0-byte files (
                    {scanSummary.corruptedFilesFound.toLocaleString()})
                  </div>
                  <div className="text-xs text-[var(--text-muted)] mt-0.5">
                    Exclude unreadable or empty files from the exported library
                  </div>
                </div>
              </div>
              <input
                type="checkbox"
                checked={decisions.skipCorrupted}
                onChange={(e) =>
                  updateDecisions({ skipCorrupted: e.target.checked })
                }
                className="mt-1 accent-[var(--accent)]"
              />
            </label>

            {/* Trash */}
            <label className="matte-surface rounded-xl p-3.5 flex items-start justify-between gap-3 cursor-pointer">
              <div className="flex items-start gap-2.5 min-w-0">
                <Trash2 className="w-4 h-4 text-[var(--text-secondary)] mt-0.5 shrink-0" />
                <div>
                  <div className="text-xs font-semibold">
                    Skip Trash / Bin items (
                    {scanSummary.trashFilesFound.toLocaleString()})
                  </div>
                  <div className="text-xs text-[var(--text-muted)] mt-0.5">
                    Ignore items inside Google Photos Trash/Bin folders
                  </div>
                </div>
              </div>
              <input
                type="checkbox"
                checked={decisions.skipTrash}
                onChange={(e) =>
                  updateDecisions({ skipTrash: e.target.checked })
                }
                className="mt-1 accent-[var(--accent)]"
              />
            </label>

            {/* Favorites + People */}
            <div className="matte-surface rounded-xl p-3.5 space-y-2.5">
              <label className="flex items-center justify-between gap-3 cursor-pointer">
                <span className="flex items-center gap-2 text-xs font-semibold">
                  <Heart className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                  Write Favorites (XMP:Rating=5)
                </span>
                <input
                  type="checkbox"
                  checked={decisions.writeFavorites}
                  onChange={(e) =>
                    updateDecisions({ writeFavorites: e.target.checked })
                  }
                  className="accent-[var(--accent)]"
                />
              </label>

              <label className="flex items-center justify-between gap-3 cursor-pointer">
                <span className="flex items-center gap-2 text-xs font-semibold">
                  <Users className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                  Write People tags (XMP:Subject)
                </span>
                <input
                  type="checkbox"
                  checked={decisions.writePeopleTags}
                  onChange={(e) =>
                    updateDecisions({ writePeopleTags: e.target.checked })
                  }
                  className="accent-[var(--accent)]"
                />
              </label>
            </div>
          </div>

          {/* Suspicious timestamps */}
          <div className="pt-2 border-t border-[var(--border-hairline)] space-y-2">
            <div className="flex items-center justify-between text-xs">
              <span className="font-semibold">
                Suspicious timestamps (1970 epoch / future years)
              </span>
              <span className="text-[var(--text-muted)] tabular-nums">
                {scanSummary.suspiciousDatesFound.toLocaleString()} flagged
              </span>
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
              {[
                { id: "keep_as_is", label: "Ignore bad timestamp (safe)" },
                { id: "fallback_filename", label: "Fallback to filename/folder" },
                { id: "write_anyway", label: "Write Takeout timestamp anyway" },
              ].map((opt) => (
                <button
                  key={opt.id}
                  onClick={() =>
                    updateDecisions({ suspiciousDateRule: opt.id as any })
                  }
                  className={`px-3 py-2 rounded-xl text-xs font-medium border text-left cursor-pointer transition-colors ${
                    decisions.suspiciousDateRule === opt.id
                      ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                      : "matte-surface hover:bg-[var(--surface-glass-hover)]"
                  }`}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          </div>
        </div>
      </div>

      {/* Footer */}
      <div className="flex items-center justify-between gap-4 pt-4 border-t border-[var(--border-hairline)]">
        <span className="text-xs text-[var(--text-muted)]">
          Approve your rules to unlock Stage 4 (Process & Export).
        </span>
        <button
          onClick={handleApprove}
          className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] hover:opacity-90 flex items-center gap-2 cursor-pointer shrink-0"
        >
          <CheckCircle2 className="w-4 h-4" />
          <span>Approve decisions & continue</span>
        </button>
      </div>
    </div>
  );
}