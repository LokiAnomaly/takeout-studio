export interface SwitchProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  ariaLabel: string;
  disabled?: boolean;
  className?: string;
}

export function Switch({
  checked,
  onChange,
  ariaLabel,
  disabled = false,
  className = "",
}: SwitchProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={ariaLabel}
      disabled={disabled}
      onClick={() => {
        if (!disabled) onChange(!checked);
      }}
      className={`relative inline-flex h-5 w-9 shrink-0 items-center rounded-full border transition-colors duration-120 ${
        checked
          ? "bg-[var(--accent)] border-[var(--accent)]"
          : "bg-[var(--surface-3)] border-[var(--border-strong)]"
      } ${
        disabled ? "opacity-45 cursor-not-allowed" : "cursor-pointer"
      } ${className}`}
    >
      <span
        aria-hidden="true"
        className={`inline-block h-3.5 w-3.5 rounded-full transition-transform duration-120 ${
          checked
            ? "translate-x-[18px] bg-[var(--accent-fg)]"
            : "translate-x-[2px] bg-[var(--text-secondary)]"
        }`}
      />
    </button>
  );
}