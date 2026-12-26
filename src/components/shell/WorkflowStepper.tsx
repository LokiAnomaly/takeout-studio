import { Check } from "lucide-react";
import { useWorkspaceStore } from "../../store/useWorkspaceStore";

const STAGES = [
  { id: 1, label: "Import" },
  { id: 2, label: "Analyze" },
  { id: 3, label: "Review" },
  { id: 4, label: "Process" },
  { id: 5, label: "Verify & Export" },
];

export function WorkflowStepper() {
  const { scanSummary, isProcessing, decisions, processReport } =
  useWorkspaceStore();

  const currentStage = !scanSummary
    ? 1
    : processReport
    ? 5
    : isProcessing || decisions.approved
    ? 4
    : 3;

  return (
    <div className="liquid-glass rounded-2xl px-5 py-3.5 flex items-center justify-between gap-2">
      {STAGES.map((stage, idx) => {
        const isDone = stage.id < currentStage;
        const isCurrent = stage.id === currentStage;

        return (
          <div key={stage.id} className="flex items-center flex-1 last:flex-none">
            <div className="flex items-center gap-2.5">
              <div
                className={`w-6 h-6 rounded-full flex items-center justify-center text-xs font-medium border ${
                  isDone
                    ? "bg-[var(--accent-soft)] border-[var(--accent)] text-[var(--text-primary)]"
                    : isCurrent
                    ? "bg-[var(--accent)] border-[var(--accent)] text-[var(--accent-fg)]"
                    : "border-[var(--border-hairline)] text-[var(--text-muted)]"
                }`}
              >
                {isDone ? <Check className="w-3.5 h-3.5" /> : stage.id}
              </div>
              <span
                className={`text-xs font-medium whitespace-nowrap ${
                  isCurrent || isDone
                    ? "text-[var(--text-primary)]"
                    : "text-[var(--text-muted)]"
                }`}
              >
                {stage.label}
              </span>
            </div>

            {idx < STAGES.length - 1 && (
              <div className="flex-1 h-px bg-[var(--border-hairline)] mx-3" />
            )}
          </div>
        );
      })}
    </div>
  );
}