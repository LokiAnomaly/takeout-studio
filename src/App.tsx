import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useWorkspaceStore, type UpdateInfo } from "./store/useWorkspaceStore";
import { Titlebar } from "./components/shell/Titlebar";
import { Sidebar } from "./components/shell/Sidebar";
import { WorkflowStepper } from "./components/shell/WorkflowStepper";
import { UpdateModal } from "./components/UpdateModal";
import { OverviewScreen } from "./screens/OverviewScreen";
import { ImportAnalyzeScreen } from "./screens/ImportAnalyzeScreen";
import { ReviewScreen } from "./screens/ReviewScreen";
import { ProcessExportScreen } from "./screens/ProcessExportScreen";
import { ReportsScreen } from "./screens/ReportsScreen";
import { SettingsScreen } from "./screens/SettingsScreen";

export default function App() {
  const {
    theme,
    mode,
    activeNav,
    autoCheckUpdates,
    updateInfo,
    setUpdateInfo,
  } = useWorkspaceStore();

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    document.documentElement.setAttribute("data-mode", mode);
  }, [theme, mode]);

  useEffect(() => {
    if (!autoCheckUpdates) return;
    invoke<UpdateInfo>("check_for_update")
      .then((info) => {
        if (info.hasUpdate) {
          setUpdateInfo(info);
        }
      })
      .catch(() => {
        // Fail silently on startup if offline or rate-limited
      });
  }, []);

  return (
    <div className="h-screen w-screen flex flex-col overflow-hidden bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      <Titlebar />

      <div className="flex-1 flex min-h-0 overflow-hidden p-3 pt-0 gap-3">
        <Sidebar />

        <main className="flex-1 flex flex-col min-w-0 gap-3 overflow-y-auto">
          <WorkflowStepper />

          <section className="flex-1 matte-surface rounded-2xl p-6 flex flex-col">
            {activeNav === "overview" ? (
              <OverviewScreen />
            ) : activeNav === "import" ? (
              <ImportAnalyzeScreen />
            ) : activeNav === "review" ? (
              <ReviewScreen />
            ) : activeNav === "process" ? (
              <ProcessExportScreen />
            ) : activeNav === "reports" ? (
              <ReportsScreen />
            ) : (
              <SettingsScreen />
            )}
          </section>
        </main>
      </div>

      {updateInfo && (
        <UpdateModal info={updateInfo} onClose={() => setUpdateInfo(null)} />
      )}
    </div>
  );
}