import type { MouseEvent } from 'react'
import { Check, Play, Trash2 } from 'lucide-react'
import type { FileItem } from '../api/types'
import { formatDuration, trashRemainingDays } from '../utils/format'
import { isVideo } from '../utils/file'
import { cn } from '../utils/cn'
import { FilePreview } from './FilePreview'

interface MediaCardProps {
  file: FileItem
  index: number
  selecting: boolean
  selected: boolean
  onOpen: () => void
  onToggle: (event: MouseEvent) => void
}

export function MediaCard({
  file,
  index,
  selecting,
  selected,
  onOpen,
  onToggle,
}: MediaCardProps) {
  const video = isVideo(file)
  const duration = formatDuration(file.duration_ms)

  function handleClick(event: MouseEvent<HTMLButtonElement>) {
    if (selecting) {
      onToggle(event)
    } else {
      onOpen()
    }
  }

  const deletedBadge =
    file.deleted_at !== null ? trashRemainingDays(file.deleted_at) : null

  return (
    <button
      type="button"
      onClick={handleClick}
      aria-pressed={selecting ? selected : undefined}
      aria-label={
        selecting
          ? `${selected ? '取消选择' : '选择'} ${file.original_name}`
          : `查看 ${file.original_name}`
      }
      className={cn(
        'group relative mb-2.5 block w-full break-inside-avoid overflow-hidden rounded-xl border bg-surface-2 text-left transition duration-150',
        selected
          ? 'border-accent ring-2 ring-accent'
          : 'border-line hover:border-line-strong',
      )}
    >
      <span className="block overflow-hidden">
        <span className="block transition-transform duration-200 group-hover:scale-[1.015] motion-reduce:transition-none motion-reduce:group-hover:scale-100">
          <FilePreview file={file} priority={index < 6} />
        </span>
      </span>

      {video ? (
        <>
          <span
            aria-hidden="true"
            className="pointer-events-none absolute inset-0 flex items-center justify-center"
          >
            <span className="flex size-10 items-center justify-center rounded-full bg-black/55 text-white shadow-sm backdrop-blur-sm">
              <Play className="size-4 translate-x-0.5 fill-current" />
            </span>
          </span>
          <span className="pointer-events-none absolute bottom-1.5 right-1.5 rounded-md bg-black/70 px-1.5 py-0.5 text-[11px] font-medium leading-4 text-white">
            {duration ?? '视频'}
          </span>
        </>
      ) : null}

      {file.deleted_at !== null ? (
        <span className="pointer-events-none absolute left-1.5 top-1.5 inline-flex items-center gap-1 rounded-md bg-black/65 px-1.5 py-0.5 text-[10px] font-medium leading-4 text-white">
          <Trash2 aria-hidden="true" className="size-3" />
          {deletedBadge !== null ? `剩余 ${deletedBadge} 天` : '回收站'}
        </span>
      ) : null}

      {selecting ? (
        <span
          aria-hidden="true"
          className={cn(
            'pointer-events-none absolute right-1.5 top-1.5 flex size-6 items-center justify-center rounded-full border-2 transition',
            selected
              ? 'border-accent bg-accent text-accent-fg'
              : 'border-white bg-black/25 text-transparent',
          )}
        >
          <Check className="size-3.5" strokeWidth={3} />
        </span>
      ) : null}
    </button>
  )
}
