import { Loader2 } from 'lucide-react'
import { cn } from '../utils/cn'

export function Spinner({
  className,
  label,
}: {
  className?: string
  label?: string
}) {
  return (
    <>
      <Loader2 aria-hidden="true" className={cn('hs-spin size-4 shrink-0', className)} />
      {label ? <span className="visually-hidden">{label}</span> : null}
    </>
  )
}

export function FullScreenLoading({ label = '正在加载…' }: { label?: string }) {
  return (
    <main className="grid min-h-dvh place-content-center bg-canvas p-6">
      <div className="flex flex-col items-center gap-3 text-ink-muted">
        <Spinner className="size-7 text-accent" />
        <p className="text-sm">{label}</p>
      </div>
    </main>
  )
}
