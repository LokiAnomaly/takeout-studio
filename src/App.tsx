import { useEffect } from "react";
import { FolderOpen } from "lucide-react";
import { useWorkspaceStore } from "./store/useWorkspaceStore";
import { Titlebar } from "./components/shell/Titlebar";
import { Sidebar } from "./components/shell/Sidebar";
import { WorkflowStepper } from "./components/shell/WorkflowStepper";
import { ImportAnalyzeScreen } from "./screens/ImportAnalyzeScreen";

export default function App() {
  const { theme, mode, activeNav, setActiveNav, scanSummary } =
    useWorkspaceStore();

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    document.documentElement.setAttribute("data-mode", mode);
  }, [theme, mode]);

  return (
    <div className="h-screen w-screen flex flex-col overflow-hidden text-[var(--text-primary)]">
      <Titlebar />

      <div className="flex-1 flex min-h-0 overflow-hidden p-3 pt-0 gap-3">
        <Sidebar />

        <main className="flex-1 flex flex-col min-w-0 gap-3 overflow-y-auto">
          <WorkflowStepper />

          <section className="flex-1 matte-surface rounded-2xl p-6 flex flex-col overflow-y-auto">
            {activeNav === "import" ? (
              <ImportAnalyzeScreen />
            ) : !scanSummary && activeNav === "overview" ? (
              <div className="m-auto max-w-md text-center space-y-4">
                <div className="w-12 h-12 rounded-2xl liquid-glass mx-auto flex items-center justify-center">
                  <FolderOpen className="w-5 h-5 text-[var(--text-primary)]" />
                </div>
                <h1 className="text-xl font-semibold tracking-tight">
                  No Takeout archive loaded
                </h1>
                <p className="text-sm text-[var(--text-secondary)]">
                  Select an extracted Google Photos Takeout folder to scan media
                  files, pair JSON metadata, and review any flagged items before
                  writing to a new output directory.
                </p>
                <button
                  onClick={() => setActiveNav("import")}
                  className="px-4 py-2 rounded-xl text-sm font-medium bg-[var(--accent)] text-[var(--accent-fg)] hover:opacity-90 transition-opacity cursor-pointer"
                >
                  Import Takeout folder
                </button>
              </div>
            ) : (
              <div className="text-sm text-[var(--text-secondary)]">
                Active screen:{" "}
                <strong className="text-[var(--text-primary)]">
                  {activeNav}
                </strong>
              </div>
            )}
          </section>
        </main>
      </div>
    </div>
  );
}