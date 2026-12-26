import { invoke } from "@tauri-apps/api/core";
import {
  Sun,
  Moon,
  Shield,
  Palette,
  Cpu,
  User,
  ExternalLink,
} from "lucide-react";
import { useWorkspaceStore, ThemeId } from "../store/useWorkspaceStore";

const THEMES: { id: ThemeId; name: string; desc: string }[] = [
  { id: "mono", name: "Monochrome", desc: "Pure black & white editorial" },
  { id: "stone", name: "Warm Stone", desc: "Subtle sand & greige mineral" },
  { id: "clay", name: "Soft Clay", desc: "Muted terracotta & blush nude" },
  { id: "sage", name: "Ash Sage", desc: "Desaturated mineral green" },
];

export function SettingsScreen() {
  const { theme, mode, setTheme, toggleMode } = useWorkspaceStore();

  function handleOpenUrl(url: string) {
    invoke("open_url", { url }).catch(() => {});
  }

  return (
    <div className="w-full space-y-6">
      <div>
        <h1 className="text-xl font-semibold tracking-tight">Settings</h1>
        <p className="text-sm text-[var(--text-secondary)] mt-1">
          Appearance preferences, local processing guarantees, and app info.
        </p>
      </div>

      {/* Appearance */}
      <div className="liquid-glass rounded-2xl p-5 space-y-4">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2 text-sm font-semibold">
            <Palette className="w-4 h-4 text-[var(--text-secondary)]" />
            <span>Theme & color mode</span>
          </div>

          <button
            onClick={toggleMode}
            className="px-3.5 py-2 rounded-xl text-xs font-medium matte-surface hover:bg-[var(--surface-glass-hover)] flex items-center gap-2 cursor-pointer"
          >
            {mode === "dark" ? (
              <>
                <Sun className="w-3.5 h-3.5" />
                <span>Switch to Light</span>
              </>
            ) : (
              <>
                <Moon className="w-3.5 h-3.5" />
                <span>Switch to Dark</span>
              </>
            )}
          </button>
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-2 md:grid-cols-4 gap-2.5">
          {THEMES.map((t) => {
            const active = theme === t.id;
            return (
              <button
                key={t.id}
                onClick={() => setTheme(t.id)}
                className={`text-left p-3.5 rounded-xl border transition-colors cursor-pointer ${
                  active
                    ? "bg-[var(--accent-soft)] border-[var(--accent)]"
                    : "matte-surface hover:bg-[var(--surface-glass-hover)]"
                }`}
              >
                <div className="text-xs font-semibold">{t.name}</div>
                <div className="text-xs text-[var(--text-muted)] mt-1">
                  {t.desc}
                </div>
              </button>
            );
          })}
        </div>
      </div>

      {/* Safety Guardrails */}
      <div className="liquid-glass rounded-2xl p-5 space-y-3">
        <div className="flex items-center gap-2 text-sm font-semibold">
          <Shield className="w-4 h-4 text-[var(--text-secondary)]" />
          <span>Safety & privacy guarantees</span>
        </div>
        <ul className="space-y-2 text-xs text-[var(--text-secondary)]">
          <li className="matte-surface rounded-xl px-4 py-3">
            <strong className="text-[var(--text-primary)]">
              100% Local & Offline:
            </strong>{" "}
            No photos, metadata, or telemetry ever leave your machine.
          </li>
          <li className="matte-surface rounded-xl px-4 py-3">
            <strong className="text-[var(--text-primary)]">
              Read-only source:
            </strong>{" "}
            Your original Google Takeout folder is never modified or deleted.
            All exports write to a separate destination directory.
          </li>
        </ul>
      </div>

      {/* Engine Info */}
      <div className="liquid-glass rounded-2xl p-5 space-y-2">
        <div className="flex items-center gap-2 text-sm font-semibold">
          <Cpu className="w-4 h-4 text-[var(--text-secondary)]" />
          <span>Engine stack</span>
        </div>
        <p className="text-xs text-[var(--text-muted)] leading-relaxed">
          Takeout Studio v0.1.0 · Tauri v2 + Rust parallel scanner (jwalk),
          BLAKE3 deduplication (rayon), and persistent exiftool -stay_open
          metadata writer.
        </p>
      </div>

      {/* About & Author */}
      <div className="liquid-glass rounded-2xl p-5 space-y-4">
        <div className="flex items-center gap-2 text-sm font-semibold">
          <User className="w-4 h-4 text-[var(--text-secondary)]" />
          <span>About</span>
        </div>

        <div className="matte-surface rounded-xl p-4 flex flex-col sm:flex-row sm:items-center justify-between gap-4">
          <div className="space-y-0.5">
            <div className="text-sm font-semibold text-[var(--text-primary)]">
              Anshuman Tripathy
            </div>
            <div className="text-xs text-[var(--text-muted)]">
              @nuweshhh · Built for clean, local-first Google Photos archive
              restoration
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <button
              onClick={() => handleOpenUrl("https://github.com/nuweshhh")}
              className="px-3.5 py-2 rounded-xl text-xs font-medium matte-surface hover:bg-[var(--surface-glass-hover)] flex items-center gap-1.5 cursor-pointer"
            >
              <span>GitHub Profile</span>
              <ExternalLink className="w-3.5 h-3.5" />
            </button>
            <button
              onClick={() =>
                handleOpenUrl("https://github.com/nuweshhh/takeout-studio")
              }
              className="px-3.5 py-2 rounded-xl text-xs font-medium bg-[var(--accent)] text-[var(--accent-fg)] flex items-center gap-1.5 cursor-pointer"
            >
              <span>Repository</span>
              <ExternalLink className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}