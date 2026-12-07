import { useMemo, useRef } from 'react'
import type { ChangeEvent } from 'react'
import { ALLOWED_TYPES, SINGLE_PATH_LIMIT, aggregateProgress } from '../uploads/plan'
import { useUploadQueue } from '../uploads/queue'
import type { UploadItem } from '../uploads/queue'

interface Props {
  onUploaded?: () => void
}

const STATE_LABEL: Record<UploadItem['state'], string> = {
  queued: '排队中',
  preparing: '准备中',
  uploading: '上传中',
  verifying: '校验中',
  paused: '已暂停',
  done: '完成',
  failed: '失败',
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  const index = Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)))
  return `${(bytes / 1024 ** index).toFixed(index === 0 ? 0 : 1)} ${units[index]}`
}

export default function UploadPanel({ onUploaded }: Props) {
  const queue = useUploadQueue(onUploaded)
  const inputRef = useRef<HTMLInputElement>(null)

  const overall = useMemo(
    () =>
      aggregateProgress(
        queue.items
          .filter((item) => item.state !== 'done' && item.state !== 'failed')
          .map((item) => ({ loaded: item.loaded, total: item.file.size })),
      ),
    [queue.items],
  )

  const pending = queue.items.filter((item) => item.state !== 'done').length

  function pick(event: ChangeEvent<HTMLInputElement>) {
    const files = Array.from(event.target.files ?? [])
    queue.enqueue(files)
    event.target.value = ''
  }

  return (
    <section className="space-y-3 rounded-2xl bg-white p-6 shadow-sm">
      <header className="flex items-center justify-between">
        <h2 className="text-sm font-medium text-slate-500">上传</h2>
        {pending > 0 ? (
          <span className="text-xs text-slate-500">
            {formatBytes(overall.loaded)} / {formatBytes(overall.total)}（
            {Math.round(overall.ratio * 100)}%）
          </span>
        ) : null}
      </header>

      <div className="flex flex-wrap items-center gap-2">
        <input
          ref={inputRef}
          type="file"
          multiple
          // 显式列出类型，**不要用 image/***：WebKit 会把它当字面量并误触发转码（#4）。
          accept={ALLOWED_TYPES.join(',')}
          onChange={pick}
          className="hidden"
        />
        <button
          type="button"
          onClick={() => inputRef.current?.click()}
          className="rounded-lg bg-slate-900 px-4 py-2 text-sm font-medium text-white"
        >
          选择照片或视频
        </button>
        {queue.items.some((item) => item.state === 'done') ? (
          <button
            type="button"
            onClick={queue.clearFinished}
            className="rounded-lg border border-slate-300 px-3 py-2 text-sm text-slate-700"
          >
            清除已完成
          </button>
        ) : null}
        <span className="text-xs text-slate-400">
          超过 {formatBytes(SINGLE_PATH_LIMIT)} 的文件会自动走分片
        </span>
      </div>

      {queue.items.length > 0 ? (
        <ul className="divide-y divide-slate-100">
          {queue.items.map((item) => {
            const ratio = item.file.size > 0 ? item.loaded / item.file.size : 0
            return (
              <li key={item.id} className="flex items-center gap-3 py-2">
                <div className="min-w-0 flex-1">
                  <p className="truncate text-sm text-slate-800">{item.file.name}</p>
                  <div className="mt-1 h-1.5 overflow-hidden rounded-full bg-slate-100">
                    <div
                      className={`h-full ${item.state === 'failed' ? 'bg-red-500' : 'bg-slate-800'}`}
                      style={{ width: `${Math.round(Math.min(1, ratio) * 100)}%` }}
                    />
                  </div>
                  <p className="mt-1 text-xs text-slate-500">
                    {STATE_LABEL[item.state]} · {formatBytes(item.file.size)}
                    {item.error ? ` · ${item.error}` : ''}
                  </p>
                </div>

                {item.state === 'uploading' ? (
                  <button
                    type="button"
                    onClick={() => queue.pause(item.id)}
                    className="rounded border border-slate-300 px-2 py-1 text-xs text-slate-700"
                  >
                    暂停
                  </button>
                ) : null}
                {item.state === 'paused' || item.state === 'failed' ? (
                  <button
                    type="button"
                    onClick={() => queue.resume(item.id)}
                    className="rounded border border-slate-300 px-2 py-1 text-xs text-slate-700"
                  >
                    继续
                  </button>
                ) : null}
                {item.state === 'done' ? null : (
                  <button
                    type="button"
                    onClick={() => queue.remove(item.id)}
                    className="rounded border border-slate-200 px-2 py-1 text-xs text-slate-500"
                  >
                    移除
                  </button>
                )}
              </li>
            )
          })}
        </ul>
      ) : null}
    </section>
  )
}
