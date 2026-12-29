import { useState } from "react";
import { Copy, Check } from "lucide-react";
import { truncateMiddle } from "../../utils/format";

export interface PathTextProps {
  path: string;
  placeholder?: string;
  boxed?: boolean;
  maxLength?: number;
  showCopy?: boolean;
  className?: string;
}

export function PathText({
  path,
  placeholder = "No path selected",
  boxed = true,
  maxLength = 64,
  showCopy = true,
  className = "",
}: PathTextProps) {
  const [copied, setCopied] = useState(false);
  const hasPath = path.trim().length > 0;
  const display = hasPath ? truncateMiddle(path, maxLength) : placeholder;

  async function handleCopy() {
    if (!hasPath) return;
    try {
      await navigator.clipboard.writeText(path);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard write unavailable
    }
  }

  return (
    <div
      className={`flex items-center justify-between gap-2 min-w-0 ${
        boxed
          ? "h-8 px-2.5 rounded-[6px] bg-[var(--surface-2)] border border-[var(--border-strong)]"
          : ""
      } ${className}`}
    >
      <span
        title={hasPath ? path : undefined}
        className={`font-mono ts-caption truncate select-text ${
          hasPath ? "text-[var(--text-secondary)]" : "text-[var(--text-muted)]"
        }`}
      >
        {display}
      </span>

      {showCopy && hasPath && (
        <button
          type="button"
          onClick={handleCopy}
          aria-label={copied ? "Path copied" : "Copy path"}
          title={copied ? "Copied" : "Copy path"}
          className="p-1 rounded-[4px] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-3)] transition-colors duration-120 shrink-0 cursor-pointer"
        >
          {copied ? (
            <Check
              className="w-3.5 h-3.5 text-[var(--success)]"
              strokeWidth={1.75}
            />
          ) : (
            <Copy className="w-3.5 h-3.5" strokeWidth={1.5} />
          )}
        </button>
      )}
    </div>
  );
}