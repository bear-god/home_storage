import { describe, expect, it } from 'vitest'
import {
  MAX_BYTES,
  SINGLE_PATH_LIMIT,
  aggregateProgress,
  choosePath,
  guessContentType,
  isAllowedSize,
  isAllowedType,
} from './plan'

describe('choosePath', () => {
  it('在阈值上切分两条路径', () => {
    expect(choosePath(1)).toBe('single')
    expect(choosePath(SINGLE_PATH_LIMIT)).toBe('single')
    expect(choosePath(SINGLE_PATH_LIMIT + 1)).toBe('multipart')
  })
})

describe('isAllowedSize', () => {
  it('拒绝零、负数与超限', () => {
    expect(isAllowedSize(0)).toBe(false)
    expect(isAllowedSize(-1)).toBe(false)
    expect(isAllowedSize(1)).toBe(true)
    expect(isAllowedSize(MAX_BYTES)).toBe(true)
    expect(isAllowedSize(MAX_BYTES + 1)).toBe(false)
  })

  it('拒绝 NaN', () => {
    expect(isAllowedSize(Number.NaN)).toBe(false)
  })
})

describe('isAllowedType', () => {
  it('只放行照片与视频', () => {
    expect(isAllowedType('image/jpeg')).toBe(true)
    expect(isAllowedType('video/mp4')).toBe(true)
    expect(isAllowedType('text/html')).toBe(false)
    expect(isAllowedType('image/svg+xml')).toBe(false)
    expect(isAllowedType('application/pdf')).toBe(false)
  })
})

describe('aggregateProgress', () => {
  it('按字节加权，而不是对百分比取平均', () => {
    const result = aggregateProgress([
      { loaded: 100, total: 100 },
      { loaded: 0, total: 900 },
    ])
    expect(result.loaded).toBe(100)
    expect(result.total).toBe(1000)
    expect(result.ratio).toBeCloseTo(0.1)
  })

  it('总量为零时不产生 NaN', () => {
    expect(aggregateProgress([]).ratio).toBe(0)
    expect(aggregateProgress([{ loaded: 0, total: 0 }]).ratio).toBe(0)
  })

  it('比例被夹在 0 到 1 之间', () => {
    expect(aggregateProgress([{ loaded: 200, total: 100 }]).ratio).toBe(1)
    expect(aggregateProgress([{ loaded: -5, total: 100 }]).ratio).toBe(0)
  })
})

describe('guessContentType', () => {
  it('优先用浏览器给的类型', () => {
    expect(guessContentType('a.jpg', 'image/png')).toBe('image/png')
  })

  it('没有类型时按扩展名兜底', () => {
    expect(guessContentType('IMG_0001.HEIC', '')).toBe('image/heic')
    expect(guessContentType('clip.MOV', '')).toBe('video/quicktime')
  })

  it('猜不出来返回空串，交给后端拒绝', () => {
    expect(guessContentType('archive.zip', '')).toBe('')
    expect(guessContentType('noextension', '')).toBe('')
  })

  it('归一化大小写、空白与 image/jpg 别名', () => {
    expect(guessContentType('a.jpg', ' IMAGE/JPG ')).toBe('image/jpeg')
    expect(guessContentType('a.png', 'Image/PNG')).toBe('image/png')
  })
})
