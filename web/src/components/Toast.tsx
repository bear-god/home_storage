import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react'
import type { ReactNode } from 'react'
import { AlertCircle, CheckCircle2, Info, X } from 'lucide-react'
import { cn } from '../utils/cn'

export type ToastTone = 'success' | 'error' | 'info'

export interface ToastInput {
  tone?: ToastTone
  message: string
  detail?: string
  /** 0 表示不自动消失。默认成功/提示 5 秒，错误 9 秒。 */
  durationMs?: number
}

interface ToastEntry {
  id: string
  tone: ToastTone
  message: string
  detail?: string
  durationMs: number
}

export interface ToastApi {
  show: (input: ToastInput | string) => void
  success: (message: string, detail?: string) => void
  error: (message: string, detail?: string) => void
  info: (message: string, detail?: string) => void
  dismiss: (id: string) => void
}

const ToastContext = createContext<ToastApi | null>(null)

export function useToast(): ToastApi {
  const value = useContext(ToastContext)
  if (!value) throw new Error('useToast 必须在 ToastProvider 内使用')
  return value
}

let toastSequence = 0
function nextToastId(): string {
  toastSequence += 1
  return `toast-${Date.now()}-${toastSequence}`
}

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<ToastEntry[]>([])
  const [announcement, setAnnouncement] = useState('')

  const dismiss = useCallback((id: string) => {
    setToasts((prev) => prev.filter((toast) => toast.id !== id))
  }, [])

  const show = useCallback((input: ToastInput | string) => {
    const normalized: ToastInput =
      typeof input === 'string' ? { message: input } : input
    const tone = normalized.tone ?? 'info'
    const entry: ToastEntry = {
      id: nextToastId(),
      tone,
      message: normalized.message,
      detail: normalized.detail,
      durationMs:
        normalized.durationMs ??
        (tone === 'error' ? 9000 : 5000),
    }
    setToasts((prev) => [...prev.slice(-2), entry])
    setAnnouncement(
      `${normalized.message}${normalized.detail ? `，${normalized.detail}` : ''}`,
    )
  }, [])

  const api = useMemo<ToastApi>(
    () => ({
      show,
      dismiss,
      success: (message, detail) => show({ tone: 'success', message, detail }),
      error: (message, detail) => show({ tone: 'error', message, detail }),
      info: (message, detail) => show({ tone: 'info', message, detail }),
    }),
    [show, dismiss],
  )

  return (
    <ToastContext.Provider value={api}>
      {children}
      <ToastRegion toasts={toasts} onDismiss={dismiss} />
      <div
        className="visually-hidden"
        role="status"
        aria-live="polite"
        aria-atomic="true"
      >
        {announcement}
      </div>
    </ToastContext.Provider>
  )
}

function ToastRegion({
  toasts,
  onDismiss,
}: {
  toasts: ToastEntry[]
  onDismiss: (id: string) => void
}) {
  const regionRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    const region = regionRef.current
    if (!region || toasts.length === 0) return
    if (typeof region.showPopover !== 'function') return
    try {
      region.showPopover()
    } catch {
      // 已经在 top layer 或环境不支持，忽略：固定定位样式仍能显示。
    }
  }, [toasts.length])

  if (toasts.length === 0) return null

  return (
    <div
      ref={regionRef}
      popover="manual"
      role="region"
      aria-label="通知"
      className="toast-region z-[60]"
    >
      {toasts.map((toast) => (
        <ToastCard key={toast.id} toast={toast} onDismiss={onDismiss} />
      ))}
    </div>
  )
}

const TONE_STYLES: Record<ToastTone, { icon: ReactNode; iconClass: string }> = {
  success: {
    icon: <CheckCircle2 aria-hidden="true" className="size-5" />,
    iconClass: 'text-success',
  },
  error: {
    icon: <AlertCircle aria-hidden="true" className="size-5" />,
    iconClass: 'text-danger',
  },
  info: {
    icon: <Info aria-hidden="true" className="size-5" />,
    iconClass: 'text-accent',
  },
}

function ToastCard({
  toast,
  onDismiss,
}: {
  toast: ToastEntry
  onDismiss: (id: string) => void
}) {
  const cardRef = useRef<HTMLDivElement>(null)
  const [paused, setPaused] = useState(false)

  useEffect(() => {
    if (toast.durationMs <= 0 || paused) return
    const timer = window.setTimeout(() => onDismiss(toast.id), toast.durationMs)
    return () => window.clearTimeout(timer)
  }, [toast.durationMs, toast.id, paused, onDismiss])

  const tone = TONE_STYLES[toast.tone]

  return (
    <div
      ref={cardRef}
      className="toast-item hs-enter"
      onFocusCapture={() => setPaused(true)}
      onBlurCapture={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
          setPaused(false)
        }
      }}
    >
      <span className={cn('mt-0.5 shrink-0', tone.iconClass)}>{tone.icon}</span>
      <div className="min-w-0 flex-1">
        <p className="text-sm font-medium leading-5">{toast.message}</p>
        {toast.detail ? (
          <p className="mt-0.5 text-xs leading-5 text-ink-muted">{toast.detail}</p>
        ) : null}
      </div>
      <button
        type="button"
        onClick={() => onDismiss(toast.id)}
        aria-label="关闭通知"
        className="-mr-1 -mt-1 inline-flex size-8 shrink-0 items-center justify-center rounded-lg text-ink-muted transition-colors hover:bg-surface-2 hover:text-ink"
      >
        <X aria-hidden="true" className="size-4" />
      </button>
    </div>
  )
}
