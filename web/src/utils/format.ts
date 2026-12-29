/**
 * 展示层的格式化纯函数。
 *
 * 统一放在这里，保证时间线、详情、回收站、上传队列用的是同一套规则。
 */

const BYTE_UNITS = ['B', 'KB', 'MB', 'GB', 'TB'] as const

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  const index = Math.min(
    BYTE_UNITS.length - 1,
    Math.floor(Math.log(bytes) / Math.log(1024)),
  )
  const value = bytes / 1024 ** index
  const formatted =
    index === 0 ? String(value) : value.toFixed(1).replace(/\.0$/, '')
  return `${formatted} ${BYTE_UNITS[index]}`
}

/** `83_000` → `1:23`；`3_723_000` → `1:02:03`。 */
export function formatDuration(durationMs: number | null): string | null {
  if (durationMs === null || !Number.isFinite(durationMs) || durationMs <= 0) {
    return null
  }
  const totalSeconds = Math.round(durationMs / 1000)
  const seconds = totalSeconds % 60
  const minutes = Math.floor(totalSeconds / 60) % 60
  const hours = Math.floor(totalSeconds / 3600)

  const padded = (value: number) => String(value).padStart(2, '0')
  return hours > 0
    ? `${hours}:${padded(minutes)}:${padded(seconds)}`
    : `${minutes}:${padded(seconds)}`
}

/** 卡片上显示的日期，例如 `12 月 7 日`。 */
export function formatDay(timestamp: number): string {
  const date = new Date(timestamp)
  return `${date.getMonth() + 1} 月 ${date.getDate()} 日`
}

/** 详情里显示的完整日期时间，例如 `2026 年 12 月 7 日 14:05`。 */
export function formatDateTime(timestamp: number): string {
  const date = new Date(timestamp)
  const hours = String(date.getHours()).padStart(2, '0')
  const minutes = String(date.getMinutes()).padStart(2, '0')
  return `${date.getFullYear()} 年 ${date.getMonth() + 1} 月 ${date.getDate()} 日 ${hours}:${minutes}`
}

/** 上传队列里的相对时间，例如 `3 分钟前`；只用于辅助信息。 */
export function formatRelativeTime(timestamp: number, now = Date.now()): string {
  const diff = Math.max(0, now - timestamp)
  const minutes = Math.floor(diff / 60_000)
  if (minutes < 1) return '刚刚'
  if (minutes < 60) return `${minutes} 分钟前`
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return `${hours} 小时前`
  const days = Math.floor(hours / 24)
  if (days < 30) return `${days} 天前`
  return formatDay(timestamp)
}

const CONTENT_TYPE_LABELS: Record<string, string> = {
  'image/jpeg': 'JPEG 图片',
  'image/png': 'PNG 图片',
  'image/webp': 'WebP 图片',
  'image/gif': 'GIF 图片',
  'image/heic': 'HEIC 图片',
  'image/heif': 'HEIF 图片',
  'video/mp4': 'MP4 视频',
  'video/quicktime': 'MOV 视频',
  'video/webm': 'WebM 视频',
}

export function describeContentType(contentType: string): string {
  return CONTENT_TYPE_LABELS[contentType] ?? contentType
}

/** 回收站保留期与后端 `maintenance::RETENTION_MS` 一致：30 天（#11）。 */
export const TRASH_RETENTION_MS = 30 * 24 * 60 * 60 * 1000

/** 回收站条目的剩余保留时间，用于提示「还剩几天」。 */
export function trashRemainingDays(deletedAt: number, now = Date.now()): number {
  const remaining = deletedAt + TRASH_RETENTION_MS - now
  return Math.max(0, Math.ceil(remaining / (24 * 60 * 60 * 1000)))
}
