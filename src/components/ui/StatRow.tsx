export interface StatItem {
  label: string;
  value: string | number;
  note?: string;
}

export interface StatRowProps {
  items: StatItem[];
  className?: string;
}

export function StatRow({ items, className = "" }: StatRowProps) {
  return (
    <dl
      className={`grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-6 gap-x-6 gap-y-4 py-3 border-y border-[var(--border)] ${className}`}
    >
      {items.map((item) => (
        <div key={item.label} className="min-w-0">
          <dt className="ts-caption text-[var(--text-muted)] truncate">
            {item.label}
          </dt>
          <dd className="text-[15px] font-semibold tabular-nums text-[var(--text-primary)] mt-0.5 truncate">
            {typeof item.value === "number"
              ? item.value.toLocaleString()
              : item.value}
          </dd>
          {item.note && (
            <div className="ts-caption text-[var(--text-muted)] mt-0.5 leading-4">
              {item.note}
            </div>
          )}
        </div>
      ))}
    </dl>
  );
}