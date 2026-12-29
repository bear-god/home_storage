import { useEffect, useState } from 'react'
import { FileImage, FileVideo } from 'lucide-react'
import type { FileItem } from '../api/types'
import { cardPreviewUrl, isVideo } from '../utils/file'

interface FilePreviewProps {
  file: FileItem
  /** 首屏前几张图用 eager + high，避免 LCP 被懒加载拖慢。 */
  priority?: boolean
}

export function FilePreview({ file, priority = false }: FilePreviewProps) {
  const url = cardPreviewUrl(file)
  const [failed, setFailed] = useState(false)

  useEffect(() => {
    setFailed(false)
  }, [url])

  if (!url || failed) {
    const video = isVideo(file)
    const Icon = video ? FileVideo : FileImage
    return (
      <span className="flex aspect-[4/3] w-full flex-col items-center justify-center gap-2 bg-surface-2 p-3 text-center text-ink-subtle">
        <Icon aria-hidden="true" className="size-7" />
        <span className="line-clamp-2 max-w-full break-all text-[11px] leading-4">
          {file.original_name}
        </span>
      </span>
    )
  }

  return (
    <img
      src={url}
      alt={file.original_name}
      loading={priority ? 'eager' : 'lazy'}
      fetchPriority={priority ? 'high' : undefined}
      width={file.width ?? undefined}
      height={file.height ?? undefined}
      onError={() => setFailed(true)}
      draggable={false}
      className="block h-auto w-full"
    />
  )
}
