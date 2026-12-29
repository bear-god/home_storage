import { Images } from 'lucide-react'

export function Logo({ compact = false }: { compact?: boolean }) {
  return (
    <span className="inline-flex items-center gap-2.5">
      <span
        aria-hidden="true"
        className="flex size-9 shrink-0 items-center justify-center rounded-xl bg-accent text-accent-fg shadow-sm"
      >
        <Images className="size-5" />
      </span>
      {compact ? null : (
        <span className="flex min-w-0 flex-col leading-tight">
          <span className="truncate text-[15px] font-semibold tracking-tight text-ink">
            家庭文件服务
          </span>
          <span className="text-[10px] font-semibold uppercase tracking-[0.18em] text-ink-subtle">
            Home Storage
          </span>
        </span>
      )}
    </span>
  )
}
