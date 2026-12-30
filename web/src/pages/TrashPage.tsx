import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import type { MouseEvent } from 'react'
import {
  CheckSquare,
  PackageOpen,
  RefreshCw,
  RotateCcw,
  Trash2,
} from 'lucide-react'
import { purgeFile, restoreFile } from '../api/client'
import type { Member } from '../api/types'
import { ConfirmDialog } from '../components/ConfirmDialog'
import { EmptyState } from '../components/EmptyState'
import { MediaCard } from '../components/MediaCard'
import { ViewerDialog } from '../components/ViewerDialog'
import { useToast } from '../components/Toast'
import { useTimeline } from '../timeline/useTimeline'
import { canPurgeTrash } from '../utils/roles'

interface Props {
  member: Member
  onChanged: () => void
}

export default function TrashPage({ member, onChanged }: Props) {
  const toast = useToast()
  const timeline = useTimeline(true, 0)
  const indexById = useMemo(
    () => new Map(timeline.items.map((item, index) => [item.id, index])),
    [timeline.items],
  )

  const [selecting, setSelecting] = useState(false)
  const [selection, setSelection] = useState<Set<string>>(new Set())
  const lastSelectedId = useRef<string | null>(null)
  const [pendingPurge, setPendingPurge] = useState<string[] | null>(null)
  const [viewingId, setViewingId] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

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
    if (allSelected) setSelection(new Set())
    else setSelection(new Set(timeline.items.map((item) => item.id)))
  }, [allSelected, timeline.items])

  const restoreMany = useCallback(
    async (ids: string[]) => {
      if (ids.length === 0 || busy) return
      setBusy(true)
      const succeeded: string[] = []
      const failed: string[] = []
      for (const id of ids) {
        try {
          await restoreFile(id)
          succeeded.push(id)
        } catch {
          failed.push(id)
        }
      }
      setBusy(false)
      if (succeeded.length > 0) {
        timeline.removeLocal(succeeded)
        setViewingId((current) =>
          current !== null && succeeded.includes(current) ? null : current,
        )
        exitSelection()
        toast.success(
          succeeded.length === 1 ? '已恢复' : `已恢复 ${succeeded.length} 项`,
        )
        onChanged()
      }
      if (failed.length > 0) {
        toast.error(`有 ${failed.length} 项没能恢复`, '请稍后再试')
      }
    },
    [busy, exitSelection, onChanged, timeline, toast],
  )

  const confirmPurge = useCallback(async () => {
    const ids = pendingPurge
    if (!ids || busy) return
    setBusy(true)
    const succeeded: string[] = []
    const failed: string[] = []
    let firstError: unknown = null
    for (const id of ids) {
      try {
        await purgeFile(id)
        succeeded.push(id)
      } catch (cause) {
        failed.push(id)
        firstError ??= cause
      }
    }
    setBusy(false)
    if (succeeded.length > 0) {
      timeline.removeLocal(succeeded)
      setViewingId((current) =>
        current !== null && succeeded.includes(current) ? null : current,
      )
    }
    if (failed.length === 0) {
      setPendingPurge(null)
      exitSelection()
      toast.success(
        succeeded.length === 1
          ? '已彻底删除'
          : `已彻底删除 ${succeeded.length} 项`,
      )
      onChanged()
      return
    }
    if (succeeded.length === 0) {
      throw firstError instanceof Error
        ? firstError
        : new Error('彻底删除没有成功，请稍后重试')
    }
    setPendingPurge(null)
    exitSelection()
    toast.info(
      `已彻底删除 ${succeeded.length} 项`,
      `有 ${failed.length} 项没能删除`,
    )
    onChanged()
  }, [busy, exitSelection, onChanged, pendingPurge, timeline, toast])

  const singlePurgeName =
    pendingPurge?.length === 1
      ? timeline.items.find((item) => item.id === pendingPurge[0])?.original_name
      : null

  return (
    <div className={selecting ? 'pb-24 lg:pb-16' : undefined}>
      <header className="mb-5 flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight text-ink">回收站</h1>
          <p className="mt-1 text-sm text-ink-muted">
            删除的照片和视频会在这里保留 30 天，到期后自动清理；只有管理员可以彻底删除。
          </p>
        </div>
        <div className="flex items-center gap-2">
          {selecting ? (
            <button type="button" className="btn btn-secondary" onClick={exitSelection}>
              完成
            </button>
          ) : (
            <button
              type="button"
              className="btn btn-secondary"
              onClick={() => setSelecting(true)}
              disabled={timeline.items.length === 0}
            >
              <CheckSquare aria-hidden="true" className="size-4" />
              多选
            </button>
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

      {timeline.loading ? (
        <div aria-busy="true">
          <p className="visually-hidden">正在加载回收站</p>
          <div className="columns-2 gap-2.5 sm:columns-3 lg:columns-4 xl:columns-5">
            {Array.from({ length: 8 }, (_, index) => (
              <div
                key={index}
                aria-hidden="true"
                className="mb-2.5 aspect-square break-inside-avoid animate-pulse rounded-xl bg-surface-2"
              />
            ))}
          </div>
        </div>
      ) : null}

      {!timeline.loading && !timeline.error && timeline.items.length === 0 ? (
        <EmptyState icon={PackageOpen} />
      ) : null}

      {!timeline.loading && timeline.items.length > 0 ? (
        <div className="columns-2 gap-2.5 sm:columns-3 lg:columns-4 xl:columns-5">
          {timeline.items.map((file) => (
            <MediaCard
              key={file.id}
              file={file}
              index={indexById.get(file.id) ?? 0}
              selecting={selecting}
              selected={selection.has(file.id)}
              onOpen={() => setViewingId(file.id)}
              onToggle={(event: MouseEvent) => toggleSelect(file.id, event.shiftKey)}
            />
          ))}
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
              className="btn btn-sm btn-primary"
              disabled={selection.size === 0 || busy}
              onClick={() => void restoreMany([...selection])}
            >
              <RotateCcw aria-hidden="true" className="size-3.5" />
              恢复
            </button>
            {canPurgeTrash(member.role) ? (
              <button
                type="button"
                className="btn btn-sm btn-danger"
                disabled={selection.size === 0 || busy}
                onClick={() => setPendingPurge([...selection])}
              >
                <Trash2 aria-hidden="true" className="size-3.5" />
                彻底删除
              </button>
            ) : null}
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
        mode="trash"
        onDelete={() => undefined}
        onRestore={(file) => void restoreMany([file.id])}
        onPurge={(file) => setPendingPurge([file.id])}
      />

      <ConfirmDialog
        open={pendingPurge !== null}
        title="彻底删除？"
        description={
          <p>
            {singlePurgeName
              ? `「${singlePurgeName}」会被永久删除，之后无法找回。`
              : `选中的 ${pendingPurge?.length ?? 0} 项会被永久删除，之后无法找回。`}
          </p>
        }
        confirmLabel="彻底删除"
        tone="danger"
        onConfirm={confirmPurge}
        onClose={() => setPendingPurge(null)}
      />
    </div>
  )
}
