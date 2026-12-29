import { describe, expect, it } from 'vitest'
import {
  describeContentType,
  formatBytes,
  formatDateTime,
  formatDuration,
  formatRelativeTime,
  trashRemainingDays,
} from './format'

describe('formatBytes', () => {
  it('按 1024 进制换算，去掉整数后多余的 .0', () => {
    expect(formatBytes(0)).toBe('0 B')
    expect(formatBytes(1023)).toBe('1023 B')
    expect(formatBytes(1024)).toBe('1 KB')
    expect(formatBytes(5 * 1024 * 1024)).toBe('5 MB')
    expect(formatBytes(1.5 * 1024 ** 3)).toBe('1.5 GB')
    expect(formatBytes(100 * 1024 * 1024)).toBe('100 MB')
  })

  it('非法值退化为 0 B', () => {
    expect(formatBytes(-1)).toBe('0 B')
    expect(formatBytes(Number.NaN)).toBe('0 B')
  })
})

describe('formatDateTime', () => {
  it('输出中文年月日与补零时间', () => {
    expect(formatDateTime(new Date(2026, 11, 7, 14, 5, 0).getTime())).toBe(
      '2026 年 12 月 7 日 14:05',
    )
    expect(formatDateTime(new Date(2026, 0, 2, 9, 3, 0).getTime())).toBe(
      '2026 年 1 月 2 日 09:03',
    )
  })
})

describe('formatDuration', () => {
  it('与时间线分组测试保持同一行为', () => {
    expect(formatDuration(83_000)).toBe('1:23')
    expect(formatDuration(null)).toBeNull()
  })
})

describe('formatRelativeTime', () => {
  const now = new Date(2026, 11, 7, 12, 0, 0).getTime()

  it('按分钟 / 小时 / 天展示相对时间', () => {
    expect(formatRelativeTime(now - 20_000, now)).toBe('刚刚')
    expect(formatRelativeTime(now - 3 * 60_000, now)).toBe('3 分钟前')
    expect(formatRelativeTime(now - 2 * 3600_000, now)).toBe('2 小时前')
    expect(formatRelativeTime(now - 3 * 86400_000, now)).toBe('3 天前')
  })

  it('超过 30 天退回月日', () => {
    expect(formatRelativeTime(new Date(2026, 9, 1, 12, 0, 0).getTime(), now)).toBe(
      '10 月 1 日',
    )
  })
})

describe('describeContentType', () => {
  it('已知媒体类型给出中文描述', () => {
    expect(describeContentType('image/jpeg')).toBe('JPEG 图片')
    expect(describeContentType('video/mp4')).toBe('MP4 视频')
  })

  it('未知类型原样返回', () => {
    expect(describeContentType('application/octet-stream')).toBe(
      'application/octet-stream',
    )
  })
})

describe('trashRemainingDays', () => {
  const now = new Date(2026, 11, 7, 12, 0, 0).getTime()
  const day = 24 * 60 * 60 * 1000

  it('刚删除时剩余 30 天', () => {
    expect(trashRemainingDays(now, now)).toBe(30)
  })

  it('不足一天向上取整，过期后为 0', () => {
    expect(trashRemainingDays(now - 29.5 * day, now)).toBe(1)
    expect(trashRemainingDays(now - 30 * day, now)).toBe(0)
    expect(trashRemainingDays(now - 40 * day, now)).toBe(0)
  })
})
