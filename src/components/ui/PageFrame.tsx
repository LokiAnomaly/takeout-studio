import type { ReactNode } from "react";

export interface PageFrameProps {
  title: string;
  subtitle?: string;
  headerRight?: ReactNode;
  children: ReactNode;
  actionBarLeft?: ReactNode;
  actionBarRight?: ReactNode;
  contentClassName?: string;
}

export function PageFrame({
  title,
  subtitle,
  headerRight,
  children,
  actionBarLeft,
  actionBarRight,
  contentClassName = "",
}: PageFrameProps) {
  const hasActionBar = Boolean(actionBarLeft || actionBarRight);

  return (
    <div className="h-full min-h-0 flex flex-col">
      {/* Page Header */}
      <header className="shrink-0 px-6 pt-6 pb-4 border-b border-[var(--border)] flex items-start justify-between gap-4">
        <div className="min-w-0">
          <h1 className="ts-title text-[var(--text-primary)]">{title}</h1>
          {subtitle && (
            <p className="ts-body text-[var(--text-secondary)] mt-1">
              {subtitle}
            </p>
          )}
        </div>
        {headerRight && (
          <div className="shrink-0 flex items-center gap-2">{headerRight}</div>
        )}
      </header>

      {/* Scrolling Content Area */}
      <div className={`flex-1 min-h-0 overflow-y-auto p-6 ${contentClassName}`}>
        {children}
      </div>

      {/* Fixed Bottom Action Bar */}
      {hasActionBar && (
        <footer className="shrink-0 px-6 py-3 border-t border-[var(--border)] bg-[var(--surface-1)] flex items-center justify-between gap-4">
          <div className="min-w-0 ts-caption text-[var(--text-secondary)]">
            {actionBarLeft}
          </div>
          <div className="shrink-0 flex items-center gap-2">
            {actionBarRight}
          </div>
        </footer>
      )}
    </div>
  );
}