/**
 * 上传前在浏览器里提取展示元数据与缩略图（#4 / #8）。
 *
 * 所有结果都是「尽力而为」：视频解不了、图片解不了、EXIF 读不到都不该阻断上传。
 * 元数据只影响排版与排序，服务端复核（`HeadObject` + magic bytes）才是权威。
 */

import type { DisplayMeta } from '../api/types'
import { readExifTakenAt } from './exif'
import {
  COVER_TIMEOUT_MS,
  COVER_WIDTH,
  coverSeekSeconds,
  decodeImageFile,
  drawToCanvas,
  encodeCanvas,
  thumbsFromBitmap,
} from './thumbnails'
import type { Thumb } from './thumbnails'

export interface PreparedMedia {
  meta: DisplayMeta
  thumbs: Thumb[]
}

/** 与后端 `media::TAKEN_AT_FLOOR_MS` 一致：1990-01-01。 */
const TAKEN_AT_FLOOR_MS = 631_152_000_000
const TAKEN_AT_CEILING_SKEW_MS = 24 * 60 * 60 * 1000

export function isPlausibleTakenAt(
  value: number,
  now = Date.now(),
): boolean {
  return (
    Number.isFinite(value) &&
    value >= TAKEN_AT_FLOOR_MS &&
    value <= now + TAKEN_AT_CEILING_SKEW_MS
  )
}

/**
 * 浏览器拿不到视频拍摄时间；文件修改时间是最接近的线索。
 * 不可信也没关系：服务端会把它钳制到合法区间。
 */
function fallbackTakenAt(file: File): number | undefined {
  return isPlausibleTakenAt(file.lastModified) ? file.lastModified : undefined
}

function withTimeout<T>(promise: Promise<T>, timeoutMs: number): Promise<T> {
  return Promise.race([
    promise,
    new Promise<never>((_, reject) =>
      setTimeout(() => reject(new Error('超时')), timeoutMs),
    ),
  ])
}

function waitForMetadata(video: HTMLVideoElement): Promise<number> {
  return new Promise((resolve, reject) => {
    const onLoaded = () => {
      cleanup()
      resolve(video.duration)
    }
    const onError = () => {
      cleanup()
      reject(new Error('视频无法解码'))
    }
    const cleanup = () => {
      video.removeEventListener('loadedmetadata', onLoaded)
      video.removeEventListener('error', onError)
    }
    video.addEventListener('loadedmetadata', onLoaded)
    video.addEventListener('error', onError)
  })
}

/**
 * 等目标帧真正上屏。
 *
 * `requestVideoFrameCallback` 存在时优先用它：Safari 会在帧上屏**之前**触发
 * `seeked`，只监听 `seeked` 可能画到上一帧。
 */
function waitForFrame(video: HTMLVideoElement): Promise<void> {
  return new Promise((resolve, reject) => {
    let settled = false
    const finish = (callback: () => void) => {
      if (settled) return
      settled = true
      cleanup()
      callback()
    }
    const onSeeked = () => {
      // 没有 rVFC 时多等一拍，尽量让帧进画布。
      setTimeout(() => finish(resolve), 50)
    }
    const onError = () => finish(() => reject(new Error('视频无法解码')))
    const cleanup = () => {
      video.removeEventListener('seeked', onSeeked)
      video.removeEventListener('error', onError)
    }

    if (typeof video.requestVideoFrameCallback === 'function') {
      video.requestVideoFrameCallback(() => finish(resolve))
    }
    video.addEventListener('seeked', onSeeked)
    video.addEventListener('error', onError)
  })
}

export async function prepareImage(file: File): Promise<PreparedMedia> {
  const meta: DisplayMeta = {}
  const [exifTakenAt, bitmap] = await Promise.all([
    readExifTakenAt(file).catch(() => null),
    decodeImageFile(file),
  ])
  const takenAt = exifTakenAt ?? fallbackTakenAt(file)
  if (takenAt !== undefined) meta.taken_at = takenAt

  let thumbs: Thumb[] = []
  if (bitmap) {
    meta.width = bitmap.width
    meta.height = bitmap.height
    try {
      thumbs = await thumbsFromBitmap(bitmap)
    } catch {
      thumbs = []
    } finally {
      bitmap.close()
    }
  }
  return { meta, thumbs }
}

export async function prepareVideo(file: File): Promise<PreparedMedia> {
  const meta: DisplayMeta = {}
  const takenAt = fallbackTakenAt(file)
  if (takenAt !== undefined) meta.taken_at = takenAt
  if (typeof document === 'undefined') return { meta, thumbs: [] }

  const url = URL.createObjectURL(file)
  const video = document.createElement('video')
  video.src = url
  video.muted = true
  video.playsInline = true
  video.preload = 'metadata'

  try {
    let duration = 0
    try {
      duration = await withTimeout(waitForMetadata(video), COVER_TIMEOUT_MS)
    } catch {
      return { meta, thumbs: [] }
    }
    if (Number.isFinite(duration) && duration > 0) {
      meta.duration_ms = Math.round(duration * 1000)
    }
    if (video.videoWidth > 0) meta.width = video.videoWidth
    if (video.videoHeight > 0) meta.height = video.videoHeight

    try {
      video.currentTime = coverSeekSeconds(duration)
      await withTimeout(waitForFrame(video), COVER_TIMEOUT_MS)
      if (video.videoWidth === 0 || video.videoHeight === 0) {
        return { meta, thumbs: [] }
      }
      const canvas = drawToCanvas(
        video,
        video.videoWidth,
        video.videoHeight,
        COVER_WIDTH,
      )
      if (!canvas) return { meta, thumbs: [] }
      const encoded = await encodeCanvas(canvas)
      if (!encoded) return { meta, thumbs: [] }
      return {
        meta,
        thumbs: [
          { variant: 'cover', blob: encoded.blob, format: encoded.format },
        ],
      }
    } catch {
      return { meta, thumbs: [] }
    }
  } finally {
    video.removeAttribute('src')
    video.load()
    URL.revokeObjectURL(url)
  }
}

/** 根据内容类型准备元数据与缩略图；任何异常都退化为空结果。 */
export async function prepareMedia(
  file: File,
  contentType: string,
): Promise<PreparedMedia> {
  try {
    if (contentType.startsWith('image/')) return await prepareImage(file)
    if (contentType.startsWith('video/')) return await prepareVideo(file)
  } catch {
    // 尽力而为：缩略图/元数据失败不阻断主上传。
  }
  return { meta: {}, thumbs: [] }
}
