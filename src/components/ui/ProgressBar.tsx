export interface ProgressBarProps {
  value?: number;
  indeterminate?: boolean;
  label?: string;
  className?: string;
}

export function ProgressBar({
  value = 0,
  indeterminate = false,
  label = "Progress",
  className = "",
}: ProgressBarProps) {
  const clamped = Math.min(100, Math.max(0, value));

  return (
    <div
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={indeterminate ? undefined : Math.round(clamped)}
      className={`w-full h-2 rounded-full bg-[var(--surface-3)] overflow-hidden ${className}`}
    >
      {indeterminate ? (
        <div className="h-full rounded-full bg-[var(--accent)] ts-progress-indeterminate" />
      ) : (
        <div
          className="h-full rounded-full bg-[var(--accent)] transition-[width] duration-180"
          style={{ width: `${clamped}%` }}
        />
      )}
    </div>
  );
}