import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import type { MouseEvent } from 'react'
import { CheckSquare, Images, RefreshCw, Trash2, UploadCloud } from 'lucide-react'
import { batchDeleteFiles, deleteFile } from '../api/client'
import type { Member, Stats } from '../api/types'
import { ConfirmDialog } from '../components/ConfirmDialog'
import { EmptyState } from '../components/EmptyState'
import { MediaCard } from '../components/MediaCard'
import { Spinner } from '../components/Spinner'
import { useToast } from '../components/Toast'
import { ViewerDialog } from '../components/ViewerDialog'
import { groupByMonth } from '../timeline/group'
import { useTimeline } from '../timeline/useTimeline'
import { formatBytes } from '../utils/format'

interface Props {
  member: Member
  stats: Stats | null
  version: number
  onChanged: () => void
  onUploadClick: () => void
}

const SKELETON_ASPECTS = [
  'aspect-[3/4]',
  'aspect-square',
  'aspect-[4/5]',
  'aspect-[4/3]',
  'aspect-[2/3]',
  'aspect-[5/4]',
]

export default function TimelinePage({
  member,
  stats,
  version,
  onChanged,
  onUploadClick,
}: Props) {
  const toast = useToast()
  const timeline = useTimeline(false, version)
  const groups = useMemo(() => groupByMonth(timeline.items), [timeline.items])
  const indexById = useMemo(
    () => new Map(timeline.items.map((item, index) => [item.id, index])),
    [timeline.items],
  )

  const [selecting, setSelecting] = useState(false)
  const [selection, setSelection] = useState<Set<string>>(new Set())
  const lastSelectedId = useRef<string | null>(null)
  const [pendingDelete, setPendingDelete] = useState<string[] | null>(null)
  const [viewingId, setViewingId] = useState<string | null>(null)

  const viewingIndex = viewingId !== null ? (indexById.get(viewingId) ?? -1) : -1

  useEffect(() => {
    if (
      viewingId !== null &&
      !timeline.loading &&
      !timeline.items.some((item) => item.id === viewingId)
    ) {
      setViewingId(null)
    }
  }, [viewingId, timeline.loading, timeline.items])

  const exitSelection = useCallback(() => {
    setSelecting(false)
    setSelection(new Set())
    lastSelectedId.current = null
  }, [])

  const toggleSelect = useCallback(
    (id: string, range: boolean) => {
      const items = timeline.items
      const currentIndex = items.findIndex((item) => item.id === id)
      setSelection((prev) => {
        const next = new Set(prev)
        const anchorId = lastSelectedId.current
        if (range && anchorId) {
          const anchorIndex = items.findIndex((item) => item.id === anchorId)
          if (anchorIndex !== -1 && currentIndex !== -1) {
            const start = Math.min(anchorIndex, currentIndex)
            const end = Math.max(anchorIndex, currentIndex)
            for (let i = start; i <= end; i += 1) next.add(items[i].id)
            return next
          }
        }
        if (next.has(id)) next.delete(id)
        else next.add(id)
        return next
      })
      if (!range) lastSelectedId.current = id
    },
    [timeline.items],
  )

  const allSelected =
    timeline.items.length > 0 && selection.size >= timeline.items.length

  const toggleSelectAll = useCallback(() => {
    if (allSelected) {
      setSelection(new Set())
    } else {
      setSelection(new Set(timeline.items.map((item) => item.id)))
    }
  }, [allSelected, timeline.items])

  const requestDelete = useCallback((ids: string[]) => {
    if (ids.length === 0) return
    setPendingDelete(ids)
  }, [])

  const confirmDelete = useCallback(async () => {
    const ids = pendingDelete
    if (!ids) return
    const single = ids.length === 1
    try {
      let succeeded: string[]
      if (single) {
        await deleteFile(ids[0])
        succeeded = ids
      } else {
        const result = await batchDeleteFiles(ids)
        succeeded = ids.filter((id) => !result.failed.includes(id))
        if (succeeded.length === 0) {
          throw new Error('选中的内容都没能移入回收站，请稍后重试')
        }
      }
      timeline.removeLocal(succeeded)
      setPendingDelete(null)
      exitSelection()
      if (viewingId !== null && succeeded.includes(viewingId)) {
        setViewingId(null)
      }
      if (single) {
        toast.success('已移入回收站', '30 天内可以恢复')
      } else if (succeeded.length === ids.length) {
        toast.success(
          `已移入回收站 ${succeeded.length} 项`,
          '30 天内可以恢复',
        )
      } else {
        toast.info(
          `已移入回收站 ${succeeded.length} 项`,
          `有 ${ids.length - succeeded.length} 项没能移入回收站`,
        )
      }
      onChanged()
    } catch (cause) {
      throw cause
    }
  }, [exitSelection, onChanged, pendingDelete, timeline, toast, viewingId])

  // 接近底部时自动加载下一页；「加载更多」按钮作为无 IntersectionObserver 时的后备。
  const sentinelRef = useRef<HTMLDivElement>(null)
  const { hasMore, loading, loadingMore, loadMore, items } = timeline
  useEffect(() => {
    const node = sentinelRef.current
    if (!node || !hasMore || loading || typeof IntersectionObserver === 'undefined') {
      return
    }
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) loadMore()
      },
      { rootMargin: '600px 0px' },
    )
    observer.observe(node)
    return () => observer.disconnect()
  }, [hasMore, loading, loadMore, items.length])

  const singleDeleteName =
    pendingDelete?.length === 1
      ? timeline.items.find((item) => item.id === pendingDelete[0])?.original_name
      : null

  return (
    <div className={selecting ? 'pb-24 lg:pb-16' : undefined}>
      <header className="mb-5 flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight text-ink">时间线</h1>
          <p className="mt-1 text-sm text-ink-muted">
            {stats
              ? `共 ${stats.files} 个照片和视频 · ${formatBytes(stats.total_bytes)}`
              : '正在加载…'}
          </p>
        </div>
        <div className="flex items-center gap-2">
          {selecting ? (
            <button type="button" className="btn btn-secondary" onClick={exitSelection}>
              完成
            </button>
          ) : (
            <>
              <button
                type="button"
                className="btn btn-secondary"
                onClick={() => setSelecting(true)}
                disabled={timeline.items.length === 0}
              >
                <CheckSquare aria-hidden="true" className="size-4" />
                多选
              </button>
              <button type="button" className="btn btn-primary" onClick={onUploadClick}>
                <UploadCloud aria-hidden="true" className="size-4" />
                上传
              </button>
            </>
          )}
        </div>
      </header>

      {timeline.error ? (
        <div
          role="alert"
          className="mb-4 flex flex-wrap items-center justify-between gap-2 rounded-xl bg-danger-soft px-3 py-2.5 text-sm text-danger-soft-ink"
        >
          <span>{timeline.error}</span>
          <button
            type="button"
            className="btn btn-sm btn-secondary"
            onClick={timeline.retry}
          >
            <RefreshCw aria-hidden="true" className="size-3.5" />
            重试
          </button>
        </div>
      ) : null}

      {loading ? (
        <div aria-busy="true">
          <p className="visually-hidden">正在加载照片和视频</p>
          <div className="columns-2 gap-2.5 sm:columns-3 lg:columns-4 xl:columns-5">
            {Array.from({ length: 12 }, (_, index) => (
              <div
                key={index}
                aria-hidden="true"
                className={`mb-2.5 break-inside-avoid rounded-xl bg-surface-2 ${
                  SKELETON_ASPECTS[index % SKELETON_ASPECTS.length]
                } animate-pulse`}
              />
            ))}
          </div>
        </div>
      ) : null}

      {!loading && !timeline.error && timeline.items.length === 0 ? (
        <EmptyState
          icon={Images}
          title="还没有照片或视频"
          description="上传第一张照片或视频，把家里的美好时刻留在这里。"
          action={
            <button type="button" className="btn btn-primary" onClick={onUploadClick}>
              <UploadCloud aria-hidden="true" className="size-4" />
              上传照片或视频
            </button>
          }
        />
      ) : null}

      {!loading && timeline.items.length > 0 ? (
        <div className="space-y-4">
          {groups.map((group) => (
            <section key={group.key} className="space-y-1">
              <div className="sticky top-14 z-20 -mx-1 flex items-center justify-between gap-2 bg-canvas/90 px-1 py-2 backdrop-blur-md lg:top-0">
                <h2 className="text-sm font-semibold text-ink-muted">{group.label}</h2>
                <span className="text-xs text-ink-subtle">{group.items.length} 项</span>
              </div>
              <div className="columns-2 gap-2.5 sm:columns-3 lg:columns-4 xl:columns-5">
                {group.items.map((file) => (
                  <MediaCard
                    key={file.id}
                    file={file}
                    index={indexById.get(file.id) ?? 0}
                    selecting={selecting}
                    selected={selection.has(file.id)}
                    onOpen={() => setViewingId(file.id)}
                    onToggle={(event: MouseEvent) =>
                      toggleSelect(file.id, event.shiftKey)
                    }
                  />
                ))}
              </div>
            </section>
          ))}

          {hasMore ? (
            <div className="flex flex-col items-center gap-2 py-3">
              <div ref={sentinelRef} aria-hidden="true" className="h-1 w-full" />
              <button
                type="button"
                onClick={loadMore}
                disabled={loadingMore}
                className="btn btn-secondary"
              >
                {loadingMore ? <Spinner /> : null}
                {loadingMore ? '正在加载…' : '加载更多'}
              </button>
            </div>
          ) : (
            <p className="py-4 text-center text-xs text-ink-subtle">没有更多了</p>
          )}
        </div>
      ) : null}

      {selecting ? (
        <div
          role="toolbar"
          aria-label="多选操作"
          className="fixed inset-x-0 bottom-[calc(5rem_+_env(safe-area-inset-bottom,0px))] z-40 mx-auto flex w-[calc(100%-1.5rem)] max-w-2xl flex-wrap items-center gap-2 rounded-2xl border border-line bg-surface/95 p-2 shadow-xl backdrop-blur-md lg:bottom-6"
        >
          <span className="px-2 text-sm font-medium text-ink">
            已选 {selection.size} 项
          </span>
          <button
            type="button"
            className="btn btn-sm btn-ghost"
            onClick={toggleSelectAll}
          >
            {allSelected ? '取消全选' : '全选'}
          </button>
          <div className="ml-auto flex items-center gap-2">
            <button type="button" className="btn btn-sm btn-secondary" onClick={exitSelection}>
              取消选择
            </button>
            <button
              type="button"
              className="btn btn-sm btn-danger"
              disabled={selection.size === 0}
              onClick={() => requestDelete([...selection])}
            >
              <Trash2 aria-hidden="true" className="size-3.5" />
              移入回收站
            </button>
          </div>
        </div>
      ) : null}

      <ViewerDialog
        open={viewingIndex >= 0}
        items={timeline.items}
        index={viewingIndex >= 0 ? viewingIndex : 0}
        onIndexChange={(next) =>
          setViewingId(timeline.items[next]?.id ?? null)
        }
        onClose={() => setViewingId(null)}
        member={member}
        mode="timeline"
        onDelete={(file) => requestDelete([file.id])}
        onRestore={() => undefined}
        onPurge={() => undefined}
      />

      <ConfirmDialog
        open={pendingDelete !== null}
        title="移入回收站？"
        description={
          <>
            <p>
              {singleDeleteName
                ? `「${singleDeleteName}」将移入回收站。`
                : `选中的 ${pendingDelete?.length ?? 0} 项将移入回收站。`}
            </p>
            <p className="mt-1 text-ink-subtle">30 天内可以恢复。</p>
          </>
        }
        confirmLabel="移入回收站"
        tone="danger"
        onConfirm={confirmDelete}
        onClose={() => setPendingDelete(null)}
      />
    </div>
  )
}
