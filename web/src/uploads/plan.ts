/**
 * 上传路径的纯规则。与后端 `media.rs` 保持一致（#2 / #12）。
 *
 * 这里的判断**不是安全边界**——后端才是权威。前端的唯一目的是在选文件时就
 * 告诉用户「这个传不了」，而不是让他等上传完再收到一个 400。
 */

/** 超过这个大小改走分片（#2）。 */
export const SINGLE_PATH_LIMIT = 100 * 1024 * 1024

/** 单文件上限（#12）。 */
export const MAX_BYTES = 10 * 1024 * 1024 * 1024

/** 允许的类型（#12：只有照片与视频）。 */
export const ALLOWED_TYPES = [
  'image/jpeg',
  'image/png',
  'image/webp',
  'image/gif',
  'image/heic',
  'image/heif',
  'video/mp4',
  'video/quicktime',
  'video/webm',
] as const

export type UploadPath = 'single' | 'multipart'

export interface ProgressInput {
  loaded: number
  total: number
}

export function choosePath(size: number): UploadPath {
  return size > SINGLE_PATH_LIMIT ? 'multipart' : 'single'
}

export function isAllowedSize(size: number): boolean {
  return Number.isFinite(size) && size > 0 && size <= MAX_BYTES
}

export function isAllowedType(contentType: string): boolean {
  return (ALLOWED_TYPES as readonly string[]).includes(contentType)
}

/**
 * 聚合进度。
 *
 * 不能对每个文件的百分比做平均：一个 3 MB 的照片和一个 2 GB 的视频同时传，
 * 平均下来会让进度条在视频刚开始时就跳到 50%。按字节加权才是真的。
 */
export function aggregateProgress(items: ProgressInput[]): {
  loaded: number
  total: number
  ratio: number
} {
  let loaded = 0
  let total = 0
  for (const item of items) {
    loaded += Math.max(0, item.loaded)
    total += Math.max(0, item.total)
  }
  const ratio = total > 0 ? Math.min(1, loaded / total) : 0
  return { loaded, total, ratio }
}

/**
 * 浏览器给不出 MIME 时（某些系统上 `.mov`、`.heic` 就是空字符串），
 * 按扩展名兜底猜一个。猜不出来就返回空串，让后端给出明确拒绝。
 */
export function guessContentType(fileName: string, declared: string): string {
  const normalized = declared.trim().toLowerCase()
  if (normalized === 'image/jpg' || normalized === 'image/pjpeg') return 'image/jpeg'
  if (normalized) return normalized
  const extension = fileName.slice(fileName.lastIndexOf('.') + 1).toLowerCase()
  switch (extension) {
    case 'jpg':
    case 'jpeg':
      return 'image/jpeg'
    case 'png':
      return 'image/png'
    case 'webp':
      return 'image/webp'
    case 'gif':
      return 'image/gif'
    case 'heic':
      return 'image/heic'
    case 'heif':
      return 'image/heif'
    case 'mp4':
      return 'video/mp4'
    case 'mov':
      return 'video/quicktime'
    case 'webm':
      return 'video/webm'
    default:
      return ''
  }
}
