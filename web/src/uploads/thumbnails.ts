/**
 * 浏览器端图片缩略图（#4）。
 *
 * 规格来自决策票：
 * - 图片两档 `320w` / `1280w`，**保持原比例**（裁切交给 CSS）；
 * - 优先 WebP，且**必须检查 `blob.type`**——Safari 会静默回退成 PNG；
 * - 用 `imageOrientation: 'from-image'` 把 EXIF 方向烘焙进像素；
 * - 视频封面在 `metadata.ts` 里抽帧，共用这里的编码能力。
 *
 * 失败一律返回 `null` / 空数组：缩略图缺失永远不该阻断主上传（#4）。
 *
 * 已知未做：把生成放进 Worker。放主线程的代价是解析大图时短暂卡顿。
 */

import type { ThumbFormat } from '../api/types'

export const THUMB_SIZES = { '320': 320, '1280': 1280 } as const
/** 视频封面宽度。 */
export const COVER_WIDTH = 640
/** 视频抽帧的总预算。超时即放弃，用一个占位卡。 */
export const COVER_TIMEOUT_MS = 5_000

export type ImageVariant = keyof typeof THUMB_SIZES
export type ThumbVariant = ImageVariant | 'cover'
export type { ThumbFormat }

export interface Thumb {
  variant: ThumbVariant
  blob: Blob
  format: ThumbFormat
}

export function canvasToBlob(
  canvas: HTMLCanvasElement,
  type: string,
  quality: number,
): Promise<Blob | null> {
  return new Promise((resolve) => canvas.toBlob(resolve, type, quality))
}

/** 优先 WebP，按 `blob.type` 判断是否真的拿到了 WebP，否则回退 JPEG。 */
export async function encodeCanvas(
  canvas: HTMLCanvasElement,
): Promise<{ blob: Blob; format: ThumbFormat } | null> {
  const webp = await canvasToBlob(canvas, 'image/webp', 0.8)
  if (webp && webp.type === 'image/webp') {
    return { blob: webp, format: 'webp' }
  }
  // Safari 的 toBlob('image/webp') 会静默返回 PNG，所以这里必须看 `type` 而不是相信参数。
  const jpeg = await canvasToBlob(canvas, 'image/jpeg', 0.82)
  return jpeg ? { blob: jpeg, format: 'jpeg' } : null
}

export function drawToCanvas(
  source: CanvasImageSource,
  width: number,
  height: number,
  limit: number,
): HTMLCanvasElement | null {
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) {
    return null
  }
  const scale = Math.min(1, limit / Math.max(width, height))
  const canvas = document.createElement('canvas')
  canvas.width = Math.max(1, Math.round(width * scale))
  canvas.height = Math.max(1, Math.round(height * scale))
  const context = canvas.getContext('2d')
  if (!context) return null
  context.drawImage(source, 0, 0, canvas.width, canvas.height)
  return canvas
}

/** 把已解码的图片按两档尺寸编码成缩略图。 */
export async function thumbsFromBitmap(bitmap: ImageBitmap): Promise<Thumb[]> {
  const thumbs: Thumb[] = []
  for (const variant of Object.keys(THUMB_SIZES) as ImageVariant[]) {
    const canvas = drawToCanvas(
      bitmap,
      bitmap.width,
      bitmap.height,
      THUMB_SIZES[variant],
    )
    if (!canvas) continue
    const encoded = await encodeCanvas(canvas)
    if (encoded) {
      thumbs.push({ variant, blob: encoded.blob, format: encoded.format })
    }
  }
  return thumbs
}

export async function decodeImageFile(file: Blob): Promise<ImageBitmap | null> {
  try {
    return await createImageBitmap(file, { imageOrientation: 'from-image' })
  } catch {
    return null
  }
}

/**
 * 抽帧位置：`min(1s, duration × 0.1)`。
 *
 * 取 1/10 而不是固定 1 秒，是为了短视频也能避开片头黑帧。
 */
export function coverSeekSeconds(duration: number): number {
  if (!Number.isFinite(duration) || duration <= 0) return 0
  return Math.min(1, duration * 0.1)
}
