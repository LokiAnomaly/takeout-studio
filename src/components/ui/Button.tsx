import { forwardRef, type ButtonHTMLAttributes } from "react";

export type ButtonVariant = "primary" | "secondary" | "ghost" | "danger";
export type ButtonSize = "md" | "lg";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
}

const VARIANT_CLASSES: Record<ButtonVariant, string> = {
  primary:
    "bg-[var(--accent)] text-[var(--accent-fg)] border border-transparent hover:opacity-90",
  secondary:
    "bg-[var(--surface-2)] text-[var(--text-primary)] border border-[var(--border-strong)] hover:bg-[var(--surface-3)]",
  ghost:
    "bg-transparent text-[var(--text-secondary)] border border-transparent hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)]",
  danger:
    "bg-transparent text-[var(--danger)] border border-[var(--danger)] hover:bg-[var(--danger-soft)]",
};

const SIZE_CLASSES: Record<ButtonSize, string> = {
  md: "h-8 px-3 text-[13px] leading-none gap-1.5",
  lg: "h-9 px-4 text-[13px] leading-none gap-2",
};

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(
  function Button(
    {
      variant = "secondary",
      size = "md",
      type = "button",
      className = "",
      disabled,
      ...props
    },
    ref
  ) {
    return (
      <button
        ref={ref}
        type={type}
        disabled={disabled}
        className={`inline-flex items-center justify-center rounded-[6px] font-medium whitespace-nowrap transition-colors duration-120 select-none ${
          disabled ? "opacity-45 cursor-not-allowed" : "cursor-pointer"
        } ${VARIANT_CLASSES[variant]} ${SIZE_CLASSES[size]} ${className}`}
        {...props}
      />
    );
  }
);