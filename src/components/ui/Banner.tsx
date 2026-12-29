import type { ReactNode } from "react";
import { Info, AlertTriangle, AlertCircle, CheckCircle2 } from "lucide-react";

export type BannerTone = "info" | "warning" | "danger" | "success";

export interface BannerProps {
  tone?: BannerTone;
  title?: string;
  children: ReactNode;
  action?: ReactNode;
  className?: string;
}

const TONE_STYLES: Record<
  BannerTone,
  { container: string; iconColor: string; Icon: React.ElementType }
> = {
  info: {
    container: "bg-[var(--info-soft)] border-[var(--info)]/35",
    iconColor: "text-[var(--info)]",
    Icon: Info,
  },
  warning: {
    container: "bg-[var(--warning-soft)] border-[var(--warning)]/35",
    iconColor: "text-[var(--warning)]",
    Icon: AlertTriangle,
  },
  danger: {
    container: "bg-[var(--danger-soft)] border-[var(--danger)]/35",
    iconColor: "text-[var(--danger)]",
    Icon: AlertCircle,
  },
  success: {
    container: "bg-[var(--success-soft)] border-[var(--success)]/35",
    iconColor: "text-[var(--success)]",
    Icon: CheckCircle2,
  },
};

export function Banner({
  tone = "info",
  title,
  children,
  action,
  className = "",
}: BannerProps) {
  const { container, iconColor, Icon } = TONE_STYLES[tone];

  return (
    <div
      role={tone === "danger" || tone === "warning" ? "alert" : "status"}
      className={`rounded-[8px] border px-3.5 py-2.5 flex items-start justify-between gap-3 ${container} ${className}`}
    >
      <div className="flex items-start gap-2.5 min-w-0">
        <Icon
          className={`w-4 h-4 shrink-0 mt-0.5 ${iconColor}`}
          strokeWidth={1.5}
        />
        <div className="min-w-0 text-[13px] leading-5 text-[var(--text-primary)]">
          {title && <div className="font-semibold">{title}</div>}
          <div className={title ? "text-[var(--text-secondary)] mt-0.5" : ""}>
            {children}
          </div>
        </div>
      </div>

      {action && <div className="shrink-0 flex items-center">{action}</div>}
    </div>
  );
}