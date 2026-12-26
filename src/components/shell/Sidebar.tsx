import {
  LayoutGrid,
  FolderInput,
  SlidersHorizontal,
  PlayCircle,
  FileText,
  Settings,
  Sun,
  Moon,
  HardDrive,
} from "lucide-react";
import {
  useWorkspaceStore,
  NavSection,
  ThemeId,
} from "../../store/useWorkspaceStore";

const NAV_ITEMS: { id: NavSection; label: string; icon: React.ElementType }[] = [
  { id: "overview", label: "Overview", icon: LayoutGrid },
  { id: "import", label: "Import & Analyze", icon: FolderInput },
  { id: "review", label: "Review", icon: SlidersHorizontal },
  { id: "process", label: "Process & Export", icon: PlayCircle },
  { id: "reports", label: "Reports", icon: FileText },
  { id: "settings", label: "Settings", icon: Settings },
];

const THEMES: { id: ThemeId; swatch: string; label: string }[] = [
  { id: "mono", swatch: "#e5e5e5", label: "Monochrome" },
  { id: "stone", swatch: "#cbbba8", label: "Warm Stone" },
  { id: "clay", swatch: "#c9a79e", label: "Soft Clay" },
  { id: "sage", swatch: "#a5b8af", label: "Ash Sage" },
];

export function Sidebar() {
  const { activeNav, setActiveNav, theme, setTheme, mode, toggleMode } =
    useWorkspaceStore();

  return (
    <aside className="liquid-glass w-60 shrink-0 flex flex-col justify-between p-4 m-3 rounded-2xl">
      <div>
        {/* Brand Header */}
        <div className="px-2 pb-5 mb-4 border-b border-[var(--border-hairline)]">
          <div className="text-sm font-semibold tracking-tight">
            Takeout Studio
          </div>
          <div className="text-xs text-[var(--text-muted)] mt-0.5">
            Local photo archive utility
          </div>
        </div>

        {/* Workflow Navigation */}
        <nav className="space-y-1" aria-label="Primary Navigation">
          {NAV_ITEMS.map(({ id, label, icon: Icon }) => {
            const active = activeNav === id;
            return (
              <button
                key={id}
                onClick={() => setActiveNav(id)}
                className={`w-full flex items-center gap-3 px-3 py-2 rounded-xl text-sm transition-colors cursor-pointer ${
                  active
                    ? "bg-[var(--accent)] text-[var(--accent-fg)] font-medium"
                    : "text-[var(--text-secondary)] hover:bg-[var(--surface-glass-hover)] hover:text-[var(--text-primary)]"
                }`}
              >
                <Icon className="w-4 h-4 shrink-0" />
                <span>{label}</span>
              </button>
            );
          })}
        </nav>
      </div>

      {/* Bottom: Theme Swatches + Local Status */}
      <div className="space-y-3 pt-4 border-t border-[var(--border-hairline)]">
        <div className="flex items-center justify-between px-1">
          <div className="flex items-center gap-2">
            {THEMES.map((t) => (
              <button
                key={t.id}
                title={t.label}
                aria-label={`Switch to ${t.label} theme`}
                onClick={() => setTheme(t.id)}
                className={`w-4 h-4 rounded-full transition-transform cursor-pointer ${
                  theme === t.id
                    ? "ring-2 ring-[var(--text-primary)] ring-offset-2 ring-offset-[var(--bg-canvas)] scale-110"
                    : "opacity-65 hover:opacity-100"
                }`}
                style={{ backgroundColor: t.swatch }}
              />
            ))}
          </div>

          <button
            onClick={toggleMode}
            title="Toggle dark/light mode"
            aria-label="Toggle dark or light mode"
            className="p-1.5 rounded-lg text-[var(--text-secondary)] hover:bg-[var(--surface-glass-hover)] cursor-pointer"
          >
            {mode === "dark" ? (
              <Sun className="w-4 h-4" />
            ) : (
              <Moon className="w-4 h-4" />
            )}
          </button>
        </div>

        <div className="matte-surface rounded-xl p-2.5 flex items-center gap-2.5 text-xs text-[var(--text-secondary)]">
          <HardDrive className="w-3.5 h-3.5 shrink-0 text-[var(--text-muted)]" />
          <span>Offline · Source read-only</span>
        </div>
      </div>
    </aside>
  );
}