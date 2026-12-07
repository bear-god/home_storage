/**
 * 时间线的纯逻辑：按月分组、时长格式化。
 *
 * 分组依据是**拍摄时间优先、取不到用上传时间**——与服务端的排序键一致（#8），
 * 否则会出现「排在前面却落在上个月的分组里」。
 */

import type { FileItem } from '../api/types'

export interface MonthGroup {
  /** `2026-12` */
  key: string
  /** `2026 年 12 月` */
  label: string
  items: FileItem[]
}

export function sortTimestamp(item: FileItem): number {
  return item.taken_at ?? item.created_at
}

function monthKey(timestamp: number): string {
  const date = new Date(timestamp)
  const month = String(date.getMonth() + 1).padStart(2, '0')
  return `${date.getFullYear()}-${month}`
}

export function monthLabel(key: string): string {
  const [year, month] = key.split('-')
  return `${year} 年 ${Number(month)} 月`
}

/**
 * 按自然月分组。输入必须已经按时间倒序（服务端保证），
 * 分组只是切段，不会重排。
 */
export function groupByMonth(items: FileItem[]): MonthGroup[] {
  const buckets = new Map<string, FileItem[]>()
  for (const item of items) {
    const key = monthKey(sortTimestamp(item))
    const bucket = buckets.get(key)
    if (bucket) {
      bucket.push(item)
    } else {
      buckets.set(key, [item])
    }
  }
  return [...buckets.entries()].map(([key, groupItems]) => ({
    key,
    label: monthLabel(key),
    items: groupItems,
  }))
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
