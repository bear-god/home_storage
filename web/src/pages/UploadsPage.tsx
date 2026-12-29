import { useEffect, useMemo, useRef, useState } from 'react'
import type { ChangeEvent } from 'react'
import {
  AlertTriangle,
  FileImage,
  FileVideo,
  Info,
  Pause,
  Play,
  RotateCcw,
  Trash2,
  UploadCloud,
  X,
} from 'lucide-react'
import { isResumable, listCheckpoints } from '../uploads/checkpoint'
import type { Checkpoint } from '../uploads/checkpoint'
import { ALLOWED_TYPES, aggregateProgress } from '../uploads/plan'
import {
  UPLOAD_STATE_LABELS,
  canPause,
  canResume,
  canRetry,
  isActiveState,
  isFinishedState,
} from '../uploads/queueModel'
import type { UploadItem } from '../uploads/queueModel'
import { useUploadQueue } from '../uploads/UploadQueue'
import { useFileDrop } from '../hooks/useFileDrop'
import { EmptyState } from '../components/EmptyState'
import { Spinner } from '../components/Spinner'
import { cn } from '../utils/cn'
import { formatBytes } from '../utils/format'

export default function UploadsPage() {
  const queue = useUploadQueue()
  const inputRef = useRef<HTMLInputElement>(null)
  const [checkpoints, setCheckpoints] = useState<Checkpoint[]>([])

  const openPicker = () => inputRef.current?.click()

  const dragging = useFileDrop((files) => queue.enqueue(files))

  function pick(event: ChangeEvent<HTMLInputElement>) {
    const files = Array.from(event.target.files ?? [])
    queue.enqueue(files)
    event.target.value = ''
  }

  const pendingItems = useMemo(
    () => queue.items.filter((item) => !isFinishedState(item.state)),
    [queue.items],
  )
  const activeCount = queue.items.filter((item) => isActiveState(item.state)).length
  const doneCount = queue.items.filter((item) => item.state === 'done').length
  const failedCount = queue.items.filter((item) => item.state === 'failed').length

  const overall = useMemo(
    () =>
      aggregateProgress(
        pendingItems.map((item) => ({
          loaded: item.loaded,
          total: item.file.size,
        })),
      ),
    [pendingItems],
  )

  useEffect(() => {
    let cancelled = false
    listCheckpoints()
      .then((list) => {
        if (!cancelled) setCheckpoints(list.filter((entry) => isResumable(entry)))
      })
      .catch(() => undefined)
    return () => {
      cancelled = true
    }
  }, [pendingItems.length])

  return (
    <div className="space-y-5">
      <header>
        <h1 className="text-2xl font-semibold tracking-tight text-ink">上传</h1>
        <p className="mt-1 text-sm text-ink-muted">
          把照片和视频添加到家庭空间；离开这个页面也不会中断上传，可以在导航栏查看进度。
        </p>
      </header>

      <section
        aria-label="上传照片和视频"
        className="rounded-2xl border-2 border-dashed border-line bg-surface/60 px-5 py-8 text-center transition-colors sm:px-8"
      >
        <button
          type="button"
          className="btn btn-primary btn-lg"
          onClick={openPicker}
        >
          <UploadCloud aria-hidden="true" className="size-5" />
          选择照片或视频
        </button>
        <input
          ref={inputRef}
          type="file"
          multiple
          // 显式列出类型，**不要用 image/***：WebKit 会把它当字面量并误触发转码（#4）。
          accept={ALLOWED_TYPES.join(',')}
          onChange={pick}
          className="hidden"
        />
      </section>

      {queue.rejections.length > 0 ? (
        <section
          role="alert"
          className="rounded-2xl border border-warn/30 bg-warn-soft p-4 text-sm text-warn-soft-ink"
        >
          <div className="flex items-start justify-between gap-3">
            <div className="flex min-w-0 items-start gap-2">
              <AlertTriangle aria-hidden="true" className="mt-0.5 size-4 shrink-0" />
              <div className="min-w-0">
                <p className="font-medium">
                  有 {queue.rejections.length} 个文件没有添加
                </p>
                <ul className="mt-1 space-y-0.5 text-xs leading-5">
                  {queue.rejections.map((rejection, index) => (
                    <li key={`${rejection.name}-${index}`} className="break-all">
                      {rejection.name}：{rejection.reason}
                    </li>
                  ))}
                </ul>
              </div>
            </div>
            <button
              type="button"
              onClick={queue.clearRejections}
              aria-label="关闭提示"
              className="inline-flex size-8 shrink-0 items-center justify-center rounded-lg transition-colors hover:bg-black/5"
            >
              <X aria-hidden="true" className="size-4" />
            </button>
          </div>
        </section>
      ) : null}

      {checkpoints.length > 0 ? (
        <section className="flex items-start gap-2.5 rounded-2xl border border-line bg-surface p-4 text-sm text-ink-muted">
          <Info aria-hidden="true" className="mt-0.5 size-4.5 shrink-0 text-accent" />
          <div className="min-w-0">
            <p className="font-medium text-ink">有上传中断的文件</p>
            <p className="mt-1 text-xs leading-5">
              重新选择下面这些文件，会从中断的地方继续：
            </p>
            <ul className="mt-1.5 space-y-0.5 text-xs leading-5">
              {checkpoints.map((checkpoint) => (
                <li key={checkpoint.uploadId} className="break-all">
                  {checkpoint.name}（{formatBytes(checkpoint.size)}）
                </li>
              ))}
            </ul>
          </div>
        </section>
      ) : null}

      <section className="space-y-3" aria-labelledby="queue-heading">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 id="queue-heading" className="text-base font-semibold text-ink">
              上传任务
            </h2>
            <p className="mt-0.5 text-xs text-ink-muted">
              {queue.items.length === 0
                ? '添加照片或视频后会显示在这里'
                : `共 ${queue.items.length} 项 · 进行中 ${activeCount} · 已完成 ${doneCount} · 失败 ${failedCount}`}
            </p>
          </div>
          {doneCount > 0 ? (
            <button
              type="button"
              className="btn btn-sm btn-secondary"
              onClick={queue.clearFinished}
            >
              清除已完成
            </button>
          ) : null}
        </div>

        {pendingItems.length > 0 ? (
          <div className="card space-y-2 p-4">
            <div className="flex items-center justify-between gap-2 text-xs text-ink-muted">
              <span>总进度</span>
              <span>
                {formatBytes(overall.loaded)} / {formatBytes(overall.total)}（
                {Math.round(overall.ratio * 100)}%）
              </span>
            </div>
            <progress
              className="app-progress"
              max={1}
              value={overall.ratio}
              aria-label="总上传进度"
            />
          </div>
        ) : null}

        {queue.items.length === 0 ? (
          <EmptyState
            action={
              <button type="button" className="btn btn-secondary" onClick={openPicker}>
                <UploadCloud aria-hidden="true" className="size-4" />
                选择照片或视频
              </button>
            }
          />
        ) : (
          <ul className="space-y-2.5">
            {queue.items.map((item) => (
              <UploadRow key={item.id} item={item} queue={queue} />
            ))}
          </ul>
        )}
      </section>

      {dragging ? (
        <div
          aria-hidden="true"
          className="pointer-events-none fixed inset-0 z-50 grid place-items-center bg-canvas/85 p-6 backdrop-blur-sm"
        >
          <div className="flex flex-col items-center gap-3 rounded-3xl border-2 border-dashed border-accent bg-surface px-10 py-12 text-center shadow-2xl">
            <UploadCloud aria-hidden="true" className="size-10 text-accent" />
            <p className="text-lg font-semibold text-ink">松手即可上传</p>
            <p className="text-sm text-ink-muted">可以一次添加多个照片或视频</p>
          </div>
        </div>
      ) : null}
    </div>
  )
}

function UploadRow({
  item,
  queue,
}: {
  item: UploadItem
  queue: ReturnType<typeof useUploadQueue>
}) {
  const video = item.contentType.startsWith('video/')
  const ratio =
    item.file.size > 0 ? Math.min(1, item.loaded / item.file.size) : 0
  const percent = Math.round(ratio * 100)
  const paused = item.state === 'paused'
  const failed = item.state === 'failed'
  const done = item.state === 'done'
  const preparing = item.state === 'preparing'
  const Icon = video ? FileVideo : FileImage

  return (
    <li className="card flex items-start gap-3 p-3 sm:p-4">
      <div className="relative size-14 shrink-0 overflow-hidden rounded-lg bg-surface-2 sm:size-16">
        {item.previewUrl ? (
          <img
            src={item.previewUrl}
            alt=""
            className="size-full object-cover"
            draggable={false}
          />
        ) : (
          <span className="flex size-full items-center justify-center text-ink-subtle">
            <Icon aria-hidden="true" className="size-6" />
          </span>
        )}
      </div>

      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-start justify-between gap-x-3 gap-y-1">
          <div className="min-w-0">
            <p className="truncate text-sm font-medium text-ink" title={item.file.name}>
              {item.file.name}
            </p>
            <p className="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-ink-muted">
              <span className={cn(failed && 'text-danger-soft-ink')}>
                {UPLOAD_STATE_LABELS[item.state]}
                {done ? '' : ` · ${formatBytes(item.loaded)} / ${formatBytes(item.file.size)} · ${percent}%`}
                {done ? ` · ${formatBytes(item.file.size)}` : ''}
              </span>
              {item.resumable && !done && !failed ? (
                <span className="rounded-full bg-accent-soft px-2 py-0.5 text-[11px] font-medium text-accent-soft-ink">
                  可继续上传
                </span>
              ) : null}
            </p>
          </div>

          <div className="flex shrink-0 items-center gap-1">
            {canPause(item.state) ? (
              <button
                type="button"
                className="btn btn-sm btn-ghost"
                onClick={() => queue.pause(item.id)}
                aria-label={`暂停 ${item.file.name}`}
              >
                <Pause aria-hidden="true" className="size-3.5" />
                暂停
              </button>
            ) : null}
            {canResume(item.state) ? (
              <button
                type="button"
                className="btn btn-sm btn-secondary"
                onClick={() => queue.resume(item.id)}
                aria-label={`继续 ${item.file.name}`}
              >
                <Play aria-hidden="true" className="size-3.5" />
                继续
              </button>
            ) : null}
            {canRetry(item.state) ? (
              <button
                type="button"
                className="btn btn-sm btn-secondary"
                onClick={() => queue.retry(item.id)}
                aria-label={`重试 ${item.file.name}`}
              >
                <RotateCcw aria-hidden="true" className="size-3.5" />
                重试
              </button>
            ) : null}
            <button
              type="button"
              className="btn btn-sm btn-ghost"
              onClick={() => queue.remove(item.id)}
              aria-label={done ? `从列表移除 ${item.file.name}` : `移除 ${item.file.name}`}
            >
              {done ? (
                <X aria-hidden="true" className="size-3.5" />
              ) : (
                <Trash2 aria-hidden="true" className="size-3.5" />
              )}
            </button>
          </div>
        </div>

        {!done ? (
          preparing ? (
            <div className="mt-2 flex items-center gap-2 text-xs text-ink-muted">
              <Spinner />
              正在准备预览…
            </div>
          ) : (
            <progress
              className="app-progress mt-2"
              max={1}
              value={ratio}
              data-tone={failed ? 'danger' : undefined}
              aria-label={`${item.file.name} 上传进度`}
            />
          )
        ) : null}

        {item.error ? (
          <p className="mt-1.5 text-xs leading-5 text-danger-soft-ink">
            {item.error}
          </p>
        ) : null}

        {paused ? (
          <p className="mt-1 text-xs text-ink-subtle">
            已暂停，点击「继续」可以接着上传。
          </p>
        ) : null}
      </div>
    </li>
  )
}
