import { Minus, Square, X } from "lucide-react";
import { getCurrentWindow } from "@tauri-apps/api/window";

const appWindow = getCurrentWindow();
const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
const isWindows = /Windows/i.test(ua);
const isMac = /Macintosh|Mac OS X/i.test(ua);

export function Titlebar() {
  if (!isWindows && !isMac) {
    return null;
  }

  if (isMac) {
    return (
      <header
        data-tauri-drag-region
        className="h-10 shrink-0 flex items-center justify-between pl-20 pr-4 text-[var(--text-secondary)] select-none"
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
      className="h-9 shrink-0 flex items-center justify-between pl-4 text-[var(--text-secondary)] select-none"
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
          onClick={() => appWindow.minimize()}
          aria-label="Minimize"
          className="h-full w-11 flex items-center justify-center hover:bg-[var(--surface-glass-hover)] hover:text-[var(--text-primary)] transition-colors cursor-pointer"
        >
          <Minus className="w-3.5 h-3.5" />
        </button>
        <button
          onClick={() => appWindow.toggleMaximize()}
          aria-label="Maximize"
          className="h-full w-11 flex items-center justify-center hover:bg-[var(--surface-glass-hover)] hover:text-[var(--text-primary)] transition-colors cursor-pointer"
        >
          <Square className="w-3 h-3" />
        </button>
        <button
          onClick={() => appWindow.close()}
          aria-label="Close"
          className="h-full w-11 flex items-center justify-center hover:bg-red-500/80 hover:text-white transition-colors cursor-pointer"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </header>
  );
}