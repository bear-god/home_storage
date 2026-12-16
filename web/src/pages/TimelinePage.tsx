import { useMemo, useState } from 'react'
import {
  batchDeleteFiles,
  deleteFile,
  purgeFile,
  restoreFile,
} from '../api/client'
import type { FileItem, Member } from '../api/types'
import { formatDay, formatDuration, groupByMonth, sortTimestamp } from '../timeline/group'
import { useTimeline } from '../timeline/useTimeline'

interface Props {
  member: Member
  onChanged?: () => void
}

function isVideo(file: FileItem): boolean {
  return file.content_type.startsWith('video/')
}

/** 卡片用的预览图：视频优先封面，图片优先缩略图。 */
function previewUrl(file: FileItem): string | null {
  return isVideo(file)
    ? (file.cover_url ?? file.thumb_url ?? file.url)
    : (file.thumb_url ?? file.url)
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  const index = Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)))
  return `${(bytes / 1024 ** index).toFixed(index === 0 ? 0 : 1)} ${units[index]}`
}

export default function TimelinePage({ member, onChanged }: Props) {
  const [deleted, setDeleted] = useState(false)
  const [selecting, setSelecting] = useState(false)
  const [selection, setSelection] = useState<Set<string>>(new Set())
  const [openId, setOpenId] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [message, setMessage] = useState<string | null>(null)

  const timeline = useTimeline(deleted)
  const groups = useMemo(() => groupByMonth(timeline.items), [timeline.items])
  const open = timeline.items.find((item) => item.id === openId) ?? null

  function switchMode(next: boolean) {
    if (next === deleted) return
    setDeleted(next)
    setSelecting(false)
    setSelection(new Set())
    setOpenId(null)
    setMessage(null)
  }

  function toggleSelect(id: string) {
    setSelection((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  async function run(action: () => Promise<unknown>, done: string) {
    setBusy(true)
    setMessage(null)
    try {
      await action()
      setMessage(done)
      setSelecting(false)
      setSelection(new Set())
      setOpenId(null)
      timeline.reload()
      onChanged?.()
    } catch (cause: unknown) {
      setMessage(cause instanceof Error ? cause.message : '操作失败')
    } finally {
      setBusy(false)
    }
  }

  function onCardClick(file: FileItem) {
    if (selecting) {
      toggleSelect(file.id)
      return
    }
    setOpenId(file.id)
  }

  const selectedIds = [...selection]

  return (
    <section className="space-y-4">
      <header className="flex flex-wrap items-center justify-between gap-2">
        <div className="inline-flex overflow-hidden rounded-lg border border-slate-300 text-sm">
          <button
            type="button"
            onClick={() => switchMode(false)}
            className={`px-3 py-1.5 ${deleted ? 'bg-white text-slate-600' : 'bg-slate-900 text-white'}`}
          >
            时间线
          </button>
          <button
            type="button"
            onClick={() => switchMode(true)}
            className={`px-3 py-1.5 ${deleted ? 'bg-slate-900 text-white' : 'bg-white text-slate-600'}`}
          >
            回收站
          </button>
        </div>

        {selecting ? (
          <div className="flex items-center gap-2 text-sm">
            <span className="text-slate-600">已选 {selectedIds.length} 项</span>
            {deleted ? (
              <button
                type="button"
                disabled={busy || selectedIds.length === 0}
                onClick={() =>
                  void run(async () => {
                    for (const id of selectedIds) await restoreFile(id)
                  }, '已恢复')
                }
                className="rounded-lg border border-slate-300 px-3 py-1.5 text-slate-700 disabled:opacity-50"
              >
                恢复
              </button>
            ) : (
              <button
                type="button"
                disabled={busy || selectedIds.length === 0}
                onClick={() =>
                  void run(
                    () => batchDeleteFiles(selectedIds),
                    `已移入回收站 ${selectedIds.length} 项`,
                  )
                }
                className="rounded-lg bg-red-600 px-3 py-1.5 text-white disabled:opacity-50"
              >
                移入回收站
              </button>
            )}
            <button
              type="button"
              onClick={() => {
                setSelecting(false)
                setSelection(new Set())
              }}
              className="rounded-lg border border-slate-200 px-3 py-1.5 text-slate-500"
            >
              取消
            </button>
          </div>
        ) : timeline.items.length > 0 ? (
          <button
            type="button"
            onClick={() => setSelecting(true)}
            className="rounded-lg border border-slate-300 px-3 py-1.5 text-sm text-slate-700"
          >
            多选
          </button>
        ) : null}
      </header>

      {message ? (
        <p role="status" className="rounded-lg bg-slate-100 px-3 py-2 text-sm text-slate-700">
          {message}
        </p>
      ) : null}

      {timeline.error ? (
        <p role="alert" className="rounded-lg bg-red-50 px-3 py-2 text-sm text-red-700">
          {timeline.error}
        </p>
      ) : null}

      {groups.map((group) => (
        <div key={group.key} className="space-y-2">
          <h3 className="text-sm font-medium text-slate-500">{group.label}</h3>
          {/* 瀑布流用 CSS 多列实现：保持原比例，不做裁切（#7 的选择）。 */}
          <div className="columns-2 gap-3 sm:columns-3 lg:columns-4">
            {group.items.map((file) => {
              const preview = previewUrl(file)
              const duration = formatDuration(file.duration_ms)
              const selected = selection.has(file.id)
              return (
                <button
                  key={file.id}
                  type="button"
                  onClick={() => onCardClick(file)}
                  style={{
                    aspectRatio:
                      file.width && file.height
                        ? `${file.width} / ${file.height}`
                        : undefined,
                  }}
                  className={`relative mb-3 block w-full break-inside-avoid overflow-hidden rounded-xl bg-slate-100 ${
                    selected ? 'ring-4 ring-inset ring-sky-500' : ''
                  }`}
                >
                  {preview ? (
                    <img
                      src={preview}
                      alt={file.original_name}
                      loading="lazy"
                      className="w-full"
                    />
                  ) : (
                    <span className="flex h-full w-full items-center justify-center p-2 text-xs text-slate-500">
                      {file.original_name}
                    </span>
                  )}

                  {isVideo(file) ? (
                    <>
                      <span className="pointer-events-none absolute inset-0 flex items-center justify-center text-2xl text-white/90 drop-shadow">
                        ▶
                      </span>
                      <span className="pointer-events-none absolute bottom-1 right-1 rounded bg-black/70 px-1.5 py-0.5 text-xs text-white">
                        {duration ?? '视频'}
                      </span>
                    </>
                  ) : null}

                  {selected ? (
                    <span className="absolute left-1 top-1 flex h-5 w-5 items-center justify-center rounded-full bg-sky-500 text-xs text-white">
                      ✓
                    </span>
                  ) : null}
                </button>
              )
            })}
          </div>
        </div>
      ))}

      {timeline.loading ? (
        <p className="py-6 text-center text-sm text-slate-500">正在加载…</p>
      ) : null}

      {!timeline.loading && timeline.items.length === 0 ? (
        <p className="py-10 text-center text-sm text-slate-500">
          {deleted ? '回收站是空的' : '还没有照片或视频，去「上传」标签页传一些吧'}
        </p>
      ) : null}

      {timeline.hasMore && !timeline.loading ? (
        <div className="flex justify-center py-4">
          <button
            type="button"
            onClick={timeline.loadMore}
            className="rounded-lg border border-slate-300 px-4 py-2 text-sm text-slate-700"
          >
            加载更多
          </button>
        </div>
      ) : null}

      {open ? (
        <DetailOverlay
          file={open}
          isAdmin={member.is_admin}
          busy={busy}
          onClose={() => setOpenId(null)}
          onDelete={() =>
            void run(() => deleteFile(open.id), '已移入回收站')
          }
          onRestore={() => void run(() => restoreFile(open.id), '已恢复')}
          onPurge={() => void run(() => purgeFile(open.id), '已彻底删除')}
          deleted={deleted}
        />
      ) : null}
    </section>
  )
}

interface OverlayProps {
  file: FileItem
  isAdmin: boolean
  busy: boolean
  deleted: boolean
  onClose: () => void
  onDelete: () => void
  onRestore: () => void
  onPurge: () => void
}

function DetailOverlay({
  file,
  isAdmin,
  busy,
  deleted,
  onClose,
  onDelete,
  onRestore,
  onPurge,
}: OverlayProps) {
  const [playbackFailed, setPlaybackFailed] = useState(false)
  const video = isVideo(file)
  const timestamp = sortTimestamp(file)

  return (
    <div className="fixed inset-0 z-50 flex flex-col bg-black/80 p-4">
      <div className="flex items-center justify-between text-white">
        <p className="truncate pr-4 text-sm">{file.original_name}</p>
        <button type="button" onClick={onClose} className="rounded px-2 py-1 text-sm">
          关闭
        </button>
      </div>

      <div className="flex flex-1 items-center justify-center overflow-hidden py-4">
        {video ? (
          playbackFailed ? (
            <div className="space-y-2 text-center text-white">
              {file.cover_url ? (
                <img
                  src={file.cover_url}
                  alt={file.original_name}
                  className="max-h-[60vh] rounded-lg"
                />
              ) : null}
              <p className="text-sm">这个视频无法在浏览器里播放。</p>
              {file.url ? (
                <a href={file.url} className="text-sm underline" download>
                  下载原文件
                </a>
              ) : null}
            </div>
          ) : (
            <video
              src={file.url ?? undefined}
              controls
              playsInline
              autoPlay
              onError={() => setPlaybackFailed(true)}
              className="max-h-[80vh] w-full rounded-lg"
            />
          )
        ) : (file.thumb_1280_url ?? file.url) ? (
          <img
            src={file.thumb_1280_url ?? file.url ?? ''}
            alt={file.original_name}
            className="max-h-[80vh] w-auto rounded-lg"
          />
        ) : (
          <p className="text-sm text-white">{file.original_name}</p>
        )}
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl bg-white/95 px-4 py-3 text-sm">
        <div className="space-y-0.5 text-slate-600">
          <p>
            {formatDay(timestamp)} · {formatBytes(file.size_bytes)} ·{' '}
            {file.uploaded_by.username}
          </p>
          {formatDuration(file.duration_ms) ? (
            <p>时长 {formatDuration(file.duration_ms)}</p>
          ) : null}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {file.url ? (
            <a
              href={file.url}
              download
              className="rounded-lg border border-slate-300 px-3 py-1.5 text-slate-700"
            >
              下载
            </a>
          ) : null}

          {deleted ? (
            <>
              <button
                type="button"
                disabled={busy}
                onClick={onRestore}
                className="rounded-lg border border-slate-300 px-3 py-1.5 text-slate-700 disabled:opacity-50"
              >
                恢复
              </button>
              {isAdmin ? (
                <button
                  type="button"
                  disabled={busy}
                  onClick={onPurge}
                  className="rounded-lg bg-red-600 px-3 py-1.5 text-white disabled:opacity-50"
                >
                  彻底删除
                </button>
              ) : null}
            </>
          ) : (
            <button
              type="button"
              disabled={busy}
              onClick={onDelete}
              className="rounded-lg bg-red-600 px-3 py-1.5 text-white disabled:opacity-50"
            >
              删除
            </button>
          )}
        </div>
      </div>
    </div>
  )
}
