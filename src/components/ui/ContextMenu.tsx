import { useEffect, useRef } from "react";

export interface ContextMenuItem {
  label: string;
  danger?: boolean;
  disabled?: boolean;
  onSelect: () => void;
}

export interface ContextMenuProps {
  open: boolean;
  x: number;
  y: number;
  items: ContextMenuItem[];
  onClose: () => void;
}

export function ContextMenu({
  open,
  x,
  y,
  items,
  onClose,
}: ContextMenuProps) {
  const menuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;

    function handleMouseDown(e: MouseEvent) {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        onClose();
      }
    }

    function handleKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    }

    function handleScroll() {
      onClose();
    }

    document.addEventListener("mousedown", handleMouseDown);
    document.addEventListener("keydown", handleKeyDown);
    window.addEventListener("scroll", handleScroll, true);
    window.addEventListener("resize", handleScroll);

    return () => {
      document.removeEventListener("mousedown", handleMouseDown);
      document.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("scroll", handleScroll, true);
      window.removeEventListener("resize", handleScroll);
    };
  }, [open, onClose]);

  if (!open) return null;

  const menuWidth = 180;
  const menuHeight = items.length * 32 + 8;
  const clampedX = Math.min(x, Math.max(8, window.innerWidth - menuWidth - 8));
  const clampedY = Math.min(
    y,
    Math.max(8, window.innerHeight - menuHeight - 8)
  );

  return (
    <div
      ref={menuRef}
      role="menu"
      style={{ left: clampedX, top: clampedY }}
      className="fixed z-50 w-[180px] py-1 rounded-[8px] overlay-glass select-none"
    >
      {items.map((item) => (
        <button
          key={item.label}
          type="button"
          role="menuitem"
          disabled={item.disabled}
          onClick={() => {
            if (!item.disabled) {
              item.onSelect();
              onClose();
            }
          }}
          className={`w-full h-8 px-3 text-left text-[13px] transition-colors duration-120 ${
            item.disabled
              ? "opacity-45 cursor-not-allowed"
              : "hover:bg-[var(--surface-3)] cursor-pointer"
          } ${
            item.danger
              ? "text-[var(--danger)]"
              : "text-[var(--text-primary)]"
          }`}
        >
          {item.label}
        </button>
      ))}
    </div>
  );
}