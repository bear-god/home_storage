/**
 * 浏览器端缩略图与视频封面（#4）。
 *
 * 规格来自决策票：
 * - 图片两档 `320w` / `1280w`，**保持原比例**（裁切交给 CSS）；
 * - 优先 WebP，且**必须检查 `blob.type`**——Safari 会静默回退成 PNG；
 * - 用 `imageOrientation: 'from-image'` 把 EXIF 方向烘焙进像素；
 * - 视频只抽一帧作封面：`currentTime = min(1s, duration × 0.1)`，
 *   且**必须有超时**——不可解码的视频只会触发 `error`，`seeked` 永不发生。
 *
 * 失败一律返回 `null` / 空数组：缩略图缺失永远不该阻断主上传（#4）。
 *
 * 已知未做：把生成放进 Worker。放主线程的代价是解析大图时短暂卡顿。
 */

export const THUMB_SIZES = { '320': 320, '1280': 1280 } as const
/** 封面单独一档，不参与图片的两档逻辑。 */
export const COVER_WIDTH = 640
/** 视频抽帧的总预算。超时即放弃，用一个占位卡。 */
export const COVER_TIMEOUT_MS = 5_000

export type ImageVariant = keyof typeof THUMB_SIZES
export type ThumbVariant = ImageVariant | 'cover'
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

async function encode(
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

function drawToCanvas(
  source: CanvasImageSource,
  width: number,
  height: number,
  limit: number,
): HTMLCanvasElement | null {
  const scale = Math.min(1, limit / Math.max(width, height))
  const canvas = document.createElement('canvas')
  canvas.width = Math.max(1, Math.round(width * scale))
  canvas.height = Math.max(1, Math.round(height * scale))
  const context = canvas.getContext('2d')
  if (!context) return null
  context.drawImage(source, 0, 0, canvas.width, canvas.height)
  return canvas
}

/**
 * 生成两档图片缩略图。非图片、或解码失败时返回空数组。
 */
export async function makeThumbnails(file: File): Promise<Thumb[]> {
  if (!file.type.startsWith('image/')) return []

  const bitmap = await createImageBitmap(file, {
    imageOrientation: 'from-image',
  }).catch(() => null)
  if (!bitmap) return []

  const thumbs: Thumb[] = []
  try {
    for (const variant of Object.keys(THUMB_SIZES) as ImageVariant[]) {
      const canvas = drawToCanvas(
        bitmap,
        bitmap.width,
        bitmap.height,
        THUMB_SIZES[variant],
      )
      if (!canvas) continue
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

/**
 * 抽帧位置：`min(1s, duration × 0.1)`。
 *
 * 取 1/10 而不是固定 1 秒，是为了短视频也能避开片头黑帧。
 */
export function coverSeekSeconds(duration: number): number {
  if (!Number.isFinite(duration) || duration <= 0) return 0
  return Math.min(1, duration * 0.1)
}

function withTimeout<T>(promise: Promise<T>, timeoutMs: number): Promise<T> {
  return Promise.race([
    promise,
    new Promise<never>((_, reject) =>
      setTimeout(() => reject(new Error('超时')), timeoutMs),
    ),
  ])
}

interface FrameCallbackVideo extends HTMLVideoElement {
  requestVideoFrameCallback?: (callback: () => void) => number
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
function waitForFrame(video: FrameCallbackVideo): Promise<void> {
  return new Promise((resolve, reject) => {
    const onSeeked = () => {
      cleanup()
      // 没有 rVFC 时多等一拍，尽量让帧进画布。
      setTimeout(resolve, 50)
    }
    const onError = () => {
      cleanup()
      reject(new Error('视频无法解码'))
    }
    const cleanup = () => {
      video.removeEventListener('seeked', onSeeked)
      video.removeEventListener('error', onError)
    }

    if (typeof video.requestVideoFrameCallback === 'function') {
      video.requestVideoFrameCallback(() => {
        cleanup()
        resolve()
      })
    }
    video.addEventListener('seeked', onSeeked)
    video.addEventListener('error', onError)
  })
}

/**
 * 给视频抽一帧作封面。失败返回 `null`，由调用方用「时长 + 播放图标」占位。
 */
export async function makeVideoCover(file: File): Promise<Thumb | null> {
  if (!file.type.startsWith('video/')) return null
  if (typeof document === 'undefined') return null

  const url = URL.createObjectURL(file)
  const video = document.createElement('video') as FrameCallbackVideo
  video.src = url
  video.muted = true
  video.playsInline = true
  video.preload = 'metadata'

  try {
    const duration = await withTimeout(waitForMetadata(video), COVER_TIMEOUT_MS)
    video.currentTime = coverSeekSeconds(duration)
    await withTimeout(waitForFrame(video), COVER_TIMEOUT_MS)

    if (video.videoWidth === 0 || video.videoHeight === 0) return null
    const canvas = drawToCanvas(
      video,
      video.videoWidth,
      video.videoHeight,
      COVER_WIDTH,
    )
    if (!canvas) return null

    const encoded = await encode(canvas)
    return encoded
      ? { variant: 'cover', blob: encoded.blob, format: encoded.format }
      : null
  } catch {
    return null
  } finally {
    video.removeAttribute('src')
    video.load()
    URL.revokeObjectURL(url)
  }
}
