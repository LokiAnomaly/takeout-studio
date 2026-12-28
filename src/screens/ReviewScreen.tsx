import { useState } from "react";
import {
  CalendarX,
  Copy,
  FileQuestion,
  CheckCircle2,
  ArrowRight,
  FolderOpen,
  Info,
  Trash2,
  Camera,
  Star,
  Users,
  FileWarning,
  ShieldAlert,
} from "lucide-react";
import {
  useWorkspaceStore,
  MissingDateRule,
  DuplicateRule,
  AmbiguousRule,
  SuspiciousDateRule,
} from "../store/useWorkspaceStore";

type InfoSection =
  | "missing"
  | "duplicates"
  | "ambiguous"
  | "trash"
  | "extensions"
  | "audit";

export function ReviewScreen() {
  const { scanSummary, decisions, updateDecisions, setActiveNav } =
    useWorkspaceStore();

  const [openInfo, setOpenInfo] = useState<Record<InfoSection, boolean>>({
    missing: false,
    duplicates: false,
    ambiguous: false,
    trash: false,
    extensions: false,
    audit: false,
  });

  const [openFiles, setOpenFiles] = useState<Record<InfoSection, boolean>>({
    missing: false,
    duplicates: false,
    ambiguous: false,
    trash: false,
    extensions: false,
    audit: false,
  });

  const [showExifFiles, setShowExifFiles] = useState(false);

  function toggleInfo(section: InfoSection) {
    setOpenInfo((prev) => ({ ...prev, [section]: !prev[section] }));
  }

  function toggleFiles(section: InfoSection) {
    setOpenFiles((prev) => ({ ...prev, [section]: !prev[section] }));
  }

  if (!scanSummary) {
    return (
      <div className="m-auto max-w-md text-center space-y-4">
        <div className="w-12 h-12 rounded-2xl liquid-glass mx-auto flex items-center justify-center">
          <FolderOpen className="w-5 h-5 text-[var(--text-primary)]" />
        </div>
        <h1 className="text-xl font-semibold tracking-tight">
          Nothing to review yet
        </h1>
        <p className="text-sm text-[var(--text-secondary)]">
          Import and analyze a Google Photos Takeout folder or ZIP archive first
          to inspect missing metadata, duplicates, and audit findings.
        </p>
        <button
          onClick={() => setActiveNav("import")}
          className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] hover:opacity-90 cursor-pointer"
        >
          Go to Import & Analyze
        </button>
      </div>
    );
  }

  function handleApprove() {
    updateDecisions({ approved: true });
    setActiveNav("process");
  }

  const totalAuditItems =
    scanSummary.corruptedFilesFound + scanSummary.suspiciousDatesFound;

  return (
    <div className="w-full flex-1 flex flex-col justify-between gap-6">
      <div className="space-y-5">
        <div className="flex items-start justify-between gap-4">
          <div>
            <h1 className="text-xl font-semibold tracking-tight">
              Review & Resolution Rules
            </h1>
            <p className="text-sm text-[var(--text-secondary)] mt-1">
              Choose how Takeout Studio should handle flagged items, file
              repairs, and metadata enrichment during export. Your sources
              remain untouched.
            </p>
          </div>

          {decisions.approved && (
            <span className="liquid-glass px-3 py-1 rounded-full text-xs font-medium flex items-center gap-1.5 shrink-0">
              <CheckCircle2 className="w-3.5 h-3.5" />
              Decisions approved
            </span>
          )}
        </div>

        {/* Category 1: Missing Metadata */}
        <div className="liquid-glass rounded-2xl p-5 space-y-4">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-3">
              <CalendarX className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
              <div>
                <div className="flex items-center gap-2">
                  <h2 className="text-sm font-semibold">
                    Missing photo details
                  </h2>
                  <button
                    onClick={() => toggleInfo("missing")}
                    aria-label="More info about missing photo details"
                    title="Why does this happen?"
                    className={`p-1 rounded-md transition-colors cursor-pointer ${
                      openInfo.missing
                        ? "bg-[var(--accent-soft)] text-[var(--text-primary)]"
                        : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    <Info className="w-3.5 h-3.5" />
                  </button>
                </div>
                <p className="text-xs text-[var(--text-muted)]">
                  No matching Google info file was found for these items.
                </p>
              </div>
            </div>

            <button
              onClick={() => toggleFiles("missing")}
              disabled={scanSummary.missingFiles.length === 0}
              className="matte-surface px-2.5 py-1 rounded-lg text-xs font-semibold shrink-0 cursor-pointer disabled:opacity-50"
            >
              {scanSummary.missingDates.toLocaleString()} items{" "}
              {scanSummary.missingFiles.length > 0 &&
                (openFiles.missing ? "▲" : "▼")}
            </button>
          </div>

          {/* Existing Camera EXIF Reassurance Banner */}
          {scanSummary.existingExifCount > 0 && (
            <div className="matte-surface rounded-xl p-3 space-y-2">
              <div className="flex items-center justify-between gap-2 text-xs">
                <div className="flex items-center gap-2 text-[var(--text-secondary)]">
                  <Camera className="w-3.5 h-3.5 text-[var(--accent)] shrink-0" />
                  <span>
                    <strong className="text-[var(--text-primary)]">
                      {scanSummary.existingExifCount.toLocaleString()}
                    </strong>{" "}
                    of these already contain valid embedded camera EXIF dates.
                  </span>
                </div>
                <button
                  onClick={() => setShowExifFiles((v) => !v)}
                  className="text-[11px] text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer shrink-0"
                >
                  {showExifFiles ? "Hide list ▲" : "View list ▼"}
                </button>
              </div>

              {showExifFiles && (
                <div className="max-h-36 overflow-y-auto pt-1 border-t border-[var(--border-hairline)]">
                  <ul className="space-y-1 text-xs font-mono text-[var(--text-muted)]">
                    {scanSummary.existingExifFiles.map((file) => (
                      <li key={file} className="truncate" title={file}>
                        {file}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </div>
          )}

          {openInfo.missing && (
            <div className="matte-surface rounded-xl p-3.5 text-xs text-[var(--text-secondary)] leading-relaxed space-y-1">
              <p>
                Google Takeout stores dates, locations, and descriptions in
                separate{" "}
                <code className="text-[var(--text-primary)]">.json</code> files.
                Sometimes a photo is exported without its sidecar—often
                screenshots or WhatsApp images.
              </p>
              <p className="text-[var(--text-muted)]">
                Parsing from filename recovers dates from patterns like{" "}
                <code>IMG_20240512_183000.jpg</code>, <code>PXL_...</code>,{" "}
                <code>Screenshot_...</code>, and{" "}
                <code>IMG-20240512-WA0001.jpg</code> automatically.
              </p>
            </div>
          )}

          {openFiles.missing && scanSummary.missingFiles.length > 0 && (
            <div className="matte-surface rounded-xl p-3 max-h-48 overflow-y-auto">
              <ul className="space-y-1 text-xs font-mono text-[var(--text-secondary)]">
                {scanSummary.missingFiles.map((file) => (
                  <li key={file} className="truncate" title={file}>
                    {file}
                  </li>
                ))}
              </ul>
            </div>
          )}

          <div className="grid grid-cols-1 md:grid-cols-3 gap-2.5">
            {(
              [
                {
                  id: "parse_filename",
                  title: "Parse date from filename",
                  desc: "Extract dates from IMG_, PXL_, VID_, Screenshot_, and WhatsApp names; otherwise keep existing EXIF.",
                },
                {
                  id: "use_folder_year",
                  title: "Use folder year fallback",
                  desc: "Infer the year from parent folders like 'Photos from 2022' when no sidecar exists.",
                },
                {
                  id: "skip",
                  title: "Skip unmatched files",
                  desc: "Leave these out of the export and list them in the final report.",
                },
              ] as { id: MissingDateRule; title: string; desc: string }[]
            ).map((opt) => {
              const active = decisions.missingDateRule === opt.id;
              return (
                <button
                  key={opt.id}
                  onClick={() =>
                    updateDecisions({
                      missingDateRule: opt.id,
                      approved: false,
                    })
                  }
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

        {/* Category 2: Possible Duplicates */}
        <div className="liquid-glass rounded-2xl p-5 space-y-4">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-3">
              <Copy className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
              <div>
                <div className="flex items-center gap-2">
                  <h2 className="text-sm font-semibold">
                    Duplicate photos & videos
                  </h2>
                  <button
                    onClick={() => toggleInfo("duplicates")}
                    aria-label="More info about duplicate files"
                    title="Why does this happen?"
                    className={`p-1 rounded-md transition-colors cursor-pointer ${
                      openInfo.duplicates
                        ? "bg-[var(--accent-soft)] text-[var(--text-primary)]"
                        : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    <Info className="w-3.5 h-3.5" />
                  </button>
                </div>
                <p className="text-xs text-[var(--text-muted)]">
                  Identical copies found across your year folders, albums, and
                  ZIP parts.
                </p>
              </div>
            </div>

            <button
              onClick={() => toggleFiles("duplicates")}
              disabled={scanSummary.duplicateFiles.length === 0}
              className="matte-surface px-2.5 py-1 rounded-lg text-xs font-semibold shrink-0 cursor-pointer disabled:opacity-50"
            >
              {scanSummary.possibleDuplicates.toLocaleString()} items{" "}
              {scanSummary.duplicateFiles.length > 0 &&
                (openFiles.duplicates ? "▲" : "▼")}
            </button>
          </div>

          {openInfo.duplicates && (
            <div className="matte-surface rounded-xl p-3.5 text-xs text-[var(--text-secondary)] leading-relaxed space-y-1">
              <p>
                Whenever a photo belongs to an album, Google Takeout exports it
                twice: once inside <code>Photos from YYYY</code> and again
                inside the album folder.
              </p>
              <p className="text-[var(--text-muted)]">
                Takeout Studio verifies exact byte-for-byte matches using BLAKE3
                hashing, so similar-looking burst shots are never mistakenly
                flagged as duplicates.
              </p>
            </div>
          )}

          {openFiles.duplicates && scanSummary.duplicateFiles.length > 0 && (
            <div className="matte-surface rounded-xl p-3 max-h-48 overflow-y-auto">
              <ul className="space-y-1 text-xs font-mono text-[var(--text-secondary)]">
                {scanSummary.duplicateFiles.map((file) => (
                  <li key={file} className="truncate" title={file}>
                    {file}
                  </li>
                ))}
              </ul>
            </div>
          )}

          <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5">
            {(
              [
                {
                  id: "keep_first",
                  title: "Keep one copy (Recommended)",
                  desc: "Export only one copy of each identical file to save disk space.",
                },
                {
                  id: "keep_all",
                  title: "Keep all copies",
                  desc: "Export every copy into its respective folder or album.",
                },
              ] as { id: DuplicateRule; title: string; desc: string }[]
            ).map((opt) => {
              const active = decisions.duplicateRule === opt.id;
              return (
                <button
                  key={opt.id}
                  onClick={() =>
                    updateDecisions({ duplicateRule: opt.id, approved: false })
                  }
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

        {/* Category 3: Uncertain Matches */}
        <div className="liquid-glass rounded-2xl p-5 space-y-4">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-3">
              <FileQuestion className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
              <div>
                <div className="flex items-center gap-2">
                  <h2 className="text-sm font-semibold">
                    Uncertain photo details
                  </h2>
                  <button
                    onClick={() => toggleInfo("ambiguous")}
                    aria-label="More info about uncertain photo details"
                    title="Why does this happen?"
                    className={`p-1 rounded-md transition-colors cursor-pointer ${
                      openInfo.ambiguous
                        ? "bg-[var(--accent-soft)] text-[var(--text-primary)]"
                        : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    <Info className="w-3.5 h-3.5" />
                  </button>
                </div>
                <p className="text-xs text-[var(--text-muted)]">
                  Multiple info files could belong to the same photo, so we
                  won&apos;t guess without your approval.
                </p>
              </div>
            </div>

            <button
              onClick={() => toggleFiles("ambiguous")}
              disabled={scanSummary.ambiguousFiles.length === 0}
              className="matte-surface px-2.5 py-1 rounded-lg text-xs font-semibold shrink-0 cursor-pointer disabled:opacity-50"
            >
              {scanSummary.ambiguousMatches.toLocaleString()} items{" "}
              {scanSummary.ambiguousFiles.length > 0 &&
                (openFiles.ambiguous ? "▲" : "▼")}
            </button>
          </div>

          {openInfo.ambiguous && (
            <div className="matte-surface rounded-xl p-3.5 text-xs text-[var(--text-secondary)] leading-relaxed space-y-1">
              <p>
                Google cuts off long filenames after ~46 characters. If two
                photos in the same folder share a very long prefix (such as
                screenshots or burst photos), their <code>.json</code> info
                files can get shortened to look nearly identical.
              </p>
              <p className="text-[var(--text-muted)]">
                To avoid stamping the wrong date or GPS location onto a memory,
                Takeout Studio flags these instead of guessing silently.
              </p>
            </div>
          )}

          {openFiles.ambiguous && scanSummary.ambiguousFiles.length > 0 && (
            <div className="matte-surface rounded-xl p-3 max-h-48 overflow-y-auto">
              <ul className="space-y-1 text-xs font-mono text-[var(--text-secondary)]">
                {scanSummary.ambiguousFiles.map((file) => (
                  <li key={file} className="truncate" title={file}>
                    {file}
                  </li>
                ))}
              </ul>
            </div>
          )}

          <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5">
            {(
              [
                {
                  id: "skip",
                  title: "Keep original file as-is (Safest)",
                  desc: "Copy the file without changing its date or location.",
                },
                {
                  id: "use_first_match",
                  title: "Use closest match",
                  desc: "Apply the shortest matching sidecar found in the same folder.",
                },
              ] as { id: AmbiguousRule; title: string; desc: string }[]
            ).map((opt) => {
              const active = decisions.ambiguousRule === opt.id;
              return (
                <button
                  key={opt.id}
                  onClick={() =>
                    updateDecisions({ ambiguousRule: opt.id, approved: false })
                  }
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

        {/* Category 4: Wrong File Extensions (Magic-Byte Detection) */}
        <div className="liquid-glass rounded-2xl p-5 space-y-4">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-3">
              <FileWarning className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
              <div>
                <div className="flex items-center gap-2">
                  <h2 className="text-sm font-semibold">
                    Wrong file extensions
                  </h2>
                  <button
                    onClick={() => toggleInfo("extensions")}
                    aria-label="More info about wrong file extensions"
                    title="Why does this happen?"
                    className={`p-1 rounded-md transition-colors cursor-pointer ${
                      openInfo.extensions
                        ? "bg-[var(--accent-soft)] text-[var(--text-primary)]"
                        : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    <Info className="w-3.5 h-3.5" />
                  </button>
                </div>
                <p className="text-xs text-[var(--text-muted)]">
                  Files whose real header format disagrees with their filename
                  extension (e.g., PNG or HEIC saved as .JPG).
                </p>
              </div>
            </div>

            <button
              onClick={() => toggleFiles("extensions")}
              disabled={scanSummary.wrongExtensionFiles.length === 0}
              className="matte-surface px-2.5 py-1 rounded-lg text-xs font-semibold shrink-0 cursor-pointer disabled:opacity-50"
            >
              {scanSummary.wrongExtensionsFound.toLocaleString()} items{" "}
              {scanSummary.wrongExtensionFiles.length > 0 &&
                (openFiles.extensions ? "▲" : "▼")}
            </button>
          </div>

          {openInfo.extensions && (
            <div className="matte-surface rounded-xl p-3.5 text-xs text-[var(--text-secondary)] leading-relaxed space-y-1">
              <p>
                Messaging apps and older Google Photos exports frequently save
                PNG, WebP, or HEIC images with a <code>.jpg</code> extension, or
                MP4 videos as <code>.mov</code>.
              </p>
              <p className="text-[var(--text-muted)]">
                ExifTool refuses to write EXIF metadata when the extension does
                not match the binary header. Auto-fixing renames exported copies
                to their true extension before writing metadata.
              </p>
            </div>
          )}

          {openFiles.extensions &&
            scanSummary.wrongExtensionFiles.length > 0 && (
              <div className="matte-surface rounded-xl p-3 max-h-48 overflow-y-auto">
                <ul className="space-y-1 text-xs font-mono text-[var(--text-secondary)]">
                  {scanSummary.wrongExtensionFiles.map((file) => (
                    <li key={file} className="truncate" title={file}>
                      {file}
                    </li>
                  ))}
                </ul>
              </div>
            )}

          <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5">
            <button
              onClick={() =>
                updateDecisions({ fixWrongExtensions: true, approved: false })
              }
              className={`text-left p-3.5 rounded-xl border transition-colors cursor-pointer ${
                decisions.fixWrongExtensions
                  ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                  : "matte-surface hover:bg-[var(--surface-glass-hover)]"
              }`}
            >
              <div className="text-xs font-semibold">
                Auto-fix mismatched extensions (Recommended)
              </div>
              <div className="text-xs text-[var(--text-muted)] mt-1 leading-relaxed">
                Rename exported copies to match their real file header so
                ExifTool writes metadata cleanly.
              </div>
            </button>

            <button
              onClick={() =>
                updateDecisions({ fixWrongExtensions: false, approved: false })
              }
              className={`text-left p-3.5 rounded-xl border transition-colors cursor-pointer ${
                !decisions.fixWrongExtensions
                  ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                  : "matte-surface hover:bg-[var(--surface-glass-hover)]"
              }`}
            >
              <div className="text-xs font-semibold">
                Keep original filenames
              </div>
              <div className="text-xs text-[var(--text-muted)] mt-1 leading-relaxed">
                Leave extensions unchanged (ExifTool may skip writing metadata
                to mismatched files).
              </div>
            </button>
          </div>
        </div>

        {/* Category 5: Corrupted Files & Suspicious Dates */}
        <div className="liquid-glass rounded-2xl p-5 space-y-4">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-3">
              <ShieldAlert className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
              <div>
                <div className="flex items-center gap-2">
                  <h2 className="text-sm font-semibold">
                    Corrupted files & suspicious timestamps
                  </h2>
                  <button
                    onClick={() => toggleInfo("audit")}
                    aria-label="More info about corrupted files and suspicious dates"
                    title="What is audited?"
                    className={`p-1 rounded-md transition-colors cursor-pointer ${
                      openInfo.audit
                        ? "bg-[var(--accent-soft)] text-[var(--text-primary)]"
                        : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    <Info className="w-3.5 h-3.5" />
                  </button>
                </div>
                <p className="text-xs text-[var(--text-muted)]">
                  Detects 0-byte/unreadable files and impossible timestamps
                  (Unix epoch 1970 or future years).
                </p>
              </div>
            </div>

            <button
              onClick={() => toggleFiles("audit")}
              disabled={totalAuditItems === 0}
              className="matte-surface px-2.5 py-1 rounded-lg text-xs font-semibold shrink-0 cursor-pointer disabled:opacity-50"
            >
              {totalAuditItems.toLocaleString()} flagged{" "}
              {totalAuditItems > 0 && (openFiles.audit ? "▲" : "▼")}
            </button>
          </div>

          {openInfo.audit && (
            <div className="matte-surface rounded-xl p-3.5 text-xs text-[var(--text-secondary)] leading-relaxed space-y-1">
              <p>
                Broken downloads can leave behind 0-byte media files, and camera
                clock resets sometimes produce <code>1970-01-01</code> or future
                timestamps (e.g., year <code>2099</code>) inside JSON sidecars.
              </p>
              <p className="text-[var(--text-muted)]">
                Choosing <strong>Fallback to filename</strong> replaces
                suspicious sidecar dates with the filename or folder year when
                available.
              </p>
            </div>
          )}

          {openFiles.audit && totalAuditItems > 0 && (
            <div className="matte-surface rounded-xl p-3 max-h-48 overflow-y-auto space-y-3">
              {scanSummary.corruptedFiles.length > 0 && (
                <div>
                  <div className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-muted)] mb-1">
                    Corrupted / 0-byte ({scanSummary.corruptedFilesFound})
                  </div>
                  <ul className="space-y-1 text-xs font-mono text-[var(--text-secondary)]">
                    {scanSummary.corruptedFiles.map((file) => (
                      <li key={file} className="truncate" title={file}>
                        {file}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
              {scanSummary.suspiciousDateFiles.length > 0 && (
                <div>
                  <div className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-muted)] mb-1">
                    Suspicious timestamps ({scanSummary.suspiciousDatesFound})
                  </div>
                  <ul className="space-y-1 text-xs font-mono text-[var(--text-secondary)]">
                    {scanSummary.suspiciousDateFiles.map((file) => (
                      <li key={file} className="truncate" title={file}>
                        {file}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </div>
          )}

          <div className="space-y-2.5">
            <button
              onClick={() =>
                updateDecisions({
                  skipCorrupted: !decisions.skipCorrupted,
                  approved: false,
                })
              }
              className={`w-full text-left p-3.5 rounded-xl border transition-colors cursor-pointer ${
                decisions.skipCorrupted
                  ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                  : "matte-surface hover:bg-[var(--surface-glass-hover)]"
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-semibold">
                  Skip 0-byte & unreadable corrupted files
                </span>
                <span className="text-[11px] font-medium text-[var(--text-muted)]">
                  {decisions.skipCorrupted ? "ON" : "OFF"}
                </span>
              </div>
              <div className="text-xs text-[var(--text-muted)] mt-1">
                Prevents empty or broken files from polluting your exported
                library.
              </div>
            </button>

            <div className="grid grid-cols-1 md:grid-cols-3 gap-2.5">
              {(
                [
                  {
                    id: "keep_as_is",
                    title: "Don't stamp suspicious dates",
                    desc: "Copy the file without writing 1970 or future timestamps (Safest).",
                  },
                  {
                    id: "fallback_filename",
                    title: "Fallback to filename / folder",
                    desc: "Replace suspicious JSON dates using the filename or folder year.",
                  },
                  {
                    id: "write_anyway",
                    title: "Write JSON timestamp anyway",
                    desc: "Trust the Google Takeout JSON timestamp even if it looks unusual.",
                  },
                ] as { id: SuspiciousDateRule; title: string; desc: string }[]
              ).map((opt) => {
                const active = decisions.suspiciousDateRule === opt.id;
                return (
                  <button
                    key={opt.id}
                    onClick={() =>
                      updateDecisions({
                        suspiciousDateRule: opt.id,
                        approved: false,
                      })
                    }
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
        </div>

        {/* Category 6: Trash / Bin & Metadata Enrichment */}
        <div className="liquid-glass rounded-2xl p-5 space-y-4">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-3">
              <Trash2 className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
              <div>
                <div className="flex items-center gap-2">
                  <h2 className="text-sm font-semibold">
                    Trash / Bin & Metadata Extras
                  </h2>
                  <button
                    onClick={() => toggleInfo("trash")}
                    aria-label="More info about Trash and metadata extras"
                    title="More info"
                    className={`p-1 rounded-md transition-colors cursor-pointer ${
                      openInfo.trash
                        ? "bg-[var(--accent-soft)] text-[var(--text-primary)]"
                        : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    <Info className="w-3.5 h-3.5" />
                  </button>
                </div>
                <p className="text-xs text-[var(--text-muted)]">
                  Filter deleted items and preserve Google Photos favorites &
                  people tags.
                </p>
              </div>
            </div>

            {scanSummary.trashFilesFound > 0 && (
              <button
                onClick={() => toggleFiles("trash")}
                className="matte-surface px-2.5 py-1 rounded-lg text-xs font-semibold shrink-0 cursor-pointer"
              >
                {scanSummary.trashFilesFound.toLocaleString()} in Trash{" "}
                {openFiles.trash ? "▲" : "▼"}
              </button>
            )}
          </div>

          {openInfo.trash && (
            <div className="matte-surface rounded-xl p-3.5 text-xs text-[var(--text-secondary)] leading-relaxed space-y-1">
              <p>
                Google Takeout includes items still sitting in your Google
                Photos <code>Trash</code> / <code>Bin</code> folder. Skipping
                them keeps deleted clutter out of your restored library.
              </p>
              <p className="text-[var(--text-muted)]">
                Favorites are written as standard <code>XMP:Rating=5</code> and
                face tags as <code>XMP:Subject</code> keywords so Lightroom,
                Immich, and Apple Photos recognize them automatically.
              </p>
            </div>
          )}

          {openFiles.trash && scanSummary.trashFiles.length > 0 && (
            <div className="matte-surface rounded-xl p-3 max-h-40 overflow-y-auto">
              <ul className="space-y-1 text-xs font-mono text-[var(--text-secondary)]">
                {scanSummary.trashFiles.map((file) => (
                  <li key={file} className="truncate" title={file}>
                    {file}
                  </li>
                ))}
              </ul>
            </div>
          )}

          <div className="grid grid-cols-1 md:grid-cols-3 gap-2.5">
            <button
              onClick={() =>
                updateDecisions({
                  skipTrash: !decisions.skipTrash,
                  approved: false,
                })
              }
              className={`text-left p-3.5 rounded-xl border transition-colors cursor-pointer ${
                decisions.skipTrash
                  ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                  : "matte-surface hover:bg-[var(--surface-glass-hover)]"
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-semibold flex items-center gap-1.5">
                  <Trash2 className="w-3.5 h-3.5" />
                  Skip Trash / Bin
                </span>
                <span className="text-[11px] font-medium text-[var(--text-muted)]">
                  {decisions.skipTrash ? "ON" : "OFF"}
                </span>
              </div>
              <div className="text-xs text-[var(--text-muted)] mt-1 leading-relaxed">
                Exclude media inside Google Photos Trash/Bin folders.
              </div>
            </button>

            <button
              onClick={() =>
                updateDecisions({
                  writeFavorites: !decisions.writeFavorites,
                  approved: false,
                })
              }
              className={`text-left p-3.5 rounded-xl border transition-colors cursor-pointer ${
                decisions.writeFavorites
                  ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                  : "matte-surface hover:bg-[var(--surface-glass-hover)]"
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-semibold flex items-center gap-1.5">
                  <Star className="w-3.5 h-3.5" />
                  Preserve Favorites
                </span>
                <span className="text-[11px] font-medium text-[var(--text-muted)]">
                  {decisions.writeFavorites ? "ON" : "OFF"}
                </span>
              </div>
              <div className="text-xs text-[var(--text-muted)] mt-1 leading-relaxed">
                Write 5-star XMP ratings for starred Google Photos items.
              </div>
            </button>

            <button
              onClick={() =>
                updateDecisions({
                  writePeopleTags: !decisions.writePeopleTags,
                  approved: false,
                })
              }
              className={`text-left p-3.5 rounded-xl border transition-colors cursor-pointer ${
                decisions.writePeopleTags
                  ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                  : "matte-surface hover:bg-[var(--surface-glass-hover)]"
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-semibold flex items-center gap-1.5">
                  <Users className="w-3.5 h-3.5" />
                  Preserve People Tags
                </span>
                <span className="text-[11px] font-medium text-[var(--text-muted)]">
                  {decisions.writePeopleTags ? "ON" : "OFF"}
                </span>
              </div>
              <div className="text-xs text-[var(--text-muted)] mt-1 leading-relaxed">
                Write tagged people names as searchable XMP keywords.
              </div>
            </button>
          </div>
        </div>
      </div>

      {/* Unified Next-Step Footer */}
      <div className="flex items-center justify-between gap-4 pt-4 border-t border-[var(--border-hairline)]">
        <span className="text-xs text-[var(--text-muted)]">
          Approving these rules unlocks Stage 4 (Process & Export).
        </span>
        <button
          onClick={handleApprove}
          className="px-4 py-2.5 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] hover:opacity-90 flex items-center gap-2 cursor-pointer shrink-0"
        >
          <span>Approve decisions & continue</span>
          <ArrowRight className="w-4 h-4" />
        </button>
      </div>
    </div>
  );
}