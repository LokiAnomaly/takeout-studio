import { useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Download, Loader2, Sparkles, X } from "lucide-react";
import type { UpdateInfo } from "../store/useWorkspaceStore";

const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
const isMac = /Macintosh|Mac OS X/i.test(ua);
const isLinux = /Linux/i.test(ua) && !/Android/i.test(ua);

interface UpdateModalProps {
  info: UpdateInfo;
  onClose: () => void;
}

function renderInline(text: string): ReactNode[] {
  const tokens = text.split(/(\*\*[^*]+\*\*|`[^`]+`)/g);
  return tokens.map((token, i) => {
    if (token.startsWith("**") && token.endsWith("**")) {
      return (
        <strong key={i} className="font-semibold text-[var(--text-primary)]">
          {token.slice(2, -2)}
        </strong>
      );
    }
    if (token.startsWith("`") && token.endsWith("`")) {
      return (
        <code
          key={i}
          className="px-1.5 py-0.5 rounded bg-white/10 font-mono text-[11px] text-[var(--text-primary)]"
        >
          {token.slice(1, -1)}
        </code>
      );
    }
    return token;
  });
}

function renderChangelog(markdown: string): ReactNode[] {
  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  const elements: ReactNode[] = [];
  let listItems: ReactNode[] = [];

  const flushList = (key: string) => {
    if (listItems.length > 0) {
      elements.push(
        <ul key={key} className="list-disc pl-5 space-y-1.5 my-2">
          {listItems}
        </ul>
      );
      listItems = [];
    }
  };

  lines.forEach((rawLine, idx) => {
    const line = rawLine.trim();

    if (!line) {
      flushList(`ul-${idx}`);
      return;
    }

    if (line.startsWith("### ")) {
      flushList(`ul-${idx}`);
      elements.push(
        <h4
          key={idx}
          className="text-xs font-semibold uppercase tracking-wider text-[var(--text-primary)] mt-4 mb-1.5"
        >
          {renderInline(line.slice(4))}
        </h4>
      );
    } else if (line.startsWith("## ")) {
      flushList(`ul-${idx}`);
      elements.push(
        <h3
          key={idx}
          className="text-sm font-semibold text-[var(--text-primary)] mt-2 mb-1.5"
        >
          {renderInline(line.slice(3))}
        </h3>
      );
    } else if (line.startsWith("- ") || line.startsWith("* ")) {
      listItems.push(
        <li
          key={idx}
          className="text-xs leading-relaxed text-[var(--text-secondary)]"
        >
          {renderInline(line.slice(2))}
        </li>
      );
    } else if (line.startsWith("> ")) {
      flushList(`ul-${idx}`);
      elements.push(
        <blockquote
          key={idx}
          className="border-l-2 border-white/25 pl-3 my-2.5 text-xs italic text-[var(--text-muted)]"
        >
          {renderInline(line.slice(2))}
        </blockquote>
      );
    } else {
      flushList(`ul-${idx}`);
      elements.push(
        <p
          key={idx}
          className="text-xs leading-relaxed text-[var(--text-secondary)] my-1.5"
        >
          {renderInline(line)}
        </p>
      );
    }
  });

  flushList("ul-end");
  return elements;
}

export function UpdateModal({ info, onClose }: UpdateModalProps) {
  const [installing, setInstalling] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handleUpdate = async () => {
    if (!info.downloadUrl) {
      await invoke("open_url", { url: info.releaseUrl });
      onClose();
      return;
    }

    setInstalling(true);
    setError(null);
    try {
      await invoke("install_update");
      onClose();
    } catch (err) {
      setError(String(err));
      setInstalling(false);
    }
  };

  const downloadingLabel = isMac
    ? "Verifying & downloading DMG..."
    : isLinux
    ? "Verifying & downloading update..."
    : "Verifying & downloading installer...";

  const actionLabel = isMac || isLinux ? "Download update" : "Update now";

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-md p-4">
      <div className="w-full max-w-lg rounded-2xl matte-surface border border-white/15 bg-[var(--bg-canvas)] shadow-2xl overflow-hidden">
        {/* Header */}
        <div className="flex items-center justify-between px-5 py-4 border-b border-white/10">
          <div className="flex items-center gap-2.5">
            <Sparkles className="w-4 h-4 text-[var(--text-primary)]" />
            <h2 className="text-sm font-semibold text-[var(--text-primary)]">
              Update Available — v{info.latestVersion}
            </h2>
          </div>
          {!installing && (
            <button
              onClick={onClose}
              className="p-1 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] transition-colors cursor-pointer"
              aria-label="Close"
            >
              <X className="w-4 h-4" />
            </button>
          )}
        </div>

        {/* Changelog Body */}
        <div className="px-5 py-4 space-y-3">
          <p className="text-xs text-[var(--text-muted)]">
            You are currently on{" "}
            <span className="font-mono">v{info.currentVersion}</span>.
          </p>

          <div className="max-h-72 overflow-y-auto rounded-xl border border-white/10 bg-black/25 p-4">
            {renderChangelog(info.changelog)}
          </div>

          {error && <p className="text-xs text-red-400">Update failed: {error}</p>}
        </div>

        {/* Footer Actions */}
        <div className="flex items-center justify-end gap-2.5 px-5 py-3.5 border-t border-white/10">
          <button
            onClick={onClose}
            disabled={installing}
            className="px-3.5 py-2 rounded-lg text-xs font-medium border border-white/15 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-white/5 transition-colors disabled:opacity-50 cursor-pointer"
          >
            Later
          </button>
          <button
            onClick={handleUpdate}
            disabled={installing}
            className="inline-flex items-center gap-2 px-4 py-2 rounded-lg text-xs font-semibold bg-[var(--text-primary)] text-[var(--bg-canvas)] hover:opacity-90 transition-opacity disabled:opacity-60 cursor-pointer"
          >
            {installing ? (
              <>
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
                {downloadingLabel}
              </>
            ) : (
              <>
                <Download className="w-3.5 h-3.5" />
                {actionLabel}
              </>
            )}
          </button>
        </div>
      </div>
    </div>
  );
}