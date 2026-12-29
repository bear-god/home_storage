import { MAX_BYTES, guessContentType, isAllowedSize, isAllowedType } from './plan'
import { formatBytes } from '../utils/format'

export type UploadItemState =
  | 'queued'
  | 'preparing'
  | 'uploading'
  | 'verifying'
  | 'paused'
  | 'done'
  | 'failed'

export const UPLOAD_STATE_LABELS: Record<UploadItemState, string> = {
  queued: '等待上传',
  preparing: '正在准备',
  uploading: '上传中',
  verifying: '正在完成',
  paused: '已暂停',
  done: '已完成',
  failed: '上传失败',
}

export interface UploadItem {
  id: string
  file: File
  /** 归一化后的 MIME；浏览器偶尔给空串，按扩展名兜底。 */
  contentType: string
  state: UploadItemState
  loaded: number
  error: string | null
  /** 本地生成的预览图（object URL），移除时负责回收。 */
  previewUrl: string | null
  /** 是否检测到可续传的断点。 */
  resumable: boolean
  startedAt: number | null
  finishedAt: number | null
}

export interface UploadRejection {
  name: string
  reason: string
}

export interface ValidatedUpload {
  file: File
  contentType: string
}

export function isActiveState(state: UploadItemState): boolean {
  return (
    state === 'queued' ||
    state === 'preparing' ||
    state === 'uploading' ||
    state === 'verifying'
  )
}

/** 包括暂停：用于判断「这轮上传是否还有未结束的条目」。 */
export function isPendingState(state: UploadItemState): boolean {
  return isActiveState(state) || state === 'paused'
}

export function isFinishedState(state: UploadItemState): boolean {
  return state === 'done' || state === 'failed'
}

export function canPause(state: UploadItemState): boolean {
  return isActiveState(state)
}

export function canResume(state: UploadItemState): boolean {
  return state === 'paused'
}

export function canRetry(state: UploadItemState): boolean {
  return state === 'failed'
}

export function validateFiles(files: File[]): {
  accepted: ValidatedUpload[]
  rejected: UploadRejection[]
} {
  const accepted: ValidatedUpload[] = []
  const rejected: UploadRejection[] = []
  for (const file of files) {
    const contentType = guessContentType(file.name, file.type)
    if (!isAllowedSize(file.size)) {
      rejected.push({
        name: file.name,
        reason:
          file.size <= 0
            ? '这个文件是空的'
            : `文件超过 ${formatBytes(MAX_BYTES)}，暂时无法上传`,
      })
      continue
    }
    if (!isAllowedType(contentType)) {
      rejected.push({
        name: file.name,
        reason: '目前只支持照片和视频（JPG、PNG、GIF、HEIC、MP4、MOV 等）',
      })
      continue
    }
    accepted.push({ file, contentType })
  }
  return { accepted, rejected }
}
