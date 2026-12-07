import { describe, expect, it } from 'vitest'
import type { FileItem } from '../api/types'
import { formatDay, formatDuration, groupByMonth, monthLabel, sortTimestamp } from './group'

function item(id: string, takenAt: number | null, createdAt: number): FileItem {
  return {
    id,
    original_name: `${id}.jpg`,
    content_type: 'image/jpeg',
    size_bytes: 1,
    width: 4,
    height: 3,
    duration_ms: null,
    taken_at: takenAt,
    created_at: createdAt,
    deleted_at: null,
    uploaded_by: { id: 'm1', username: 'mom' },
    url: null,
    thumb_url: null,
    thumb_1280_url: null,
    cover_url: null,
    expires_at: null,
  }
}

// 用本地时区构造时间，避免测试受时区影响。
const december = (day: number) => new Date(2026, 11, day, 12, 0, 0).getTime()
const november = (day: number) => new Date(2026, 10, day, 12, 0, 0).getTime()

describe('sortTimestamp', () => {
  it('拍摄时间优先', () => {
    expect(sortTimestamp(item('a', 100, 999))).toBe(100)
  })

  it('取不到拍摄时间时退回上传时间', () => {
    expect(sortTimestamp(item('a', null, 999))).toBe(999)
  })
})

describe('groupByMonth', () => {
  it('按自然月切段并保持原有顺序', () => {
    const groups = groupByMonth([
      item('dec-2', december(2), december(2)),
      item('dec-1', december(1), december(1)),
      item('nov-1', november(1), november(1)),
    ])

    expect(groups.map((group) => group.key)).toEqual(['2026-12', '2026-11'])
    expect(groups[0].items.map((entry) => entry.id)).toEqual(['dec-2', 'dec-1'])
    expect(groups[1].items.map((entry) => entry.id)).toEqual(['nov-1'])
  })

  it('按拍摄时间归组，而不是上传时间', () => {
    // 12 月上传，但拍摄于 11 月
    const groups = groupByMonth([item('shot-in-nov', november(20), december(5))])
    expect(groups[0].key).toBe('2026-11')
  })

  it('空列表返回空分组', () => {
    expect(groupByMonth([])).toEqual([])
  })

  it('标签是中文年月', () => {
    expect(monthLabel('2026-12')).toBe('2026 年 12 月')
    expect(groupByMonth([item('a', december(1), december(1))])[0].label).toBe(
      '2026 年 12 月',
    )
  })
})

describe('formatDuration', () => {
  it('一分钟以内', () => {
    expect(formatDuration(7_000)).toBe('0:07')
    expect(formatDuration(59_400)).toBe('0:59')
  })

  it('分秒', () => {
    expect(formatDuration(83_000)).toBe('1:23')
  })

  it('超过一小时', () => {
    expect(formatDuration(3_723_000)).toBe('1:02:03')
  })

  it('缺失或非法返回 null，让界面用占位', () => {
    expect(formatDuration(null)).toBeNull()
    expect(formatDuration(0)).toBeNull()
    expect(formatDuration(-1)).toBeNull()
    expect(formatDuration(Number.NaN)).toBeNull()
  })
})

describe('formatDay', () => {
  it('显示月日', () => {
    expect(formatDay(december(7))).toBe('12 月 7 日')
  })
})
