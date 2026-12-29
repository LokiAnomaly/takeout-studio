import { useRef, type KeyboardEvent } from "react";

export interface RadioOption<T extends string> {
  value: T;
  label: string;
  description?: string;
  disabled?: boolean;
}

export interface RadioGroupProps<T extends string> {
  name: string;
  label?: string;
  value: T;
  options: RadioOption<T>[];
  onChange: (value: T) => void;
  disabled?: boolean;
  className?: string;
}

export function RadioGroup<T extends string>({
  name,
  label,
  value,
  options,
  onChange,
  disabled = false,
  className = "",
}: RadioGroupProps<T>) {
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([]);

  function handleKeyDown(e: KeyboardEvent<HTMLButtonElement>, index: number) {
    if (disabled) return;
    const isNext = e.key === "ArrowDown" || e.key === "ArrowRight";
    const isPrev = e.key === "ArrowUp" || e.key === "ArrowLeft";
    if (!isNext && !isPrev) return;

    e.preventDefault();
    const len = options.length;
    const step = isNext ? 1 : -1;

    for (let offset = 1; offset <= len; offset++) {
      const nextIdx = (index + step * offset + len) % len;
      const candidate = options[nextIdx];
      if (!candidate.disabled) {
        onChange(candidate.value);
        itemRefs.current[nextIdx]?.focus();
        break;
      }
    }
  }

  const activeIndex = Math.max(
    0,
    options.findIndex((o) => o.value === value)
  );

  return (
    <div
      role="radiogroup"
      aria-label={label ?? name}
      className={`border border-[var(--border)] rounded-[8px] overflow-hidden divide-y divide-[var(--border)] bg-[var(--surface-2)] ${className}`}
    >
      {options.map((opt, idx) => {
        const selected = opt.value === value;
        const isItemDisabled = disabled || Boolean(opt.disabled);
        const tabIndex = isItemDisabled
          ? -1
          : selected || idx === activeIndex
          ? 0
          : -1;

        return (
          <button
            key={opt.value}
            ref={(el) => {
              itemRefs.current[idx] = el;
            }}
            type="button"
            role="radio"
            aria-checked={selected}
            disabled={isItemDisabled}
            tabIndex={tabIndex}
            onClick={() => {
              if (!isItemDisabled) onChange(opt.value);
            }}
            onKeyDown={(e) => handleKeyDown(e, idx)}
            className={`relative w-full text-left px-3.5 py-2.5 flex items-start gap-3 transition-colors duration-120 ${
              selected
                ? "bg-[var(--surface-3)]"
                : "bg-transparent hover:bg-[var(--surface-3)]"
            } ${
              isItemDisabled
                ? "opacity-45 cursor-not-allowed"
                : "cursor-pointer"
            }`}
          >
            {selected && (
              <span
                aria-hidden="true"
                className="absolute left-0 top-0 bottom-0 w-[2px] bg-[var(--accent)]"
              />
            )}

            <span
              aria-hidden="true"
              className={`mt-0.5 w-4 h-4 rounded-full border shrink-0 flex items-center justify-center transition-colors duration-120 ${
                selected
                  ? "border-[var(--accent)]"
                  : "border-[var(--border-strong)]"
              }`}
            >
              {selected && (
                <span className="w-2 h-2 rounded-full bg-[var(--accent)]" />
              )}
            </span>

            <span className="min-w-0 flex-1">
              <span className="block text-[13px] font-medium text-[var(--text-primary)] leading-5">
                {opt.label}
              </span>
              {opt.description && (
                <span className="block ts-caption text-[var(--text-muted)] mt-0.5">
                  {opt.description}
                </span>
              )}
            </span>
          </button>
        );
      })}
    </div>
  );
}