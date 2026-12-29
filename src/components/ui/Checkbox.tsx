import { Check } from "lucide-react";

export interface CheckboxProps {
  id?: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  description?: string;
  disabled?: boolean;
  className?: string;
}

export function Checkbox({
  id,
  checked,
  onChange,
  label,
  description,
  disabled = false,
  className = "",
}: CheckboxProps) {
  return (
    <label
      htmlFor={id}
      className={`flex items-start gap-3 select-none ${
        disabled ? "opacity-45 cursor-not-allowed" : "cursor-pointer"
      } ${className}`}
    >
      <span className="relative mt-0.5 w-4 h-4 shrink-0">
        <input
          id={id}
          type="checkbox"
          checked={checked}
          disabled={disabled}
          onChange={(e) => onChange(e.target.checked)}
          className="peer sr-only"
        />
        <span
          aria-hidden="true"
          className={`w-4 h-4 rounded-[4px] border flex items-center justify-center transition-colors duration-120 peer-focus-visible:outline peer-focus-visible:outline-2 peer-focus-visible:outline-[var(--accent)] peer-focus-visible:outline-offset-2 ${
            checked
              ? "bg-[var(--accent)] border-[var(--accent)] text-[var(--accent-fg)]"
              : "bg-[var(--surface-2)] border-[var(--border-strong)] text-transparent"
          }`}
        >
          <Check className="w-3 h-3" strokeWidth={2.5} />
        </span>
      </span>

      <span className="min-w-0 flex-1">
        <span className="block text-[13px] font-medium text-[var(--text-primary)] leading-5">
          {label}
        </span>
        {description && (
          <span className="block ts-caption text-[var(--text-muted)] mt-0.5">
            {description}
          </span>
        )}
      </span>
    </label>
  );
}