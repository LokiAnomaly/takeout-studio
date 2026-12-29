import { useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Download, Loader2 } from "lucide-react";
import type { UpdateInfo } from "../store/useWorkspaceStore";
import { Dialog, Button, Banner } from "./ui";
import { isMac } from "../utils/format";

const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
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
          className="px-1.5 py-0.5 rounded-[4px] bg-[var(--surface-3)] font-mono ts-caption text-[var(--text-primary)]"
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
          className="ts-caption font-semibold uppercase tracking-wider text-[var(--text-primary)] mt-4 mb-1.5"
        >
          {renderInline(line.slice(4))}
        </h4>
      );
    } else if (line.startsWith("## ")) {
      flushList(`ul-${idx}`);
      elements.push(
        <h3
          key={idx}
          className="ts-section text-[var(--text-primary)] mt-2 mb-1.5"
        >
          {renderInline(line.slice(3))}
        </h3>
      );
    } else if (line.startsWith("- ") || line.startsWith("* ")) {
      listItems.push(
        <li
          key={idx}
          className="ts-caption leading-5 text-[var(--text-secondary)]"
        >
          {renderInline(line.slice(2))}
        </li>
      );
    } else if (line.startsWith("> ")) {
      flushList(`ul-${idx}`);
      elements.push(
        <blockquote
          key={idx}
          className="border-l-2 border-[var(--border-strong)] pl-3 my-2.5 ts-caption text-[var(--text-muted)]"
        >
          {renderInline(line.slice(2))}
        </blockquote>
      );
    } else {
      flushList(`ul-${idx}`);
      elements.push(
        <p
          key={idx}
          className="ts-caption leading-5 text-[var(--text-secondary)] my-1.5"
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
      try {
        await invoke("open_url", { url: info.releaseUrl });
        onClose();
      } catch (err) {
        setError(String(err));
      }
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
    ? "Verifying and downloading DMG…"
    : isLinux
    ? "Verifying and downloading update…"
    : "Verifying and downloading installer…";

  const actionLabel = isMac || isLinux ? "Download update" : "Update now";

  return (
    <Dialog
      open={true}
      title={`Update available — v${info.latestVersion}`}
      description={`You are currently on v${info.currentVersion}.`}
      busy={installing}
      onClose={onClose}
      footer={
        <>
          <Button variant="secondary" disabled={installing} onClick={onClose}>
            Later
          </Button>
          <Button
            variant="primary"
            disabled={installing}
            onClick={handleUpdate}
          >
            {installing ? (
              <>
                <Loader2
                  className="w-4 h-4 animate-spin"
                  strokeWidth={1.5}
                />
                <span>{downloadingLabel}</span>
              </>
            ) : (
              <>
                <Download className="w-4 h-4" strokeWidth={1.5} />
                <span>{actionLabel}</span>
              </>
            )}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <div className="max-h-72 overflow-y-auto rounded-[8px] border border-[var(--border)] bg-[var(--surface-1)] p-3.5">
          {renderChangelog(info.changelog)}
        </div>

        {error && (
          <Banner tone="danger" title="Update failed">
            <span className="font-mono ts-caption break-all">{error}</span>
          </Banner>
        )}
      </div>
    </Dialog>
  );
}