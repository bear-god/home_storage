import { describe, expect, it } from 'vitest'
import { COVER_WIDTH, THUMB_SIZES, coverSeekSeconds } from './thumbnails'

describe('coverSeekSeconds', () => {
  it('长视频取第 1 秒', () => {
    expect(coverSeekSeconds(60)).toBe(1)
    expect(coverSeekSeconds(3600)).toBe(1)
  })

  it('短视频按十分之一取，避开片头黑帧', () => {
    expect(coverSeekSeconds(5)).toBeCloseTo(0.5)
    expect(coverSeekSeconds(10)).toBe(1)
  })

  it('时长不可用时返回 0，交给超时兜底', () => {
    expect(coverSeekSeconds(0)).toBe(0)
    expect(coverSeekSeconds(-1)).toBe(0)
    expect(coverSeekSeconds(Number.NaN)).toBe(0)
    expect(coverSeekSeconds(Number.POSITIVE_INFINITY)).toBe(0)
  })
})

describe('尺寸常量', () => {
  it('与决策票一致：两档缩略图 + 独立封面档', () => {
    expect(THUMB_SIZES['320']).toBe(320)
    expect(THUMB_SIZES['1280']).toBe(1280)
    expect(COVER_WIDTH).toBeGreaterThan(THUMB_SIZES['320'])
  })
})
