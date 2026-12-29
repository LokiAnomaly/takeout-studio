import {
  FolderInput,
  SlidersHorizontal,
  PlayCircle,
  CheckCircle2,
  Settings,
  Check,
  Lock,
  Loader2,
  ShieldCheck,
  AlertTriangle,
} from "lucide-react";
import {
  useWorkspaceStore,
  areSourcesStale,
  type NavSection,
} from "../../store/useWorkspaceStore";
import { isMac } from "../../utils/format";

type StepStatus = "not_started" | "current" | "complete" | "locked";

interface StepConfig {
  num: number;
  nav: NavSection;
  label: string;
  icon: React.ElementType;
  status: StepStatus;
  busy?: boolean;
  hasWarning?: boolean;
  hasBadge?: boolean;
  tooltip: string;
  statusLabel: string;
}

const modKey = isMac ? "⌘" : "Ctrl+";

export function Sidebar() {
  const activeNav = useWorkspaceStore((s) => s.activeNav);
  const setActiveNav = useWorkspaceStore((s) => s.setActiveNav);
  const selectedPaths = useWorkspaceStore((s) => s.selectedPaths);
  const scanSummary = useWorkspaceStore((s) => s.scanSummary);
  const isScanning = useWorkspaceStore((s) => s.isScanning);
  const isProcessing = useWorkspaceStore((s) => s.isProcessing);
  const approved = useWorkspaceStore((s) => s.decisions.approved);
  const processReport = useWorkspaceStore((s) => s.processReport);
  const unseenDoneBadge = useWorkspaceStore((s) => s.unseenDoneBadge);

  const sourcesStale = areSourcesStale(selectedPaths, scanSummary);
  const hasValidScan = Boolean(scanSummary && !sourcesStale);

  const sourcesActive = activeNav === "import" || activeNav === "overview";
  const reviewLocked = !hasValidScan || isScanning;
  const exportLocked = (!hasValidScan || !approved) && !isProcessing;
  const doneLocked = !processReport;

  const doneHasWarning = Boolean(
    processReport &&
      (processReport.cancelled || processReport.errors.length > 0)
  );

  const steps: StepConfig[] = [
    {
      num: 1,
      nav: "import",
      label: "Sources",
      icon: FolderInput,
      status: sourcesActive
        ? "current"
        : hasValidScan && !isScanning
        ? "complete"
        : "not_started",
      busy: isScanning,
      hasWarning: sourcesStale,
      tooltip: sourcesStale
        ? `1. Sources (${modKey}1) — Sources changed, analyze again`
        : `1. Sources (${modKey}1)`,
      statusLabel: isScanning
        ? "Scanning…"
        : sourcesStale
        ? "Needs scan"
        : hasValidScan
        ? "Analyzed"
        : "Not started",
    },
    {
      num: 2,
      nav: "review",
      label: "Review",
      icon: SlidersHorizontal,
      status: reviewLocked
        ? "locked"
        : activeNav === "review"
        ? "current"
        : approved
        ? "complete"
        : "not_started",
      tooltip: reviewLocked
        ? isScanning
          ? "2. Review — Wait for source analysis to finish"
          : sourcesStale
          ? "2. Review — Sources changed; analyze again first"
          : "2. Review — Add and analyze your Takeout sources first"
        : `2. Review (${modKey}2)`,
      statusLabel: reviewLocked
        ? "Locked"
        : approved
        ? "Confirmed"
        : "Ready",
    },
    {
      num: 3,
      nav: "process",
      label: "Export",
      icon: PlayCircle,
      status: exportLocked
        ? "locked"
        : activeNav === "process"
        ? "current"
        : processReport && !doneHasWarning
        ? "complete"
        : "not_started",
      busy: isProcessing,
      tooltip: exportLocked
        ? !scanSummary
          ? "3. Export — Analyze your sources first"
          : sourcesStale
          ? "3. Export — Sources changed; analyze again first"
          : "3. Export — Confirm your rules in Review first"
        : isProcessing
        ? `3. Export (${modKey}3) — Export running`
        : `3. Export (${modKey}3)`,
      statusLabel: exportLocked
        ? "Locked"
        : isProcessing
        ? "Running…"
        : processReport
        ? doneHasWarning
          ? processReport.cancelled
            ? "Paused"
            : "With errors"
          : "Finished"
        : "Ready",
    },
    {
      num: 4,
      nav: "reports",
      label: "Done",
      icon: CheckCircle2,
      status: doneLocked
        ? "locked"
        : activeNav === "reports"
        ? "current"
        : "complete",
      hasWarning: doneHasWarning,
      hasBadge: unseenDoneBadge && !doneLocked,
      tooltip: doneLocked
        ? "4. Done — Run an export to see the summary"
        : `4. Done (${modKey}4)`,
      statusLabel: doneLocked
        ? "Locked"
        : processReport?.cancelled
        ? "Paused"
        : processReport && processReport.errors.length > 0
        ? `${processReport.errors.length} errors`
        : "Completed",
    },
  ];

  const settingsActive = activeNav === "settings";

  return (
    <aside className="w-[68px] min-[1100px]:w-[220px] shrink-0 bg-[var(--bg-canvas)] border-r border-[var(--border)] flex flex-col justify-between py-4 px-2 min-[1100px]:px-3 transition-[width] duration-180">
      <div className="space-y-4">
        {/* App Header */}
        <div className="px-2 pb-3 border-b border-[var(--border)] flex items-center justify-center min-[1100px]:justify-start gap-2.5">
          <img
            src="/icon.png"
            alt=""
            className="w-5 h-5 object-contain shrink-0"
          />
          <div className="hidden min-[1100px]:block min-w-0">
            <div className="text-[13px] font-semibold tracking-tight text-[var(--text-primary)] truncate">
              Takeout Studio
            </div>
            <div className="ts-caption text-[var(--text-muted)] truncate">
              Photo archive tool
            </div>
          </div>
        </div>

        {/* 4-Step Workflow Navigation */}
        <nav className="space-y-1" aria-label="Workflow steps">
          {steps.map((step) => {
            const Icon = step.icon;
            const isLocked = step.status === "locked";
            const isCurrent = step.status === "current";
            const isComplete = step.status === "complete";

            return (
              <button
                key={step.nav}
                type="button"
                disabled={isLocked}
                aria-current={isCurrent ? "step" : undefined}
                title={step.tooltip}
                onClick={() => {
                  if (!isLocked) setActiveNav(step.nav);
                }}
                className={`relative w-full flex items-center justify-center min-[1100px]:justify-between gap-2.5 px-2 min-[1100px]:px-3 py-2 rounded-[6px] text-left transition-colors duration-120 ${
                  isCurrent
                    ? "bg-[var(--surface-3)] text-[var(--text-primary)]"
                    : isLocked
                    ? "text-[var(--text-muted)] opacity-45 cursor-not-allowed"
                    : "text-[var(--text-secondary)] hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)] cursor-pointer"
                }`}
              >
                {isCurrent && (
                  <span
                    aria-hidden="true"
                    className="absolute left-0 top-1.5 bottom-1.5 w-[2px] rounded-full bg-[var(--accent)]"
                  />
                )}

                <div className="flex items-center gap-2.5 min-w-0">
                  <div className="relative flex items-center justify-center shrink-0">
                    <Icon className="w-4 h-4" strokeWidth={1.5} />
                    <span className="min-[1100px]:hidden absolute -top-1.5 -right-2 ts-caption font-semibold text-[var(--text-muted)] leading-none">
                      {step.num}
                    </span>
                    {step.hasBadge && (
                      <span
                        aria-label="New export result"
                        className="min-[1100px]:hidden absolute -bottom-0.5 -right-1.5 w-2 h-2 rounded-full bg-[var(--accent)]"
                      />
                    )}
                  </div>

                  <div className="hidden min-[1100px]:block min-w-0">
                    <div className="text-[13px] font-medium leading-tight truncate">
                      {step.num}. {step.label}
                    </div>
                    <div className="ts-caption text-[var(--text-muted)] truncate">
                      {step.statusLabel}
                    </div>
                  </div>
                </div>

                {/* Status glyph on wide sidebar */}
                <span className="hidden min-[1100px]:flex items-center gap-1.5 shrink-0">
                  {step.hasBadge && (
                    <span
                      aria-label="New export result"
                      className="w-2 h-2 rounded-full bg-[var(--accent)]"
                    />
                  )}
                  {step.busy ? (
                    <Loader2
                      className="w-3.5 h-3.5 animate-spin text-[var(--info)]"
                      strokeWidth={1.75}
                    />
                  ) : step.hasWarning && !isLocked ? (
                    <AlertTriangle
                      className="w-3.5 h-3.5 text-[var(--warning)]"
                      strokeWidth={1.75}
                    />
                  ) : isLocked ? (
                    <Lock className="w-3.5 h-3.5" strokeWidth={1.5} />
                  ) : isComplete ? (
                    <Check
                      className="w-3.5 h-3.5 text-[var(--success)]"
                      strokeWidth={2}
                    />
                  ) : null}
                </span>
              </button>
            );
          })}
        </nav>
      </div>

      {/* Bottom: Settings + Read-Only Promise */}
      <div className="space-y-3 pt-3 border-t border-[var(--border)]">
        <button
          type="button"
          aria-current={settingsActive ? "page" : undefined}
          title={`Settings (${modKey},)`}
          onClick={() => setActiveNav("settings")}
          className={`relative w-full flex items-center justify-center min-[1100px]:justify-start gap-2.5 px-2 min-[1100px]:px-3 py-2 rounded-[6px] text-[13px] font-medium transition-colors duration-120 cursor-pointer ${
            settingsActive
              ? "bg-[var(--surface-3)] text-[var(--text-primary)]"
              : "text-[var(--text-secondary)] hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)]"
          }`}
        >
          {settingsActive && (
            <span
              aria-hidden="true"
              className="absolute left-0 top-1.5 bottom-1.5 w-[2px] rounded-full bg-[var(--accent)]"
            />
          )}
          <Settings className="w-4 h-4 shrink-0" strokeWidth={1.5} />
          <span className="hidden min-[1100px]:inline">Settings</span>
        </button>

        <div
          title="Offline. Originals are never changed."
          className="px-2 py-1.5 flex items-center justify-center min-[1100px]:justify-start gap-2 ts-caption text-[var(--text-muted)]"
        >
          <ShieldCheck
            className="w-4 h-4 shrink-0 text-[var(--text-muted)]"
            strokeWidth={1.5}
          />
          <span className="hidden min-[1100px]:inline leading-snug">
            Offline. Originals are never changed.
          </span>
        </div>
      </div>
    </aside>
  );
}