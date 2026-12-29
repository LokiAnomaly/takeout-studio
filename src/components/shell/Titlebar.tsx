import { Minus, Square, X } from "lucide-react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isMac, isWindows } from "../../utils/format";

const appWindow = getCurrentWindow();

export function Titlebar() {
  if (!isWindows && !isMac) {
    return null;
  }

  if (isMac) {
    return (
      <header
        data-tauri-drag-region
        className="h-10 shrink-0 flex items-center justify-between pl-20 pr-4 bg-[var(--bg-canvas)] text-[var(--text-secondary)] select-none"
      >
        <div
          data-tauri-drag-region
          className="flex items-center gap-2 text-xs font-medium tracking-tight"
        >
          <img
            src="/icon.png"
            alt=""
            className="w-4 h-4 object-contain pointer-events-none"
          />
          <span>Takeout Studio</span>
        </div>
        <div data-tauri-drag-region className="flex-1 h-full" />
      </header>
    );
  }

  return (
    <header
      data-tauri-drag-region
      className="h-9 shrink-0 flex items-center justify-between pl-4 bg-[var(--bg-canvas)] text-[var(--text-secondary)] select-none"
    >
      <div
        data-tauri-drag-region
        className="flex items-center gap-2 text-xs font-medium tracking-tight"
      >
        <img
          src="/icon.png"
          alt=""
          className="w-4 h-4 object-contain pointer-events-none"
        />
        <span>Takeout Studio</span>
      </div>

      <div className="flex items-center h-full">
        <button
          type="button"
          onClick={() => appWindow.minimize()}
          aria-label="Minimize window"
          className="h-full w-11 flex items-center justify-center hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)] transition-colors duration-120 cursor-pointer"
        >
          <Minus className="w-4 h-4" strokeWidth={1.5} />
        </button>
        <button
          type="button"
          onClick={() => appWindow.toggleMaximize()}
          aria-label="Toggle maximize window"
          className="h-full w-11 flex items-center justify-center hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)] transition-colors duration-120 cursor-pointer"
        >
          <Square className="w-3.5 h-3.5" strokeWidth={1.5} />
        </button>
        <button
          type="button"
          onClick={() => appWindow.close()}
          aria-label="Close window"
          className="h-full w-11 flex items-center justify-center hover:bg-[var(--danger)] hover:text-white transition-colors duration-120 cursor-pointer"
        >
          <X className="w-4 h-4" strokeWidth={1.5} />
        </button>
      </div>
    </header>
  );
}