import { useEffect, useId, useMemo, useState } from 'react'
import {
  ChevronLeft,
  ChevronRight,
  Download,
  FileImage,
  RotateCcw,
  Trash2,
  X,
} from 'lucide-react'
import { getFile } from '../api/client'
import type { FileItem, Member } from '../api/types'
import {
  describeContentType,
  formatBytes,
  formatDateTime,
  formatDuration,
  trashRemainingDays,
} from '../utils/format'
import { detailImageUrl, formatDimensions, isVideo } from '../utils/file'
import { canPurgeTrash } from '../utils/roles'
import { Dialog } from './Dialog'

interface ViewerDialogProps {
  open: boolean
  items: FileItem[]
  index: number
  onIndexChange: (index: number) => void
  onClose: () => void
  member: Member
  mode: 'timeline' | 'trash'
  onDelete: (file: FileItem) => void
  onRestore: (file: FileItem) => void
  onPurge: (file: FileItem) => void
}

const DARK_BUTTON =
  'inline-flex min-h-9 items-center justify-center gap-1.5 rounded-lg border border-white/15 bg-white/10 px-3 py-1.5 text-xs font-medium text-white transition hover:bg-white/20 disabled:opacity-40'

export function ViewerDialog({
  open,
  items,
  index,
  onIndexChange,
  onClose,
  member,
  mode,
  onDelete,
  onRestore,
  onPurge,
}: ViewerDialogProps) {
  const titleId = useId()
  const base = index >= 0 ? items[index] ?? null : null
  const [detail, setDetail] = useState<FileItem | null>(null)

  useEffect(() => {
    setDetail(null)
    const id = base?.id
    if (!id || !open) return
    // 列表里的访问链接还有 5 分钟以上有效期时不必重签，避免详情打开瞬间图片重载。
    if (
      base?.expires_at &&
      base.expires_at > Date.now() + 5 * 60 * 1000
    ) {
      return
    }
    let cancelled = false
    getFile(id)
      .then((fresh) => {
        if (!cancelled) setDetail(fresh)
      })
      .catch(() => {
        // 列表里的访问链接仍可先用；失败（例如会话过期）由全局 401 处理。
      })
    return () => {
      cancelled = true
    }
  }, [base?.id, base?.expires_at, open])

  const file = detail ?? base

  useEffect(() => {
    if (!open) return
    const handleKey = (event: KeyboardEvent) => {
      const target = event.target as Element | null
      const targetDialog = target?.closest?.('dialog')
      if (targetDialog && !targetDialog.classList.contains('dialog-viewer')) return
      if (event.key === 'ArrowLeft' && index > 0) {
        event.preventDefault()
        onIndexChange(index - 1)
      } else if (event.key === 'ArrowRight' && index < items.length - 1) {
        event.preventDefault()
        onIndexChange(index + 1)
      }
    }
    window.addEventListener('keydown', handleKey)
    return () => window.removeEventListener('keydown', handleKey)
  }, [open, index, items.length, onIndexChange])

  const dimensions = file ? formatDimensions(file.width, file.height) : null
  const duration = file ? formatDuration(file.duration_ms) : null
  const canNavigate = items.length > 1

  return (
    <Dialog
      open={open && Boolean(file)}
      onClose={onClose}
      closedBy="any"
      labelledBy={titleId}
      className="dialog-viewer"
    >
      {open && file ? (
        <div className="flex h-full min-h-0 flex-col">
          <header className="flex shrink-0 items-center gap-3 border-b border-white/10 px-3 py-2.5 sm:px-4">
            <h1
              id={titleId}
              className="min-w-0 flex-1 truncate text-sm font-medium text-white/90"
              title={file.original_name}
            >
              {file.original_name}
            </h1>
            {canNavigate ? (
              <span className="shrink-0 rounded-full bg-white/10 px-2.5 py-0.5 text-xs text-white/70">
                {index + 1} / {items.length}
              </span>
            ) : null}
            <button
              type="button"
              onClick={onClose}
              aria-label="关闭"
              data-autofocus
              className="inline-flex size-10 shrink-0 items-center justify-center rounded-lg text-white/80 transition hover:bg-white/10 hover:text-white"
            >
              <X aria-hidden="true" className="size-5" />
            </button>
          </header>

          <div className="relative flex min-h-0 flex-1 items-center justify-center overflow-hidden p-3 sm:p-5">
            <ViewerMedia key={file.id} file={file} />

            {canNavigate ? (
              <>
                <button
                  type="button"
                  onClick={() => onIndexChange(index - 1)}
                  disabled={index <= 0}
                  aria-label="上一个"
                  className="absolute left-2 top-1/2 inline-flex size-10 -translate-y-1/2 items-center justify-center rounded-full bg-black/55 text-white backdrop-blur-sm transition hover:bg-black/75 disabled:opacity-25 sm:left-4"
                >
                  <ChevronLeft aria-hidden="true" className="size-5" />
                </button>
                <button
                  type="button"
                  onClick={() => onIndexChange(index + 1)}
                  disabled={index >= items.length - 1}
                  aria-label="下一个"
                  className="absolute right-2 top-1/2 inline-flex size-10 -translate-y-1/2 items-center justify-center rounded-full bg-black/55 text-white backdrop-blur-sm transition hover:bg-black/75 disabled:opacity-25 sm:right-4"
                >
                  <ChevronRight aria-hidden="true" className="size-5" />
                </button>
              </>
            ) : null}
          </div>

          <footer className="shrink-0 border-t border-white/10 bg-black/40 px-3 py-3 sm:px-4">
            <div className="flex flex-wrap items-end justify-between gap-3">
              <dl className="flex min-w-0 flex-wrap gap-x-4 gap-y-1 text-xs leading-5 text-white/70">
                <div>
                  <dt className="sr-only">时间</dt>
                  <dd>
                    {file.taken_at !== null
                      ? `拍摄于 ${formatDateTime(file.taken_at)}`
                      : `上传于 ${formatDateTime(file.created_at)}`}
                  </dd>
                </div>
                <div>
                  <dt className="sr-only">大小</dt>
                  <dd>{formatBytes(file.size_bytes)}</dd>
                </div>
                {dimensions ? (
                  <div>
                    <dt className="sr-only">尺寸</dt>
                    <dd>{dimensions}</dd>
                  </div>
                ) : null}
                {duration ? (
                  <div>
                    <dt className="sr-only">时长</dt>
                    <dd>时长 {duration}</dd>
                  </div>
                ) : null}
                <div>
                  <dt className="sr-only">上传人</dt>
                  <dd>由 {file.uploaded_by.username} 上传</dd>
                </div>
                <div>
                  <dt className="sr-only">类型</dt>
                  <dd>{describeContentType(file.content_type)}</dd>
                </div>
                {file.deleted_at !== null ? (
                  <div className="text-amber-300">
                    <dt className="sr-only">删除时间</dt>
                    <dd>
                      删除于 {formatDateTime(file.deleted_at)} · 剩余{' '}
                      {trashRemainingDays(file.deleted_at)} 天
                    </dd>
                  </div>
                ) : null}
              </dl>

              <div className="flex flex-wrap items-center gap-2">
                {file.url ? (
                  <a
                    href={file.url}
                    download
                    target="_blank"
                    rel="noopener noreferrer"
                    className={DARK_BUTTON}
                  >
                    <Download aria-hidden="true" className="size-3.5" />
                    下载
                  </a>
                ) : null}

                {mode === 'timeline' ? (
                  <button
                    type="button"
                    onClick={() => onDelete(file)}
                    className="inline-flex min-h-9 items-center justify-center gap-1.5 rounded-lg bg-danger px-3 py-1.5 text-xs font-medium text-danger-fg transition hover:bg-danger-hover"
                  >
                    <Trash2 aria-hidden="true" className="size-3.5" />
                    移入回收站
                  </button>
                ) : (
                  <>
                    <button
                      type="button"
                      onClick={() => onRestore(file)}
                      className="inline-flex min-h-9 items-center justify-center gap-1.5 rounded-lg bg-white px-3 py-1.5 text-xs font-medium text-neutral-900 transition hover:bg-white/90"
                    >
                      <RotateCcw aria-hidden="true" className="size-3.5" />
                      恢复
                    </button>
                    {canPurgeTrash(member.role) ? (
                      <button
                        type="button"
                        onClick={() => onPurge(file)}
                        className="inline-flex min-h-9 items-center justify-center gap-1.5 rounded-lg bg-danger px-3 py-1.5 text-xs font-medium text-danger-fg transition hover:bg-danger-hover"
                      >
                        <Trash2 aria-hidden="true" className="size-3.5" />
                        彻底删除
                      </button>
                    ) : null}
                  </>
                )}
              </div>
            </div>
          </footer>
        </div>
      ) : null}
    </Dialog>
  )
}

function ViewerMedia({ file }: { file: FileItem }) {
  if (isVideo(file)) return <VideoStage file={file} />
  return <ImageStage file={file} />
}

function ImageStage({ file }: { file: FileItem }) {
  const sources = useMemo(() => {
    const list: string[] = []
    const primary = detailImageUrl(file)
    if (primary) list.push(primary)
    if (file.url && !list.includes(file.url)) list.push(file.url)
    return list
  }, [file])
  const [sourceIndex, setSourceIndex] = useState(0)
  const src = sources[sourceIndex]

  if (!src) return <MediaFallback file={file} />

  return (
    <img
      src={src}
      alt={file.original_name}
      onError={() => setSourceIndex((value) => value + 1)}
      className="max-h-full max-w-full rounded-lg object-contain shadow-2xl"
    />
  )
}

function VideoStage({ file }: { file: FileItem }) {
  const [failed, setFailed] = useState(false)
  const reduceMotion =
    typeof window !== 'undefined' &&
    typeof window.matchMedia === 'function' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches

  if (failed || !file.url) {
    return (
      <div className="space-y-3 text-center text-white/90">
        {file.cover_url ? (
          <img
            src={file.cover_url}
            alt={file.original_name}
            className="mx-auto max-h-[50vh] rounded-lg"
          />
        ) : (
          <FileImage aria-hidden="true" className="mx-auto size-10 text-white/40" />
        )}
        <p className="text-sm">这个视频暂时无法播放。</p>
        {file.url ? (
          <a
            href={file.url}
            download
            target="_blank"
            rel="noopener noreferrer"
            className="text-sm underline underline-offset-2"
          >
            下载视频
          </a>
        ) : null}
      </div>
    )
  }

  return (
    <video
      src={file.url}
      poster={file.cover_url ?? undefined}
      controls
      playsInline
      preload="metadata"
      autoPlay={!reduceMotion}
      width={file.width ?? undefined}
      height={file.height ?? undefined}
      onError={() => setFailed(true)}
      className="h-auto w-auto max-h-full max-w-full rounded-lg bg-black shadow-2xl"
    />
  )
}

function MediaFallback({ file }: { file: FileItem }) {
  return (
    <div className="flex max-w-xs flex-col items-center gap-2 text-center text-white/80">
      <FileImage aria-hidden="true" className="size-10 text-white/40" />
      <p className="text-sm font-medium text-white/90">{file.original_name}</p>
      <p className="text-xs leading-5 text-white/60">
        暂时无法预览，可以先下载下来查看。
      </p>
    </div>
  )
}
