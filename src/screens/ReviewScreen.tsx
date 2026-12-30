import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import {
  ChevronDown,
  ChevronRight,
  Search,
  CheckCircle2,
  AlertTriangle,
} from "lucide-react";
import {
  useWorkspaceStore,
  areSourcesStale,
  type TimezoneMode,
  type MissingDateRule,
  type DuplicateRule,
  type AmbiguousRule,
  type SuspiciousDateRule,
} from "../store/useWorkspaceStore";
import {
  PageFrame,
  Panel,
  Button,
  RadioGroup,
  Checkbox,
  Banner,
  ContextMenu,
  type ContextMenuItem,
} from "../components/ui";
import { basename, isMac } from "../utils/format";

type ReviewItemId =
  | "missing"
  | "duplicates"
  | "ambiguous"
  | "wrong_ext"
  | "corrupted"
  | "suspicious"
  | "trash"
  | "timezone"
  | "tags";

type ExifFilter = "all" | "with_exif" | "without_exif";

interface FindingItem {
  id: Exclude<ReviewItemId, "timezone" | "tags">;
  label: string;
  count: number;
}

const ROW_CAP = 200;
const modKey = isMac ? "⌘" : "Ctrl+";

export function ReviewScreen() {
  const scanSummary = useWorkspaceStore((s) => s.scanSummary);
  const selectedPaths = useWorkspaceStore((s) => s.selectedPaths);
  const decisions = useWorkspaceStore((s) => s.decisions);
  const updateDecisions = useWorkspaceStore((s) => s.updateDecisions);
  const isScanning = useWorkspaceStore((s) => s.isScanning);
  const isProcessing = useWorkspaceStore((s) => s.isProcessing);
  const setActiveNav = useWorkspaceStore((s) => s.setActiveNav);
  const showToast = useWorkspaceStore((s) => s.showToast);

  const isBusy = isScanning || isProcessing;
  const sourcesStale = areSourcesStale(selectedPaths, scanSummary);

  const findings = useMemo<FindingItem[]>(() => {
    if (!scanSummary) return [];
    return [
      {
        id: "missing",
        label: "Without Google details",
        count: scanSummary.missingDates,
      },
      {
        id: "duplicates",
        label: "Duplicate files",
        count: scanSummary.possibleDuplicates,
      },
      {
        id: "ambiguous",
        label: "Uncertain matches",
        count: scanSummary.ambiguousMatches,
      },
      {
        id: "wrong_ext",
        label: "Wrong file extensions",
        count: scanSummary.wrongExtensionsFound,
      },
      {
        id: "corrupted",
        label: "Corrupted files",
        count: scanSummary.corruptedFilesFound,
      },
      {
        id: "suspicious",
        label: "Suspicious dates",
        count: scanSummary.suspiciousDatesFound,
      },
      {
        id: "trash",
        label: "Trash / Bin items",
        count: scanSummary.trashFilesFound,
      },
    ];
  }, [scanSummary]);

  const needsDecision = useMemo(
    () => findings.filter((f) => f.count > 0),
    [findings]
  );
  const nothingFound = useMemo(
    () => findings.filter((f) => f.count === 0),
    [findings]
  );

  const defaultSelection: ReviewItemId =
    needsDecision.length > 0 ? needsDecision[0].id : "timezone";

  const [selectedId, setSelectedId] = useState<ReviewItemId>(defaultSelection);
  const [showNothingFound, setShowNothingFound] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [exifFilter, setExifFilter] = useState<ExifFilter>("all");
  const [fileMenu, setFileMenu] = useState<{
    x: number;
    y: number;
    filePath: string;
  } | null>(null);

  const navItemRefs = useRef<
    Partial<Record<ReviewItemId, HTMLButtonElement | null>>
  >({});

  const visibleNavOrder = useMemo<ReviewItemId[]>(() => {
    const order: ReviewItemId[] = [
      ...needsDecision.map((f) => f.id),
      "timezone",
      "tags",
    ];
    if (showNothingFound) {
      order.push(...nothingFound.map((f) => f.id));
    }
    return order;
  }, [needsDecision, nothingFound, showNothingFound]);

  useEffect(() => {
    setSelectedId(defaultSelection);
  }, [scanSummary?.sourcePath, defaultSelection]);

  useEffect(() => {
    setSearchQuery("");
    setExifFilter("all");
  }, [selectedId]);

  const existingExifSet = useMemo(
    () => new Set(scanSummary?.existingExifFiles ?? []),
    [scanSummary?.existingExifFiles]
  );

  async function copyText(text: string, label: string) {
    try {
      await navigator.clipboard.writeText(text);
      showToast({ tone: "info", title: `${label} copied` });
    } catch {
      // Clipboard unavailable
    }
  }

  function handleNavKeyDown(
    e: KeyboardEvent<HTMLButtonElement>,
    id: ReviewItemId
  ) {
    const idx = visibleNavOrder.indexOf(id);
    if (idx === -1) return;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      const next = visibleNavOrder[(idx + 1) % visibleNavOrder.length];
      setSelectedId(next);
      navItemRefs.current[next]?.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      const prev =
        visibleNavOrder[
          (idx - 1 + visibleNavOrder.length) % visibleNavOrder.length
        ];
      setSelectedId(prev);
      navItemRefs.current[prev]?.focus();
    }
  }

  const fileMenuItems: ContextMenuItem[] = fileMenu
    ? [
        {
          label: "Copy name",
          onSelect: () =>
            void copyText(basename(fileMenu.filePath), "File name"),
        },
        {
          label: "Copy path",
          onSelect: () => void copyText(fileMenu.filePath, "File path"),
        },
      ]
    : [];

  if (!scanSummary || sourcesStale) {
    return (
      <PageFrame
        title="Review"
        subtitle="Inspect findings and decide how Takeout Studio should handle them."
      >
        <div className="max-w-[460px] mx-auto my-12 text-center space-y-4">
          <AlertTriangle
            className="w-6 h-6 mx-auto text-[var(--warning)]"
            strokeWidth={1.5}
          />
          <div className="ts-section">
            {sourcesStale
              ? "Sources changed. Analyze again"
              : "No sources analyzed yet"}
          </div>
          <p className="ts-body text-[var(--text-secondary)]">
            {sourcesStale
              ? "Your selected Takeout sources changed after the last scan. Analyze them again before reviewing findings."
              : "Add and analyze your Takeout folders or archives in Sources first."}
          </p>
          <Button variant="primary" onClick={() => setActiveNav("import")}>
            Go to Sources
          </Button>
        </div>
      </PageFrame>
    );
  }

  const activeFileList: string[] = (() => {
    switch (selectedId) {
      case "missing": {
        if (exifFilter === "with_exif") {
          return scanSummary.missingFiles.filter((f) => existingExifSet.has(f));
        }
        if (exifFilter === "without_exif") {
          return scanSummary.missingFiles.filter(
            (f) => !existingExifSet.has(f)
          );
        }
        return scanSummary.missingFiles;
      }
      case "duplicates":
        return scanSummary.duplicateFiles;
      case "ambiguous":
        return scanSummary.ambiguousFiles;
      case "wrong_ext":
        return scanSummary.wrongExtensionFiles;
      case "corrupted":
        return scanSummary.corruptedFiles;
      case "suspicious":
        return scanSummary.suspiciousDateFiles;
      case "trash":
        return scanSummary.trashFiles;
      default:
        return [];
    }
  })();

  const trimmedQuery = searchQuery.trim().toLowerCase();
  const filteredFiles = trimmedQuery
    ? activeFileList.filter((f) => f.toLowerCase().includes(trimmedQuery))
    : activeFileList;
  const visibleFiles = filteredFiles.slice(0, ROW_CAP);
  const remainingCount = Math.max(0, filteredFiles.length - ROW_CAP);

  const tzSummary =
    decisions.timezoneMode === "gps_then_local"
      ? "GPS → Local"
      : decisions.timezoneMode === "local"
      ? "System local"
      : "UTC";
  const missingSummary =
    decisions.missingDateRule === "parse_filename"
      ? "Filename dates"
      : decisions.missingDateRule === "use_folder_year"
      ? "Folder year"
      : decisions.missingDateRule === "keep_as_is"
      ? "Copy as-is"
      : "Skip unmatched";
  const dupSummary =
    decisions.duplicateRule === "keep_first"
      ? "One copy per duplicate"
      : "Keep all duplicates";

  function handleConfirm() {
    if (isBusy) return;
    updateDecisions({ approved: true });
    setActiveNav("process");
  }

  function renderNavRow(id: ReviewItemId, label: string, count?: number) {
    const active = selectedId === id;
    return (
      <button
        key={id}
        ref={(el) => {
          navItemRefs.current[id] = el;
        }}
        type="button"
        aria-current={active ? "page" : undefined}
        onClick={() => setSelectedId(id)}
        onKeyDown={(e) => handleNavKeyDown(e, id)}
        className={`group relative w-full h-9 px-3 rounded-[6px] border flex items-center justify-between gap-2 text-left transition-colors duration-120 cursor-pointer ${
          active
            ? "bg-[var(--surface-3)] border-[var(--border-strong)] text-[var(--text-primary)] font-medium"
            : "bg-[var(--surface-1)]/40 border-transparent text-[var(--text-primary)]/85 hover:bg-[var(--surface-2)] hover:border-[var(--border)] hover:text-[var(--text-primary)]"
        }`}
      >
        {active && (
          <span
            aria-hidden="true"
            className="absolute left-0 top-1.5 bottom-1.5 w-[2.5px] rounded-full bg-[var(--accent)]"
          />
        )}
        <span className="text-[13px] truncate">{label}</span>
        {typeof count === "number" ? (
          <span
            className={`px-1.5 py-0.5 rounded text-[11px] leading-none tabular-nums shrink-0 ${
              count > 0
                ? active
                  ? "bg-[var(--surface-1)] text-[var(--text-primary)] font-semibold"
                  : "bg-[var(--surface-2)] text-[var(--text-primary)] font-medium"
                : "text-[var(--text-muted)]"
            }`}
          >
            {count.toLocaleString()}
          </span>
        ) : (
          <ChevronRight
            className={`w-3.5 h-3.5 shrink-0 transition-opacity ${
              active
                ? "text-[var(--text-primary)] opacity-80"
                : "text-[var(--text-muted)] opacity-0 group-hover:opacity-80"
            }`}
            strokeWidth={1.5}
          />
        )}
      </button>
    );
  }

  const showFileList = selectedId !== "timezone" && selectedId !== "tags";

  return (
    <PageFrame
      title="Review"
      subtitle="Decide how Takeout Studio should handle findings and metadata settings before exporting."
      actionBarLeft={
        <span className="truncate block">
          Timezone: {tzSummary} · Missing details: {missingSummary} ·{" "}
          {dupSummary}
        </span>
      }
      actionBarRight={
        <Button
          variant="primary"
          size="lg"
          data-primary-action="true"
          title={`Confirm and continue (${modKey}Enter)`}
          disabled={isBusy}
          onClick={handleConfirm}
        >
          <CheckCircle2 className="w-4 h-4" strokeWidth={1.5} />
          <span>Confirm and continue</span>
        </Button>
      }
    >
      <div className="space-y-4 @container">
        {isBusy && (
          <Banner tone="info">
            {isProcessing
              ? "An export is running. Rules are locked until it finishes."
              : "A scan is running. Rules are locked until it finishes."}
          </Banner>
        )}

        <div className="grid grid-cols-1 @[1000px]:grid-cols-[300px_minmax(0,1fr)] gap-6 items-start">
          {/* Left Pane: Categories */}
          <nav
            aria-label="Review categories"
            className="rounded-[8px] border border-[var(--border)] bg-[var(--surface-1)] p-2.5 space-y-4"
          >
            {needsDecision.length > 0 && (
              <div className="space-y-1">
                <div className="px-2.5 pt-0.5 pb-1 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--text-muted)] select-none">
                  Needs your decision
                </div>
                {needsDecision.map((item) =>
                  renderNavRow(item.id, item.label, item.count)
                )}
              </div>
            )}

            <div
              className={`space-y-1 ${
                needsDecision.length > 0
                  ? "pt-3 border-t border-[var(--border)]"
                  : ""
              }`}
            >
              <div className="px-2.5 pt-0.5 pb-1 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--text-muted)] select-none">
                Export settings
              </div>
              {renderNavRow("timezone", "Timezone conversion")}
              {renderNavRow("tags", "Favorites and People tags")}
            </div>

            {nothingFound.length > 0 && (
              <div className="pt-3 border-t border-[var(--border)] space-y-1">
                <button
                  type="button"
                  aria-expanded={showNothingFound}
                  onClick={() => setShowNothingFound((v) => !v)}
                  className="w-full px-2.5 py-1 rounded-[5px] flex items-center justify-between text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-2)] transition-colors cursor-pointer"
                >
                  <span>Nothing found ({nothingFound.length})</span>
                  {showNothingFound ? (
                    <ChevronDown className="w-3.5 h-3.5" strokeWidth={1.5} />
                  ) : (
                    <ChevronRight className="w-3.5 h-3.5" strokeWidth={1.5} />
                  )}
                </button>
                {showNothingFound && (
                  <div className="space-y-1 pt-0.5">
                    {nothingFound.map((item) =>
                      renderNavRow(item.id, item.label, item.count)
                    )}
                  </div>
                )}
              </div>
            )}
          </nav>

          {/* Right Pane: Active Detail */}
          <div className="space-y-5 min-w-0">
            {selectedId === "missing" && (
              <div className="space-y-4">
                <div>
                  <h2 className="ts-section">Without Google details</h2>
                  <p className="ts-body text-[var(--text-secondary)] mt-1">
                    {scanSummary.missingDates.toLocaleString()} files had no
                    matching Google JSON{" "}
                    <abbr
                      title="A small .json file Google Takeout exports alongside each photo with its original date, GPS, and album info."
                      className="underline decoration-dotted underline-offset-2 cursor-help"
                    >
                      sidecar
                    </abbr>{" "}
                    file.
                    {scanSummary.existingExifCount > 0 && (
                      <>
                        {" "}
                        {scanSummary.existingExifCount.toLocaleString()} of
                        these already have a camera date in their{" "}
                        <abbr
                          title="Metadata stored inside a photo file by your camera or phone, such as date taken and GPS coordinates."
                          className="underline decoration-dotted underline-offset-2 cursor-help"
                        >
                          EXIF
                        </abbr>{" "}
                        header.
                      </>
                    )}
                  </p>
                </div>

                <RadioGroup<MissingDateRule>
                  name="missing-date-rule"
                  label="How to handle files without Google details"
                  disabled={isBusy}
                  value={decisions.missingDateRule}
                  onChange={(v) => updateDecisions({ missingDateRule: v })}
                  options={[
                    {
                      value: "parse_filename",
                      label: "Parse date from filename",
                      description:
                        "Reads dates from IMG_, PXL_, VID_, Screenshot_, or WhatsApp filenames when no camera EXIF date exists.",
                    },
                    {
                      value: "use_folder_year",
                      label: "Fallback to folder year",
                      description:
                        "Uses 1 January, 12:00 from the parent 'Photos from YYYY' folder when no camera EXIF or filename date exists.",
                    },
                    {
                      value: "keep_as_is",
                      label: "Copy file as-is",
                      description:
                        "Exports the file unchanged and preserves any existing camera EXIF date.",
                    },
                    {
                      value: "skip",
                      label: "Skip unmatched files",
                      description:
                        "Leaves these files out of the exported library.",
                    },
                  ]}
                />
              </div>
            )}

            {selectedId === "duplicates" && (
              <div className="space-y-4">
                <div>
                  <h2 className="ts-section">Duplicate files</h2>
                  <p className="ts-body text-[var(--text-secondary)] mt-1">
                    {scanSummary.possibleDuplicates.toLocaleString()} exact
                    byte-identical copies were detected across your Takeout
                    sources. Originals are never deleted.
                  </p>
                </div>

                <RadioGroup<DuplicateRule>
                  name="duplicate-rule"
                  label="How to handle duplicate files"
                  disabled={isBusy}
                  value={decisions.duplicateRule}
                  onChange={(v) => updateDecisions({ duplicateRule: v })}
                  options={[
                    {
                      value: "keep_first",
                      label: "Export one copy of each",
                      description:
                        "Exports the best copy once and skips redundant duplicates in the output.",
                    },
                    {
                      value: "keep_all",
                      label: "Keep all duplicate copies",
                      description:
                        "Exports every copy into the destination library.",
                    },
                  ]}
                />
              </div>
            )}

            {selectedId === "ambiguous" && (
              <div className="space-y-4">
                <div>
                  <h2 className="ts-section">Uncertain matches</h2>
                  <p className="ts-body text-[var(--text-secondary)] mt-1">
                    {scanSummary.ambiguousMatches.toLocaleString()} files had
                    more than one possible Google{" "}
                    <abbr
                      title="A small .json file Google Takeout exports alongside each photo with its original date, GPS, and album info."
                      className="underline decoration-dotted underline-offset-2 cursor-help"
                    >
                      sidecar
                    </abbr>{" "}
                    file.
                  </p>
                </div>

                <RadioGroup<AmbiguousRule>
                  name="ambiguous-rule"
                  label="How to handle uncertain matches"
                  disabled={isBusy}
                  value={decisions.ambiguousRule}
                  onChange={(v) => updateDecisions({ ambiguousRule: v })}
                  options={[
                    {
                      value: "skip",
                      label: "Keep original file as-is (safe)",
                      description:
                        "Copies the file without writing uncertain metadata.",
                    },
                    {
                      value: "use_first_match",
                      label: "Use closest matching detail file",
                      description:
                        "Applies the highest-ranked candidate JSON metadata.",
                    },
                  ]}
                />
              </div>
            )}

            {selectedId === "wrong_ext" && (
              <div className="space-y-4">
                <div>
                  <h2 className="ts-section">Wrong file extensions</h2>
                  <p className="ts-body text-[var(--text-secondary)] mt-1">
                    {scanSummary.wrongExtensionsFound.toLocaleString()} files
                    have an extension that disagrees with their actual file
                    format (for example, a PNG saved as .JPG). ExifTool cannot
                    write{" "}
                    <abbr
                      title="Metadata stored inside a photo file by your camera or phone, such as date taken and GPS coordinates."
                      className="underline decoration-dotted underline-offset-2 cursor-help"
                    >
                      EXIF
                    </abbr>{" "}
                    metadata until the extension matches.
                  </p>
                </div>

                <Panel>
                  <Checkbox
                    id="fix-wrong-ext"
                    disabled={isBusy}
                    checked={decisions.fixWrongExtensions}
                    onChange={(v) =>
                      updateDecisions({ fixWrongExtensions: v })
                    }
                    label="Auto-fix wrong extensions in exported copies"
                    description="Renames the exported copy to its true format before writing EXIF metadata. Originals stay untouched."
                  />
                </Panel>
              </div>
            )}

            {selectedId === "corrupted" && (
              <div className="space-y-4">
                <div>
                  <h2 className="ts-section">Corrupted files</h2>
                  <p className="ts-body text-[var(--text-secondary)] mt-1">
                    {scanSummary.corruptedFilesFound.toLocaleString()} empty
                    (0-byte) or unreadable files were found in your sources.
                  </p>
                </div>

                <Panel>
                  <Checkbox
                    id="skip-corrupted"
                    disabled={isBusy}
                    checked={decisions.skipCorrupted}
                    onChange={(v) => updateDecisions({ skipCorrupted: v })}
                    label="Skip corrupted and 0-byte files"
                    description="Leaves unreadable files out of the exported library."
                  />
                </Panel>
              </div>
            )}

            {selectedId === "suspicious" && (
              <div className="space-y-4">
                <div>
                  <h2 className="ts-section">Suspicious dates</h2>
                  <p className="ts-body text-[var(--text-secondary)] mt-1">
                    {scanSummary.suspiciousDatesFound.toLocaleString()} files
                    have impossible Google timestamps (such as 1970 or a future
                    year).
                  </p>
                </div>

                <RadioGroup<SuspiciousDateRule>
                  name="suspicious-date-rule"
                  label="How to handle suspicious dates"
                  disabled={isBusy}
                  value={decisions.suspiciousDateRule}
                  onChange={(v) => updateDecisions({ suspiciousDateRule: v })}
                  options={[
                    {
                      value: "keep_as_is",
                      label: "Ignore bad timestamp (safe)",
                      description:
                        "Exports the file without writing the suspicious Takeout date.",
                    },
                    {
                      value: "fallback_filename",
                      label: "Fallback to filename or folder year",
                      description:
                        "Replaces the suspicious date with a date parsed from the filename or folder.",
                    },
                    {
                      value: "write_anyway",
                      label: "Write Takeout timestamp anyway",
                      description:
                        "Writes the exact timestamp reported in the Google detail file.",
                    },
                  ]}
                />
              </div>
            )}

            {selectedId === "trash" && (
              <div className="space-y-4">
                <div>
                  <h2 className="ts-section">Trash / Bin items</h2>
                  <p className="ts-body text-[var(--text-secondary)] mt-1">
                    {scanSummary.trashFilesFound.toLocaleString()} files were
                    found inside Google Photos Trash or Bin folders.
                  </p>
                </div>

                <Panel>
                  <Checkbox
                    id="skip-trash"
                    disabled={isBusy}
                    checked={decisions.skipTrash}
                    onChange={(v) => updateDecisions({ skipTrash: v })}
                    label="Skip Trash / Bin items"
                    description="Excludes deleted Google Photos items from the exported library."
                  />
                </Panel>
              </div>
            )}

            {selectedId === "timezone" && (
              <div className="space-y-4">
                <div>
                  <h2 className="ts-section">Timezone conversion</h2>
                  <p className="ts-body text-[var(--text-secondary)] mt-1">
                    Google Takeout stores timestamps in UTC. Choose how local
                    capture times and{" "}
                    <abbr
                      title="Metadata stored inside a photo file by your camera or phone, such as date taken and GPS coordinates."
                      className="underline decoration-dotted underline-offset-2 cursor-help"
                    >
                      EXIF
                    </abbr>{" "}
                    timezone offsets are written to exported photos and videos.
                  </p>
                </div>

                <RadioGroup<TimezoneMode>
                  name="timezone-mode"
                  label="Timestamp timezone conversion"
                  disabled={isBusy}
                  value={decisions.timezoneMode}
                  onChange={(v) => updateDecisions({ timezoneMode: v })}
                  options={[
                    {
                      value: "gps_then_local",
                      label: "GPS → Local fallback (recommended)",
                      description:
                        "Uses offline GPS timezone lookup with historical DST, falling back to this computer's local timezone.",
                    },
                    {
                      value: "local",
                      label: "System local timezone",
                      description:
                        "Converts all Takeout UTC timestamps to this computer's local timezone.",
                    },
                    {
                      value: "utc",
                      label: "Keep raw UTC (+00:00)",
                      description:
                        "Writes UTC timestamps directly without shifting to local time.",
                    },
                  ]}
                />
              </div>
            )}

            {selectedId === "tags" && (
              <div className="space-y-4">
                <div>
                  <h2 className="ts-section">Favorites and People tags</h2>
                  <p className="ts-body text-[var(--text-secondary)] mt-1">
                    Choose whether Google Photos favorites and tagged people are
                    written as standard{" "}
                    <abbr
                      title="Extensible Metadata Platform — a standard metadata format used by photo apps for ratings, descriptions, and people keywords."
                      className="underline decoration-dotted underline-offset-2 cursor-help"
                    >
                      XMP
                    </abbr>{" "}
                    metadata.
                  </p>
                </div>

                <Panel className="space-y-4">
                  <Checkbox
                    id="write-favorites"
                    disabled={isBusy}
                    checked={decisions.writeFavorites}
                    onChange={(v) => updateDecisions({ writeFavorites: v })}
                    label="Write Favorites (XMP:Rating=5)"
                    description="Marks starred Google Photos items with a 5-star rating in supported photo viewers."
                  />
                  <div className="border-t border-[var(--border)] pt-4">
                    <Checkbox
                      id="write-people"
                      disabled={isBusy}
                      checked={decisions.writePeopleTags}
                      onChange={(v) => updateDecisions({ writePeopleTags: v })}
                      label="Write People tags (XMP:Subject)"
                      description="Embeds Google Photos face-tag names as searchable XMP keywords."
                    />
                  </div>
                </Panel>
              </div>
            )}

            {/* File List Inspector */}
            {showFileList && (
              <section className="space-y-2.5 pt-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="text-[13px] font-medium text-[var(--text-primary)]">
                    Affected files ({filteredFiles.length.toLocaleString()})
                  </div>

                  <div className="flex flex-wrap items-center gap-2">
                    {selectedId === "missing" &&
                      scanSummary.existingExifFiles.length > 0 && (
                        <div className="flex items-center rounded-[6px] border border-[var(--border)] bg-[var(--surface-2)] p-0.5">
                          {(
                            [
                              { id: "all", label: "All" },
                              { id: "with_exif", label: "Has camera date" },
                              { id: "without_exif", label: "No camera date" },
                            ] as { id: ExifFilter; label: string }[]
                          ).map((tab) => (
                            <button
                              key={tab.id}
                              type="button"
                              onClick={() => setExifFilter(tab.id)}
                              className={`px-2 py-1 rounded-[4px] ts-caption transition-colors duration-120 cursor-pointer ${
                                exifFilter === tab.id
                                  ? "bg-[var(--surface-3)] text-[var(--text-primary)] font-medium"
                                  : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                              }`}
                            >
                              {tab.label}
                            </button>
                          ))}
                        </div>
                      )}

                    {activeFileList.length > 0 && (
                      <div className="relative">
                        <Search
                          className="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none"
                          strokeWidth={1.5}
                        />
                        <input
                          type="text"
                          value={searchQuery}
                          onChange={(e) => setSearchQuery(e.target.value)}
                          placeholder="Filter by name…"
                          aria-label="Filter affected files"
                          className="h-8 pl-8 pr-2.5 w-52 rounded-[6px] bg-[var(--surface-2)] border border-[var(--border-strong)] ts-caption text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                        />
                      </div>
                    )}
                  </div>
                </div>

                {activeFileList.length === 0 ? (
                  <Panel className="ts-caption text-[var(--text-muted)]">
                    No files flagged in this category.
                  </Panel>
                ) : filteredFiles.length === 0 ? (
                  <Panel className="ts-caption text-[var(--text-muted)]">
                    No files match “{searchQuery}”.
                  </Panel>
                ) : (
                  <Panel padded={false} className="overflow-hidden">
                    <div className="max-h-64 overflow-y-auto divide-y divide-[var(--border)]">
                      {visibleFiles.map((filePath) => (
                        <div
                          key={filePath}
                          title={`${filePath} (Right-click to copy)`}
                          onContextMenu={(e) => {
                            e.preventDefault();
                            setFileMenu({
                              x: e.clientX,
                              y: e.clientY,
                              filePath,
                            });
                          }}
                          className="min-h-8 px-3 py-1.5 flex items-center justify-between gap-3 hover:bg-[var(--surface-3)]"
                        >
                          <span className="font-mono ts-caption text-[var(--text-secondary)] truncate select-text">
                            {filePath}
                          </span>
                          {selectedId === "missing" &&
                            existingExifSet.has(filePath) && (
                              <span className="ts-caption text-[var(--text-muted)] shrink-0">
                                Camera date
                              </span>
                            )}
                        </div>
                      ))}
                      {remainingCount > 0 && (
                        <div className="px-3 py-2 ts-caption text-[var(--text-muted)] bg-[var(--surface-1)]">
                          and {remainingCount.toLocaleString()} more
                        </div>
                      )}
                    </div>
                  </Panel>
                )}
              </section>
            )}
          </div>
        </div>
      </div>

      <ContextMenu
        open={Boolean(fileMenu)}
        x={fileMenu?.x ?? 0}
        y={fileMenu?.y ?? 0}
        items={fileMenuItems}
        onClose={() => setFileMenu(null)}
      />
    </PageFrame>
  );
}