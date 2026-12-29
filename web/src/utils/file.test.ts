import { describe, expect, it } from 'vitest'
import type { FileItem } from '../api/types'
import {
  cardPreviewUrl,
  detailImageUrl,
  formatDimensions,
  isPhoto,
  isVideo,
} from './file'

function item(overrides: Partial<FileItem> = {}): FileItem {
  return {
    id: 'f1',
    original_name: 'a.jpg',
    content_type: 'image/jpeg',
    size_bytes: 10,
    width: 4,
    height: 3,
    duration_ms: null,
    taken_at: null,
    created_at: 1,
    deleted_at: null,
    uploaded_by: { id: 'm1', username: 'mom' },
    url: 'full.jpg',
    thumb_url: 'thumb.jpg',
    thumb_1280_url: 'thumb1280.jpg',
    cover_url: null,
    expires_at: null,
    ...overrides,
  }
}

describe('cardPreviewUrl', () => {
  it('图片按 320 → 1280 → 原图逐级回退', () => {
    expect(cardPreviewUrl(item())).toBe('thumb.jpg')
    expect(cardPreviewUrl(item({ thumb_url: null }))).toBe('thumb1280.jpg')
    expect(
      cardPreviewUrl(item({ thumb_url: null, thumb_1280_url: null })),
    ).toBe('full.jpg')
    expect(
      cardPreviewUrl(
        item({ thumb_url: null, thumb_1280_url: null, url: null }),
      ),
    ).toBeNull()
  })

  it('视频只使用封面，不用原图当卡片预览', () => {
    const video = item({
      content_type: 'video/mp4',
      cover_url: 'cover.jpg',
      thumb_url: 'thumb.jpg',
    })
    expect(cardPreviewUrl(video)).toBe('cover.jpg')
    expect(cardPreviewUrl({ ...video, cover_url: null })).toBeNull()
  })
})

describe('detailImageUrl', () => {
  it('优先 1280 缩略图，其次原图', () => {
    expect(detailImageUrl(item())).toBe('thumb1280.jpg')
    expect(detailImageUrl(item({ thumb_1280_url: null }))).toBe('full.jpg')
    expect(detailImageUrl(item({ thumb_1280_url: null, url: null }))).toBeNull()
  })
})

describe('类型判断与尺寸格式化', () => {
  it('区分照片与视频', () => {
    expect(isPhoto(item())).toBe(true)
    expect(isVideo(item())).toBe(false)
    expect(isVideo(item({ content_type: 'video/mp4' }))).toBe(true)
  })

  it('尺寸缺一项时返回 null', () => {
    expect(formatDimensions(1920, 1080)).toBe('1920 × 1080')
    expect(formatDimensions(1920, null)).toBeNull()
    expect(formatDimensions(0, 1080)).toBeNull()
  })
})
