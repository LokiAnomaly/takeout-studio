import { useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import {
  Sun,
  Moon,
  ExternalLink,
  RefreshCw,
  Download,
  ChevronDown,
  ChevronRight,
} from "lucide-react";
import {
  useWorkspaceStore,
  type ThemeId,
  type UpdateInfo,
} from "../store/useWorkspaceStore";
import { PageFrame, Panel, Button, Switch } from "../components/ui";

const THEMES: { id: ThemeId; name: string; desc: string }[] = [
  { id: "mono", name: "Monochrome", desc: "Pure black & white editorial" },
  { id: "stone", name: "Warm Stone", desc: "Subtle sand & greige mineral" },
  { id: "clay", name: "Soft Clay", desc: "Muted terracotta & blush nude" },
  { id: "sage", name: "Ash Sage", desc: "Desaturated mineral green" },
];

export function SettingsScreen() {
  const theme = useWorkspaceStore((s) => s.theme);
  const mode = useWorkspaceStore((s) => s.mode);
  const setTheme = useWorkspaceStore((s) => s.setTheme);
  const toggleMode = useWorkspaceStore((s) => s.toggleMode);
  const autoCheckUpdates = useWorkspaceStore((s) => s.autoCheckUpdates);
  const setAutoCheckUpdates = useWorkspaceStore((s) => s.setAutoCheckUpdates);
  const setUpdateInfo = useWorkspaceStore((s) => s.setUpdateInfo);

  const [appVersion, setAppVersion] = useState("");
  const [checking, setChecking] = useState(false);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [availableUpdate, setAvailableUpdate] = useState<UpdateInfo | null>(
    null
  );
  const [showTechDetails, setShowTechDetails] = useState(false);

  useEffect(() => {
    getVersion()
      .then(setAppVersion)
      .catch(() => {});
  }, []);

  function handleOpenUrl(url: string) {
    invoke("open_url", { url }).catch(() => {});
  }

  async function handleManualCheck() {
    setChecking(true);
    setStatusMsg(null);
    try {
      const info = await invoke<UpdateInfo>("check_for_update");
      if (info.hasUpdate) {
        setAvailableUpdate(info);
        setStatusMsg(`Version v${info.latestVersion} is available.`);
        setUpdateInfo(info);
      } else {
        setAvailableUpdate(null);
        setStatusMsg(`You are up to date (v${info.currentVersion}).`);
      }
    } catch (err) {
      setStatusMsg(`Could not check for updates: ${String(err)}`);
    } finally {
      setChecking(false);
    }
  }

  return (
    <PageFrame
      title="Settings"
      subtitle="Appearance, updates, privacy guarantees, and app information."
    >
      <div className="max-w-[760px] space-y-6">
        {/* Appearance */}
        <section className="space-y-3">
          <div className="flex items-center justify-between gap-4">
            <h2 className="ts-section">Appearance</h2>
            <Button variant="secondary" onClick={toggleMode}>
              {mode === "dark" ? (
                <>
                  <Sun className="w-4 h-4" strokeWidth={1.5} />
                  <span>Switch to Light</span>
                </>
              ) : (
                <>
                  <Moon className="w-4 h-4" strokeWidth={1.5} />
                  <span>Switch to Dark</span>
                </>
              )}
            </Button>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 md:grid-cols-4 gap-2">
            {THEMES.map((t) => {
              const active = theme === t.id;
              return (
                <button
                  key={t.id}
                  type="button"
                  onClick={() => setTheme(t.id)}
                  className={`relative text-left p-3 rounded-[8px] border transition-colors duration-120 cursor-pointer ${
                    active
                      ? "bg-[var(--surface-3)] border-[var(--border-strong)]"
                      : "bg-[var(--surface-2)] border-[var(--border)] hover:bg-[var(--surface-3)]"
                  }`}
                >
                  {active && (
                    <span
                      aria-hidden="true"
                      className="absolute left-0 top-2 bottom-2 w-[2px] rounded-full bg-[var(--accent)]"
                    />
                  )}
                  <div className="text-[13px] font-medium text-[var(--text-primary)]">
                    {t.name}
                  </div>
                  <div className="ts-caption text-[var(--text-muted)] mt-0.5">
                    {t.desc}
                  </div>
                </button>
              );
            })}
          </div>
        </section>

        {/* Updates */}
        <section className="space-y-3">
          <h2 className="ts-section">Updates</h2>
          <Panel padded={false} className="divide-y divide-[var(--border)]">
            <div className="px-4 py-3 flex items-center justify-between gap-4">
              <div>
                <div className="text-[13px] font-medium text-[var(--text-primary)]">
                  Automatically check for updates on startup
                </div>
                <div className="ts-caption text-[var(--text-muted)] mt-0.5">
                  Checks GitHub Releases for newer versions. Your photos and
                  archive data are never sent.
                </div>
              </div>
              <Switch
                checked={autoCheckUpdates}
                onChange={setAutoCheckUpdates}
                ariaLabel="Automatically check for updates on startup"
              />
            </div>

            <div className="px-4 py-3 flex flex-wrap items-center justify-between gap-3">
              <span className="ts-caption text-[var(--text-secondary)]">
                {statusMsg ?? "Check GitHub Releases for a newer version."}
              </span>
              <div className="flex items-center gap-2">
                {availableUpdate && (
                  <Button
                    variant="primary"
                    onClick={() => setUpdateInfo(availableUpdate)}
                  >
                    <Download className="w-4 h-4" strokeWidth={1.5} />
                    <span>Install v{availableUpdate.latestVersion}</span>
                  </Button>
                )}
                <Button
                  variant={availableUpdate ? "secondary" : "primary"}
                  disabled={checking}
                  onClick={handleManualCheck}
                >
                  <RefreshCw
                    className={`w-4 h-4 ${checking ? "animate-spin" : ""}`}
                    strokeWidth={1.5}
                  />
                  <span>{checking ? "Checking…" : "Check for updates"}</span>
                </Button>
              </div>
            </div>
          </Panel>
        </section>

        {/* Privacy */}
        <section className="space-y-3">
          <h2 className="ts-section">Privacy</h2>
          <Panel padded={false} className="divide-y divide-[var(--border)]">
            <div className="px-4 py-3 text-[13px] text-[var(--text-secondary)]">
              <strong className="text-[var(--text-primary)] font-medium">
                100% local and offline:
              </strong>{" "}
              Scanning, deduplication, GPS timezone lookup, and EXIF writes run
              locally on your machine.
            </div>
            <div className="px-4 py-3 text-[13px] text-[var(--text-secondary)]">
              <strong className="text-[var(--text-primary)] font-medium">
                Read-only sources:
              </strong>{" "}
              Your original Google Takeout folders and archives are never
              modified or deleted.
            </div>
          </Panel>
        </section>

        {/* About */}
        <section className="space-y-3">
          <h2 className="ts-section">About</h2>
          <Panel padded={false} className="divide-y divide-[var(--border)]">
            <div className="px-4 py-3 flex flex-wrap items-center justify-between gap-4">
              <div>
                <div className="text-[13px] font-medium text-[var(--text-primary)]">
                  Takeout Studio{appVersion ? ` v${appVersion}` : ""}
                </div>
                <div className="ts-caption text-[var(--text-muted)] mt-0.5">
                  Created by Anshuman Tripathy (@nuweshhh)
                </div>
              </div>

              <div className="flex items-center gap-2">
                <Button
                  variant="secondary"
                  onClick={() => handleOpenUrl("https://github.com/nuweshhh")}
                >
                  <span>GitHub Profile</span>
                  <ExternalLink className="w-3.5 h-3.5" strokeWidth={1.5} />
                </Button>
                <Button
                  variant="secondary"
                  onClick={() =>
                    handleOpenUrl("https://github.com/nuweshhh/takeout-studio")
                  }
                >
                  <span>Repository</span>
                  <ExternalLink className="w-3.5 h-3.5" strokeWidth={1.5} />
                </Button>
              </div>
            </div>

            <div>
              <button
                type="button"
                aria-expanded={showTechDetails}
                onClick={() => setShowTechDetails((v) => !v)}
                className="w-full px-4 py-2.5 flex items-center justify-between ts-caption font-medium text-[var(--text-secondary)] hover:bg-[var(--surface-3)] transition-colors duration-120 cursor-pointer"
              >
                <span>Technical details</span>
                {showTechDetails ? (
                  <ChevronDown className="w-3.5 h-3.5" strokeWidth={1.5} />
                ) : (
                  <ChevronRight className="w-3.5 h-3.5" strokeWidth={1.5} />
                )}
              </button>

              {showTechDetails && (
                <div className="px-4 pb-3.5 pt-1 ts-caption text-[var(--text-muted)] leading-5">
                  Tauri v2 desktop shell with a Rust core: parallel multi-source
                  scanner (<code>jwalk</code>), direct <code>.zip</code> and{" "}
                  <code>.tgz</code>/<code>.tar.gz</code> streaming, offline GPS
                  timezone resolution (<code>tzf-rs</code> +{" "}
                  <code>chrono-tz</code>), 3-stage <code>BLAKE3</code>{" "}
                  deduplication, synced JSONL checkpoints, filesystem album
                  hardlinks, and persistent <code>exiftool -stay_open</code>{" "}
                  workers.
                </div>
              )}
            </div>
          </Panel>
        </section>
      </div>
    </PageFrame>
  );
}