import { cn } from '../utils/cn'

export function Avatar({
  name,
  className,
}: {
  name: string
  className?: string
}) {
  const initial = name.trim().slice(0, 1).toUpperCase() || '?'
  return (
    <span
      aria-hidden="true"
      className={cn(
        'inline-flex size-9 shrink-0 items-center justify-center rounded-full bg-accent-soft text-sm font-semibold text-accent-soft-ink',
        className,
      )}
    >
      {initial}
    </span>
  )
}
