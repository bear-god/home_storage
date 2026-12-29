import { describe, expect, it } from 'vitest'
import { MAX_BYTES } from './plan'
import {
  UPLOAD_STATE_LABELS,
  canPause,
  canResume,
  canRetry,
  isActiveState,
  isFinishedState,
  isPendingState,
  validateFiles,
} from './queueModel'
import type { UploadItemState } from './queueModel'

function fakeFile(name: string, type: string, size: number): File {
  return { name, type, size, lastModified: 0 } as unknown as File
}

describe('validateFiles', () => {
  it('放行合法照片与视频，并按扩展名补齐空 MIME', () => {
    const result = validateFiles([
      fakeFile('a.jpg', 'image/jpeg', 1024),
      fakeFile('IMG_0001.HEIC', '', 2048),
      fakeFile('clip.MOV', '', 4096),
      fakeFile('odd.jpg', 'image/jpg', 100),
    ])
    expect(result.rejected).toEqual([])
    expect(result.accepted.map((item) => item.contentType)).toEqual([
      'image/jpeg',
      'image/heic',
      'video/quicktime',
      'image/jpeg',
    ])
  })

  it('拒绝不支持的类型并说明原因', () => {
    const result = validateFiles([
      fakeFile('notes.txt', 'text/plain', 10),
      fakeFile('archive.zip', '', 10),
    ])
    expect(result.accepted).toEqual([])
    expect(result.rejected).toHaveLength(2)
    expect(result.rejected[0].reason).toContain('目前只支持照片和视频')
    expect(result.rejected[1].reason).toContain('目前只支持照片和视频')
  })

  it('拒绝空文件与超过上限的文件', () => {
    const result = validateFiles([
      fakeFile('empty.jpg', 'image/jpeg', 0),
      fakeFile('huge.mp4', 'video/mp4', MAX_BYTES + 1),
      fakeFile('ok.png', 'image/png', 1),
    ])
    expect(result.accepted.map((item) => item.file.name)).toEqual(['ok.png'])
    expect(result.rejected[0].reason).toBe('这个文件是空的')
    expect(result.rejected[1].reason).toContain('10 GB')
  })

  it('混合列表分别归入 accepted / rejected', () => {
    const result = validateFiles([
      fakeFile('ok.jpg', 'image/jpeg', 100),
      fakeFile('bad.txt', 'text/plain', 100),
    ])
    expect(result.accepted).toHaveLength(1)
    expect(result.rejected).toHaveLength(1)
  })
})

describe('状态判定', () => {
  const states: UploadItemState[] = [
    'queued',
    'preparing',
    'uploading',
    'verifying',
    'paused',
    'done',
    'failed',
  ]

  it('每个状态都有中文标签', () => {
    for (const state of states) {
      expect(UPLOAD_STATE_LABELS[state]).toBeTruthy()
    }
  })

  it('区分活跃、待处理（含暂停）与结束', () => {
    expect(isActiveState('uploading')).toBe(true)
    expect(isActiveState('paused')).toBe(false)
    expect(isPendingState('paused')).toBe(true)
    expect(isPendingState('failed')).toBe(false)
    expect(isFinishedState('done')).toBe(true)
    expect(isFinishedState('failed')).toBe(true)
    expect(isFinishedState('queued')).toBe(false)
  })

  it('可执行操作与状态匹配', () => {
    expect(canPause('uploading')).toBe(true)
    expect(canPause('done')).toBe(false)
    expect(canResume('paused')).toBe(true)
    expect(canRetry('failed')).toBe(true)
    expect(canRetry('paused')).toBe(false)
  })
})
