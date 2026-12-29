import { useEffect, useId, useState } from 'react'
import type { ReactNode } from 'react'
import { AlertCircle } from 'lucide-react'
import { Dialog } from './Dialog'
import { Spinner } from './Spinner'
import { cn } from '../utils/cn'
import { userMessage } from '../utils/errors'

interface ConfirmDialogProps {
  open: boolean
  title: string
  description?: ReactNode
  confirmLabel?: string
  cancelLabel?: string
  tone?: 'default' | 'danger'
  onConfirm: () => void | Promise<void>
  onClose: () => void
}

export function ConfirmDialog({
  open,
  title,
  description,
  confirmLabel = '确定',
  cancelLabel = '取消',
  tone = 'default',
  onConfirm,
  onClose,
}: ConfirmDialogProps) {
  const titleId = useId()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (!open) setError(null)
  }, [open])

  async function handleConfirm() {
    if (busy) return
    setBusy(true)
    setError(null)
    try {
      await onConfirm()
    } catch (cause) {
      // 在弹窗内展示错误，避免把 toast 弹在模态框背后。
      setError(userMessage(cause, '操作没有成功，请稍后重试'))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog
      open={open}
      onClose={onClose}
      closeDisabled={busy}
      closedBy="any"
      labelledBy={titleId}
    >
      <div className="p-5 sm:p-6">
        <h1 id={titleId} className="text-lg font-semibold text-ink">
          {title}
        </h1>
        {description ? (
          <div className="mt-2 text-sm leading-6 text-ink-muted">{description}</div>
        ) : null}
        {error ? (
          <p
            role="alert"
            className="mt-3 flex items-start gap-2 rounded-xl bg-danger-soft px-3 py-2.5 text-sm text-danger-soft-ink"
          >
            <AlertCircle aria-hidden="true" className="mt-0.5 size-4 shrink-0" />
            <span className="min-w-0">{error}</span>
          </p>
        ) : null}
        <div className="mt-6 flex flex-wrap justify-end gap-2">
          <button
            type="button"
            className="btn btn-secondary"
            onClick={onClose}
            disabled={busy}
            autoFocus
            data-autofocus
          >
            {cancelLabel}
          </button>
          <button
            type="button"
            className={cn('btn', tone === 'danger' ? 'btn-danger' : 'btn-primary')}
            onClick={() => void handleConfirm()}
            disabled={busy}
          >
            {busy ? <Spinner /> : null}
            {confirmLabel}
          </button>
        </div>
      </div>
    </Dialog>
  )
}
