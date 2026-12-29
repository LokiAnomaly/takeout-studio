import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { Upload } from "lucide-react";
import {
  useWorkspaceStore,
  areSourcesStale,
  type ProcessProgress,
  type UpdateInfo,
} from "./store/useWorkspaceStore";
import { Titlebar } from "./components/shell/Titlebar";
import { Sidebar } from "./components/shell/Sidebar";
import { UpdateModal } from "./components/UpdateModal";
import { Toast } from "./components/ui";
import { ImportAnalyzeScreen } from "./screens/ImportAnalyzeScreen";
import { ReviewScreen } from "./screens/ReviewScreen";
import { ProcessExportScreen } from "./screens/ProcessExportScreen";
import { ReportsScreen } from "./screens/ReportsScreen";
import { SettingsScreen } from "./screens/SettingsScreen";
import { basename, isArchivePath } from "./utils/format";

const UNSUPPORTED_FILE_EXTS = new Set([
  ".jpg",
  ".jpeg",
  ".png",
  ".heic",
  ".heif",
  ".webp",
  ".gif",
  ".bmp",
  ".tif",
  ".tiff",
  ".mp4",
  ".mov",
  ".m4v",
  ".mkv",
  ".avi",
  ".webm",
  ".json",
  ".txt",
  ".pdf",
  ".csv",
  ".doc",
  ".docx",
  ".exe",
  ".msi",
  ".dmg",
  ".rar",
  ".7z",
]);

function isKnownUnsupportedFile(p: string): boolean {
  const lower = basename(p).toLowerCase();
  if (isArchivePath(lower)) return false;
  const dot = lower.lastIndexOf(".");
  if (dot <= 0) return false;
  return UNSUPPORTED_FILE_EXTS.has(lower.slice(dot));
}

export default function App() {
  const theme = useWorkspaceStore((s) => s.theme);
  const mode = useWorkspaceStore((s) => s.mode);
  const activeNav = useWorkspaceStore((s) => s.activeNav);
  const autoCheckUpdates = useWorkspaceStore((s) => s.autoCheckUpdates);
  const updateInfo = useWorkspaceStore((s) => s.updateInfo);
  const setUpdateInfo = useWorkspaceStore((s) => s.setUpdateInfo);
  const setProgress = useWorkspaceStore((s) => s.setProgress);
  const toast = useWorkspaceStore((s) => s.toast);
  const dismissToast = useWorkspaceStore((s) => s.dismissToast);
  const setActiveNav = useWorkspaceStore((s) => s.setActiveNav);

  const [isDraggingFiles, setIsDraggingFiles] = useState(false);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    document.documentElement.setAttribute("data-mode", mode);
  }, [theme, mode]);

  // Single app-level export progress listener
  useEffect(() => {
    const unlistenPromise = listen<ProcessProgress>("process-progress", (e) => {
      setProgress(e.payload);
    });
    return () => {
      unlistenPromise.then((fn) => fn());
    };
  }, [setProgress]);

  // Startup update check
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

  // Tauri native drag-and-drop
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let active = true;

    getCurrentWebview()
      .onDragDropEvent((event) => {
        const state = useWorkspaceStore.getState();
        const busy = state.isScanning || state.isProcessing;

        if (event.payload.type === "enter" || event.payload.type === "over") {
          if (!busy) setIsDraggingFiles(true);
        } else if (event.payload.type === "leave") {
          setIsDraggingFiles(false);
        } else if (event.payload.type === "drop") {
          setIsDraggingFiles(false);
          if (busy) return;

          const dropped = event.payload.paths ?? [];
          if (dropped.length === 0) return;

          const rejected: string[] = [];
          const accepted: string[] = [];
          for (const p of dropped) {
            if (isKnownUnsupportedFile(p)) {
              rejected.push(basename(p));
            } else {
              accepted.push(p);
            }
          }

          if (accepted.length > 0) {
            state.addSelectedPaths(accepted);
            if (state.activeNav !== "import" && state.activeNav !== "overview") {
              state.setActiveNav("import");
            }
          }

          if (rejected.length > 0) {
            const sample = rejected.slice(0, 3).join(", ");
            const extra =
              rejected.length > 3 ? ` and ${rejected.length - 3} more` : "";
            state.showToast({
              tone: "warning",
              title: "Unsupported files skipped",
              description: `${sample}${extra} — drop Takeout folders or .zip/.tgz/.tar.gz archives.`,
            });
          }
        }
      })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {
        // Drag-and-drop unavailable outside Tauri webview
      });

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  // Global keyboard shortcuts
  useEffect(() => {
    async function pickArchives() {
      const state = useWorkspaceStore.getState();
      if (state.isScanning || state.isProcessing) return;
      const chosen = await open({
        directory: false,
        multiple: true,
        title: "Select Google Takeout .zip or .tgz/.tar.gz archives",
        filters: [{ name: "Takeout Archives", extensions: ["zip", "tgz", "gz"] }],
      });
      if (!chosen) return;
      const list = Array.isArray(chosen) ? chosen : [chosen];
      const valid = list.filter(isArchivePath);
      if (valid.length === 0) {
        state.setScanError("Only .zip, .tgz, and .tar.gz archives are supported.");
        return;
      }
      state.addSelectedPaths(valid);
      state.setActiveNav("import");
    }

    async function pickFolders() {
      const state = useWorkspaceStore.getState();
      if (state.isScanning || state.isProcessing) return;
      const chosen = await open({
        directory: true,
        multiple: true,
        title: "Select one or more extracted Takeout folders",
      });
      if (!chosen) return;
      state.addSelectedPaths(Array.isArray(chosen) ? chosen : [chosen]);
      state.setActiveNav("import");
    }

    function handleKeyDown(e: KeyboardEvent) {
      const mod = e.ctrlKey || e.metaKey;
      if (!mod || e.altKey) return;

      const state = useWorkspaceStore.getState();
      if (state.updateInfo) return; // Don't hijack shortcuts while modal is open

      const key = e.key.toLowerCase();

      if (key === "o") {
        e.preventDefault();
        if (e.shiftKey) {
          void pickFolders();
        } else {
          void pickArchives();
        }
        return;
      }

      if (key === ",") {
        e.preventDefault();
        state.setActiveNav("settings");
        return;
      }

      if (key === "1") {
        e.preventDefault();
        state.setActiveNav("import");
        return;
      }

      if (key === "2") {
        e.preventDefault();
        const stale = areSourcesStale(state.selectedPaths, state.scanSummary);
        if (state.scanSummary && !stale && !state.isScanning) {
          state.setActiveNav("review");
        }
        return;
      }

      if (key === "3") {
        e.preventDefault();
        const stale = areSourcesStale(state.selectedPaths, state.scanSummary);
        if (
          state.isProcessing ||
          (state.scanSummary && !stale && state.decisions.approved)
        ) {
          state.setActiveNav("process");
        }
        return;
      }

      if (key === "4") {
        e.preventDefault();
        if (state.processReport) {
          state.setActiveNav("reports");
        }
        return;
      }

      if (e.key === "Enter") {
        const primaryBtn = document.querySelector<HTMLButtonElement>(
          'main button[data-primary-action="true"]:not(:disabled)'
        );
        if (primaryBtn) {
          e.preventDefault();
          primaryBtn.click();
        }
      }
    }

    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, []);

  return (
    <div className="h-screen w-screen flex flex-col overflow-hidden bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      <Titlebar />

      <div className="flex-1 flex min-h-0 overflow-hidden border-t border-[var(--border)]">
        <Sidebar />

        <main className="flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden bg-[var(--surface-1)]">
          {activeNav === "overview" || activeNav === "import" ? (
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
        </main>
      </div>

      {/* Full-window drag-and-drop overlay */}
      {isDraggingFiles && (
        <div
          aria-live="polite"
          className="fixed inset-0 z-50 bg-[var(--scrim)] flex items-center justify-center p-6 pointer-events-none"
        >
          <div className="overlay-glass rounded-[12px] border-2 border-dashed border-[var(--accent)] px-10 py-8 text-center space-y-2 max-w-[420px]">
            <Upload
              className="w-7 h-7 mx-auto text-[var(--text-primary)]"
              strokeWidth={1.5}
            />
            <div className="ts-section text-[var(--text-primary)]">
              Drop Takeout folders or archives
            </div>
            <div className="ts-caption text-[var(--text-secondary)]">
              Supports extracted folders, .zip, .tgz, and .tar.gz archives.
            </div>
          </div>
        </div>
      )}

      {/* App-level Toast */}
      <Toast
        open={Boolean(toast)}
        tone={toast?.tone}
        title={toast?.title ?? ""}
        description={toast?.description}
        actionLabel={toast?.actionLabel}
        onAction={
          toast?.actionNav
            ? () => {
                setActiveNav(toast.actionNav!);
                dismissToast();
              }
            : undefined
        }
        onClose={dismissToast}
      />

      {updateInfo && (
        <UpdateModal info={updateInfo} onClose={() => setUpdateInfo(null)} />
      )}
    </div>
  );
}