/**
 * 浏览器端缩略图生成（#4）。
 *
 * 规格来自决策票：
 * - 两档 `320w` / `1280w`，**保持原比例**（裁切交给 CSS）；
 * - 优先 WebP，且**必须检查 `blob.type`**——Safari 会静默回退成 PNG；
 * - 用 `imageOrientation: 'from-image'` 把 EXIF 方向烘焙进像素。
 *
 * 已知未做（留给后续）：视频封面抽帧、以及把生成放进 Worker。
 * 放主线程的代价是解析大图时短暂卡顿，功能上不影响。
 */

export const THUMB_SIZES = { '320': 320, '1280': 1280 } as const

export type ThumbVariant = keyof typeof THUMB_SIZES
export type ThumbFormat = 'webp' | 'jpeg'

export interface Thumb {
  variant: ThumbVariant
  blob: Blob
  format: ThumbFormat
}

function canvasToBlob(
  canvas: HTMLCanvasElement,
  type: string,
  quality: number,
): Promise<Blob | null> {
  return new Promise((resolve) => canvas.toBlob(resolve, type, quality))
}

async function encode(canvas: HTMLCanvasElement): Promise<{ blob: Blob; format: ThumbFormat } | null> {
  const webp = await canvasToBlob(canvas, 'image/webp', 0.8)
  if (webp && webp.type === 'image/webp') {
    return { blob: webp, format: 'webp' }
  }
  // Safari 的 toBlob('image/webp') 会静默返回 PNG，所以这里必须看 `type` 而不是相信参数。
  const jpeg = await canvasToBlob(canvas, 'image/jpeg', 0.82)
  return jpeg ? { blob: jpeg, format: 'jpeg' } : null
}

/**
 * 生成两档缩略图。**失败一律返回空数组**——缩略图缺失永远不该阻断主上传（#4）。
 */
export async function makeThumbnails(file: File): Promise<Thumb[]> {
  if (!file.type.startsWith('image/')) return []

  const bitmap = await createImageBitmap(file, {
    imageOrientation: 'from-image',
  }).catch(() => null)
  if (!bitmap) return []

  const thumbs: Thumb[] = []
  try {
    for (const variant of Object.keys(THUMB_SIZES) as ThumbVariant[]) {
      const limit = THUMB_SIZES[variant]
      const scale = Math.min(1, limit / Math.max(bitmap.width, bitmap.height))
      const width = Math.max(1, Math.round(bitmap.width * scale))
      const height = Math.max(1, Math.round(bitmap.height * scale))

      const canvas = document.createElement('canvas')
      canvas.width = width
      canvas.height = height
      const context = canvas.getContext('2d')
      if (!context) continue
      context.drawImage(bitmap, 0, 0, width, height)

      const encoded = await encode(canvas)
      if (encoded) {
        thumbs.push({ variant, blob: encoded.blob, format: encoded.format })
      }
    }
  } finally {
    bitmap.close()
  }

  return thumbs
}
