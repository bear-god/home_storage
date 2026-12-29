import { useEffect, useRef } from 'react'
import type { ReactNode } from 'react'
import { cn } from '../utils/cn'

export interface DialogProps {
  open: boolean
  onClose: () => void
  labelledBy?: string
  label?: string
  /** 默认只允许 Esc / 关闭按钮；确认弹窗和灯箱可用 `any` 支持点遮罩关闭。 */
  closedBy?: 'any' | 'closerequest' | 'none'
  /** 提交中 / 不可关闭时阻止 Esc 与遮罩关闭。 */
  closeDisabled?: boolean
  className?: string
  children: ReactNode
}

/**
 * 原生 `<dialog>` 的受控封装。
 *
 * 浏览器负责焦点陷阱、top layer、`::backdrop`、Esc 与返还焦点；
 * 这里只做「open 状态 ↔ showModal()」的同步，以及在浏览器缺少
 * `closedby` 时补上点遮罩关闭的降级逻辑。
 */
export function Dialog({
  open,
  onClose,
  labelledBy,
  label,
  closedBy = 'closerequest',
  closeDisabled = false,
  className,
  children,
}: DialogProps) {
  const ref = useRef<HTMLDialogElement>(null)
  const openRef = useRef(open)
  const onCloseRef = useRef(onClose)
  const closeDisabledRef = useRef(closeDisabled)
  openRef.current = open
  onCloseRef.current = onClose
  closeDisabledRef.current = closeDisabled

  useEffect(() => {
    const dialog = ref.current
    if (!dialog) return
    if (open) {
      if (!dialog.open) {
        dialog.returnValue = ''
        if (typeof dialog.showModal === 'function') {
          dialog.showModal()
        } else {
          dialog.setAttribute('open', '')
        }
        const target = dialog.querySelector<HTMLElement>('[data-autofocus]')
        target?.focus()
      }
    } else if (dialog.open) {
      dialog.close()
    }
  }, [open])

  useEffect(() => {
    const dialog = ref.current
    if (!dialog) return
    const effectiveClosedBy = closeDisabled ? 'none' : closedBy
    dialog.setAttribute('closedby', effectiveClosedBy)

    // 浏览器不支持 closedby 时，用指针坐标判断点的是不是遮罩。
    if (
      effectiveClosedBy !== 'any' ||
      'closedBy' in HTMLDialogElement.prototype
    ) {
      return
    }
    let pressedOutside = false
    const isOutside = (event: PointerEvent) => {
      const rect = dialog.getBoundingClientRect()
      return (
        event.clientX < rect.left ||
        event.clientX > rect.right ||
        event.clientY < rect.top ||
        event.clientY > rect.bottom
      )
    }
    const onPointerDown = (event: PointerEvent) => {
      pressedOutside = isOutside(event)
    }
    const onPointerUp = (event: PointerEvent) => {
      if (pressedOutside && isOutside(event)) dialog.close()
    }
    dialog.addEventListener('pointerdown', onPointerDown)
    dialog.addEventListener('pointerup', onPointerUp)
    return () => {
      dialog.removeEventListener('pointerdown', onPointerDown)
      dialog.removeEventListener('pointerup', onPointerUp)
    }
  }, [closedBy, closeDisabled])

  useEffect(() => {
    const dialog = ref.current
    if (!dialog) return
    const handleClose = () => {
      if (openRef.current) onCloseRef.current()
    }
    const handleCancel = (event: Event) => {
      if (closeDisabledRef.current) event.preventDefault()
    }
    dialog.addEventListener('close', handleClose)
    dialog.addEventListener('cancel', handleCancel)
    return () => {
      dialog.removeEventListener('close', handleClose)
      dialog.removeEventListener('cancel', handleCancel)
    }
  }, [])

  return (
    <dialog
      ref={ref}
      aria-labelledby={labelledBy}
      aria-label={labelledBy ? undefined : label}
      className={cn('dialog', className)}
    >
      {children}
    </dialog>
  )
}
