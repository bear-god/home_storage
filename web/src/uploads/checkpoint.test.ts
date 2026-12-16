import { describe, expect, it } from 'vitest'
import { fingerprintOf, isResumable, matches } from './checkpoint'
import type { Checkpoint } from './checkpoint'

const checkpoint: Checkpoint = {
  uploadId: 'abc',
  serverUploadId: '01JB0000000000000000000001',
  objectKey: 'originals/2026/12/01JB0000000000000000000001',
  bucket: 'media-home-storage',
  region: 'cn-chengdu',
  name: 'VID_0001.mp4',
  size: 1234,
  lastModified: 1_700_000_000_000,
  partSize: 8 * 1024 * 1024,
  doneParts: [{ number: 1, etag: '"e1"' }],
  savedAt: 1_700_000_100_000,
}

describe('fingerprintOf', () => {
  it('同名不同大小会得到不同指纹', () => {
    expect(
      fingerprintOf({ name: 'a.jpg', size: 1, lastModified: 0 }),
    ).not.toBe(fingerprintOf({ name: 'a.jpg', size: 2, lastModified: 0 }))
  })

  it('再次选择同一文件时指纹一致', () => {
    const file = { name: 'a.jpg', size: 1, lastModified: 5 }
    expect(fingerprintOf(file)).toBe(fingerprintOf({ ...file }))
  })

  it('文件名里的分隔符不会造成误合并', () => {
    // 用 \u0000 做分隔符，是为了让 "a\u0000b" 这种名字无法伪造指纹。
    expect(fingerprintOf({ name: 'a\u0000b', size: 1, lastModified: 0 })).not.toBe(
      fingerprintOf({ name: 'a', size: 1, lastModified: 0 }),
    )
  })
})

describe('matches', () => {
  it('三元组完全一致才算同一个文件', () => {
    expect(matches(checkpoint, { ...checkpoint })).toBe(true)
  })

  it('任一项不同都不能续传', () => {
    expect(matches(checkpoint, { ...checkpoint, name: 'other.mp4' })).toBe(false)
    expect(matches(checkpoint, { ...checkpoint, size: 1235 })).toBe(false)
    expect(matches(checkpoint, { ...checkpoint, lastModified: 1 })).toBe(false)
  })
})

describe('isResumable', () => {
  it('没有后端票据信息的 checkpoint 不能续传', () => {
    expect(isResumable(checkpoint)).toBe(true)
    expect(isResumable({ ...checkpoint, serverUploadId: '' })).toBe(false)
    expect(isResumable({ ...checkpoint, objectKey: '' })).toBe(false)
    expect(isResumable({ ...checkpoint, bucket: '' })).toBe(false)
    expect(isResumable({ ...checkpoint, region: '' })).toBe(false)
  })
})
