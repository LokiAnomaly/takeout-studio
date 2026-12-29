import { X, Info, CheckCircle2, AlertTriangle, AlertCircle } from "lucide-react";
import type { BannerTone } from "./Banner";

export interface ToastProps {
  open: boolean;
  tone?: BannerTone;
  title: string;
  description?: string;
  actionLabel?: string;
  onAction?: () => void;
  onClose: () => void;
}

const ICONS: Record<BannerTone, { Icon: React.ElementType; color: string }> = {
  info: { Icon: Info, color: "text-[var(--info)]" },
  success: { Icon: CheckCircle2, color: "text-[var(--success)]" },
  warning: { Icon: AlertTriangle, color: "text-[var(--warning)]" },
  danger: { Icon: AlertCircle, color: "text-[var(--danger)]" },
};

export function Toast({
  open,
  tone = "info",
  title,
  description,
  actionLabel,
  onAction,
  onClose,
}: ToastProps) {
  if (!open) return null;

  const { Icon, color } = ICONS[tone];

  return (
    <div
      role="status"
      aria-live="polite"
      className="fixed bottom-4 right-4 z-40 overlay-glass rounded-[8px] px-3.5 py-3 w-[340px] max-w-[calc(100vw-2rem)] flex items-start gap-2.5"
    >
      <Icon className={`w-4 h-4 shrink-0 mt-0.5 ${color}`} strokeWidth={1.5} />

      <div className="min-w-0 flex-1">
        <div className="text-[13px] font-medium text-[var(--text-primary)] leading-5">
          {title}
        </div>
        {description && (
          <div className="ts-caption text-[var(--text-secondary)] mt-0.5">
            {description}
          </div>
        )}
        {actionLabel && onAction && (
          <button
            type="button"
            onClick={onAction}
            className="mt-2 ts-caption font-medium text-[var(--text-primary)] underline underline-offset-2 hover:opacity-80 cursor-pointer"
          >
            {actionLabel}
          </button>
        )}
      </div>

      <button
        type="button"
        onClick={onClose}
        aria-label="Dismiss notification"
        className="p-1 rounded-[4px] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-3)] transition-colors duration-120 cursor-pointer shrink-0"
      >
        <X className="w-3.5 h-3.5" strokeWidth={1.5} />
      </button>
    </div>
  );
}