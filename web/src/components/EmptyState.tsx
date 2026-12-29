import type { LucideIcon } from 'lucide-react'
import type { ReactNode } from 'react'

export function EmptyState({
  icon: Icon,
  title,
  description,
  action,
}: {
  icon?: LucideIcon
  title?: string
  description?: string
  action?: ReactNode
}) {
  return (
    <div className="flex flex-col items-center justify-center gap-3 rounded-2xl border border-dashed border-line bg-surface/60 px-6 py-14 text-center">
      {Icon ? (
        <span className="flex size-12 items-center justify-center rounded-full bg-surface-2 text-ink-muted">
          <Icon aria-hidden="true" className="size-6" />
        </span>
      ) : null}
      {title ? (
        <h2 className="text-base font-semibold text-ink">{title}</h2>
      ) : null}
      {description ? (
        <p className="max-w-sm text-sm leading-6 text-ink-muted">{description}</p>
      ) : null}
      {action ? <div className="mt-2">{action}</div> : null}
    </div>
  )
}
