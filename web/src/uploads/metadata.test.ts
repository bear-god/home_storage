import { describe, expect, it } from 'vitest'
import { isPlausibleTakenAt, prepareMedia } from './metadata'

describe('isPlausibleTakenAt', () => {
  const now = 1_700_000_000_000
  const day = 24 * 60 * 60 * 1000

  it('接受 1990 年之后、且不超过明天的时间', () => {
    expect(isPlausibleTakenAt(Date.UTC(1990, 0, 1), now)).toBe(true)
    expect(isPlausibleTakenAt(now - 10 * day, now)).toBe(true)
    expect(isPlausibleTakenAt(now + day, now)).toBe(true)
  })

  it('拒绝 1990 年之前、未来超过一天与非法值', () => {
    expect(isPlausibleTakenAt(new Date(1989, 11, 31).getTime(), now)).toBe(false)
    expect(isPlausibleTakenAt(now + day + 1, now)).toBe(false)
    expect(isPlausibleTakenAt(Number.NaN, now)).toBe(false)
    expect(isPlausibleTakenAt(0, now)).toBe(false)
  })
})

describe('prepareMedia', () => {
  it('非媒体类型返回空结果，不抛出', async () => {
    const file = {
      name: 'notes.txt',
      type: 'text/plain',
      size: 10,
      lastModified: 1,
    } as unknown as File
    await expect(prepareMedia(file, 'text/plain')).resolves.toEqual({
      meta: {},
      thumbs: [],
    })
  })
})
