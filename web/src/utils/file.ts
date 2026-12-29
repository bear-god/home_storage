import type { FileItem } from '../api/types'
import { describeContentType } from './format'

export function isVideo(item: Pick<FileItem, 'content_type'>): boolean {
  return item.content_type.startsWith('video/')
}

export function isPhoto(item: Pick<FileItem, 'content_type'>): boolean {
  return item.content_type.startsWith('image/')
}

/**
 * 时间线卡片用的预览地址：视频用封面，图片优先 320 缩略图，
 * 缺失时逐级退化，最后才回退到原图。
 */
export function cardPreviewUrl(
  file: Pick<FileItem, 'content_type' | 'thumb_url' | 'thumb_1280_url' | 'cover_url' | 'url'>,
): string | null {
  if (isVideo(file)) {
    return file.cover_url ?? null
  }
  return file.thumb_url ?? file.thumb_1280_url ?? file.url ?? null
}

/** 详情查看器里显示的大图地址：优先 1280 缩略图，再退回原图。 */
export function detailImageUrl(
  file: Pick<FileItem, 'content_type' | 'thumb_1280_url' | 'url'>,
): string | null {
  return file.thumb_1280_url ?? file.url ?? null
}

export function fileKindLabel(contentType: string): string {
  return describeContentType(contentType)
}

/** 把宽高拼成 `1920 × 1080`；缺一个就返回 null。 */
export function formatDimensions(
  width: number | null,
  height: number | null,
): string | null {
  if (!width || !height) return null
  return `${width} × ${height}`
}
