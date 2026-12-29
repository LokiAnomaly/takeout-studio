import type { HTMLAttributes } from "react";

export interface PanelProps extends HTMLAttributes<HTMLDivElement> {
  padded?: boolean;
}

export function Panel({
  padded = true,
  className = "",
  children,
  ...props
}: PanelProps) {
  return (
    <div
      className={`bg-[var(--surface-2)] border border-[var(--border)] rounded-[8px] ${
        padded ? "p-4" : ""
      } ${className}`}
      {...props}
    >
      {children}
    </div>
  );
}