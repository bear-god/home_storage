/**
 * 两条上传路径（#2）。
 *
 * - `single`：≤100 MiB，`XMLHttpRequest` + `FormData` 直发 PostObject，
 *   policy 把大小与类型钉死；用 XHR 而不是 fetch 是为了拿到真实的上传进度。
 * - `multipart`：更大，动态加载 `ali-oss` 由浏览器自己调 OSS 分片接口。
 *
 * `ali-oss` 只在分片分支里 `await import()`：175 KB gzip 不该进首屏（#9）。
 */

import type { MultipartTicket, SingleTicket } from '../api/types'
import { ApiError, refreshCredentials } from '../api/client'
import type { Checkpoint, FileFingerprint } from './checkpoint'
import { loadCheckpoint } from './checkpoint'

export interface UploadHandle {
  cancel: () => void
}

/** 把 OSS 返回的 HTTP 状态转成用户看得懂的提示。 */
export function uploadErrorMessage(status: number): string {
  if (status === 401 || status === 403) return '上传授权已过期，请重试'
  if (status >= 500) return '服务暂时不可用，请稍后重试'
  return '上传失败，请稍后重试'
}

/** PostObject：字段顺序无关，但 `file` **必须是最后一个**。 */
export async function uploadSingle(
  ticket: SingleTicket,
  file: File,
  onProgress: (loaded: number) => void,
  register?: (handle: UploadHandle) => void,
): Promise<void> {
  await new Promise<void>((resolve, reject) => {
    const xhr = new XMLHttpRequest()
    let settled = false
    const finish = (fn: () => void) => {
      if (settled) return
      settled = true
      fn()
    }

    xhr.open('POST', ticket.post.url)
    xhr.upload.onprogress = (event) => {
      if (!event.lengthComputable) return
      onProgress(Math.min(file.size, event.loaded))
    }
    xhr.onload = () => {
      if (xhr.status >= 200 && xhr.status < 300) {
        onProgress(file.size)
        finish(() => resolve())
      } else {
        finish(() => reject(new Error(uploadErrorMessage(xhr.status))))
      }
    }
    xhr.onerror = () => finish(() => reject(new Error('网络连接失败，请检查网络后重试')))
    xhr.onabort = () =>
      finish(() => reject(new DOMException('上传已取消', 'AbortError')))
    xhr.ontimeout = () => finish(() => reject(new Error('上传超时，请重试')))

    register?.({ cancel: () => xhr.abort() })

    const form = new FormData()
    for (const [name, value] of ticket.post.fields) {
      form.append(name, value)
    }
    form.append('file', file)
    xhr.send(form)
  })
}

/**
 * `ali-oss` 的最小接口。
 *
 * 不直接依赖它的类型定义：这个包自 2025-05 起没人维护，类型与运行时可能不同步，
 * 而我们要用的只有 `multipartUpload` 与 `cancel` 两个方法。
 */
interface AliOssClient {
  multipartUpload: (
    name: string,
    file: File,
    options: Record<string, unknown>,
  ) => Promise<unknown>
  cancel: () => void
}

type AliOssConstructor = new (options: Record<string, unknown>) => AliOssClient

/**
 * ali-oss 的 `region` 选项要带 `oss-` 前缀（`oss-cn-chengdu`），
 * 而后端签发票据时用的是标准地域 ID（`cn-chengdu`，签名 scope 也必须是这个）。
 * 不改票据契约，在这里换算成 SDK 需要的格式。
 */
export function aliOssRegion(region: string): string {
  return region.startsWith('oss-') ? region : `oss-${region}`
}

/** 把 ali-oss 的 checkpoint 形状转成我们自己存的形状。 */
function toCheckpoint(raw: unknown, ticket: MultipartTicket, file: File): Checkpoint | null {
  if (!raw || typeof raw !== 'object') return null
  const candidate = raw as {
    uploadId?: unknown
    doneParts?: unknown
    partSize?: unknown
  }
  if (typeof candidate.uploadId !== 'string') return null
  const doneParts = Array.isArray(candidate.doneParts)
    ? candidate.doneParts
        .filter(
          (part): part is { number: number; etag: string } =>
            Boolean(part) &&
            typeof (part as { number?: unknown }).number === 'number' &&
            typeof (part as { etag?: unknown }).etag === 'string',
        )
        .map((part) => ({ number: part.number, etag: part.etag }))
    : []

  return {
    uploadId: candidate.uploadId,
    serverUploadId: ticket.upload_id,
    objectKey: ticket.key,
    bucket: ticket.bucket,
    region: ticket.region,
    name: file.name,
    size: file.size,
    lastModified: file.lastModified,
    partSize:
      typeof candidate.partSize === 'number' ? candidate.partSize : ticket.part_size,
    doneParts,
    savedAt: Date.now(),
  }
}

export async function uploadMultipart(
  ticket: MultipartTicket,
  file: File,
  onProgress: (loaded: number) => void,
  register?: (handle: UploadHandle) => void,
  persistCheckpoint?: (checkpoint: Checkpoint) => Promise<void>,
): Promise<void> {
  const module = await import('ali-oss')
  const OSS = (module.default ?? module) as unknown as AliOssConstructor

  // 每个文件一个独立实例：`cancel()` 是 client 级全局标志，
  // 共用实例时取消 A 会连坐 B（#9）。
  const client = new OSS({
    region: aliOssRegion(ticket.region),
    bucket: ticket.bucket,
    accessKeyId: ticket.sts.access_key_id,
    accessKeySecret: ticket.sts.access_key_secret,
    stsToken: ticket.sts.security_token,
    authorizationV4: true,
    secure: true,
    refreshSTSToken: async () => {
      const fresh = await refreshCredentials(ticket.upload_id)
      return {
        accessKeyId: fresh.sts.access_key_id,
        accessKeySecret: fresh.sts.access_key_secret,
        stsToken: fresh.sts.security_token,
      }
    },
  })
  register?.({ cancel: () => client.cancel() })

  const fingerprint: FileFingerprint = {
    name: file.name,
    size: file.size,
    lastModified: file.lastModified,
  }
  const existing = await loadCheckpoint(fingerprint).catch(() => null)
  const resumable =
    existing &&
    existing.serverUploadId === ticket.upload_id &&
    existing.objectKey === ticket.key
      ? existing
      : null

  try {
    await client.multipartUpload(ticket.key, file, {
      partSize: ticket.part_size,
      parallel: 2,
      checkpoint: resumable
        ? {
            file,
            name: ticket.key,
            uploadId: resumable.uploadId,
            fileSize: resumable.size,
            partSize: resumable.partSize,
            doneParts: resumable.doneParts,
          }
        : undefined,
      progress: (value: number, rawCheckpoint: unknown) => {
        // 注意：这个 value 永远到不了 1，完成时另有一次 progress(1, null, res)。
        onProgress(Math.round(value * file.size))
        const checkpoint = toCheckpoint(rawCheckpoint, ticket, file)
        if (checkpoint && persistCheckpoint) {
          void persistCheckpoint(checkpoint).catch(() => undefined)
        }
      },
    })
  } catch (cause) {
    if (cause instanceof ApiError) throw cause
    if (cause instanceof DOMException && cause.name === 'AbortError') throw cause
    const message = cause instanceof Error ? cause.message : ''
    if (/abort|cancel/i.test(message)) {
      throw new DOMException('上传已取消', 'AbortError')
    }
    throw new Error('上传中断，请重试')
  }

  onProgress(file.size)
}
