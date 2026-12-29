import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react'
import type { ReactNode } from 'react'
import {
  ApiError,
  abortUpload,
  completeUpload,
  createUpload,
  refreshCredentials,
  requestThumbnailTicket,
} from '../api/client'
import type {
  CompleteUploadBody,
  CompleteUploadResponse,
  DisplayMeta,
  MultipartTicket,
  RefreshCredentialsResponse,
  ThumbDeclaration,
  UploadTicket,
} from '../api/types'
import { useToast } from '../components/Toast'
import { clearCheckpoint, isResumable, loadCheckpoint, saveCheckpoint } from './checkpoint'
import type { Checkpoint, FileFingerprint } from './checkpoint'
import { prepareMedia } from './metadata'
import { isAllowedSize, isAllowedType } from './plan'
import type { Thumb } from './thumbnails'
import { uploadMultipart, uploadSingle } from './uploader'
import type { UploadHandle } from './uploader'
import { isPendingState, validateFiles } from './queueModel'
import type { UploadItem, UploadRejection } from './queueModel'
import { userMessage } from '../utils/errors'

/** 同时上传的文件数。分片内部的并发由 ali-oss 的 `parallel` 控制（#9）。 */
const MAX_CONCURRENT = 2
/** complete 遇到 `upload_not_visible` / 网络错误时的重试间隔（#2 要求可重试）。 */
const COMPLETE_RETRY_DELAYS = [500, 1000, 2000, 3500]

interface UploadRuntime {
  file: File
  prepared: boolean
  meta: DisplayMeta
  thumbs: Thumb[]
  thumbsDeclared: ThumbDeclaration[] | null
  ticket: UploadTicket | null
  serverUploadId: string | null
  uploaded: boolean
  everMultipart: boolean
  checkpointUploadId: string | null
  lastProgressAt: number
}

export interface UploadQueueApi {
  items: UploadItem[]
  rejections: UploadRejection[]
  enqueue: (files: File[] | FileList) => void
  pause: (id: string) => void
  resume: (id: string) => void
  retry: (id: string) => void
  remove: (id: string) => void
  clearFinished: () => void
  clearRejections: () => void
}

const UploadQueueContext = createContext<UploadQueueApi | null>(null)

export function useUploadQueue(): UploadQueueApi {
  const value = useContext(UploadQueueContext)
  if (!value) throw new Error('useUploadQueue 必须在 UploadQueueProvider 内使用')
  return value
}

function newId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID()
  }
  return `item-${Date.now()}-${Math.random().toString(16).slice(2)}`
}

function abortError(): Error {
  if (typeof DOMException === 'function') {
    return new DOMException('已取消', 'AbortError')
  }
  const error = new Error('已取消')
  error.name = 'AbortError'
  return error
}

function isAbortLike(cause: unknown): boolean {
  return (
    typeof cause === 'object' &&
    cause !== null &&
    'name' in cause &&
    (cause as { name?: unknown }).name === 'AbortError'
  )
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms))
}

function fingerprintOfFile(file: File): FileFingerprint {
  return { name: file.name, size: file.size, lastModified: file.lastModified }
}

/**
 * 如果 IndexedDB 里有同一文件的可用分片 checkpoint，就用原来的后端上传记录
 * 续签 STS 并继续上传。否则返回 null，让调用方新建上传记录。
 */
async function resumeFromCheckpoint(file: File): Promise<MultipartTicket | null> {
  const existing = await loadCheckpoint(fingerprintOfFile(file)).catch(() => null)
  if (!existing) return null
  if (!isResumable(existing)) {
    await clearCheckpoint(existing.uploadId).catch(() => undefined)
    return null
  }
  try {
    const fresh = await refreshCredentials(existing.serverUploadId)
    if (fresh.upload_id !== existing.serverUploadId || fresh.key !== existing.objectKey) {
      throw new Error('上次的上传记录失效了，请重新上传')
    }
    return {
      upload_id: fresh.upload_id,
      mode: 'multipart',
      key: fresh.key,
      expires_at: fresh.sts.expires_at,
      bucket: existing.bucket,
      region: existing.region,
      sts: fresh.sts,
      part_size: fresh.part_size,
    }
  } catch {
    // 后端记录已结束/不存在：丢掉旧 checkpoint，按新文件重新上传。
    await clearCheckpoint(existing.uploadId).catch(() => undefined)
    return null
  }
}

function refreshedMultipartTicket(
  previous: MultipartTicket,
  fresh: RefreshCredentialsResponse,
): MultipartTicket {
  if (fresh.upload_id !== previous.upload_id || fresh.key !== previous.key) {
    throw new Error('上次的上传记录失效了，请重新上传')
  }
  return {
    upload_id: fresh.upload_id,
    mode: 'multipart',
    key: fresh.key,
    expires_at: fresh.sts.expires_at,
    bucket: previous.bucket,
    region: previous.region,
    sts: fresh.sts,
    part_size: fresh.part_size,
  }
}

/**
 * 尽力而为地上传缩略图。任何一步失败都只是少一张缩略图，
 * 绝不让主上传失败（#4）。
 */
async function uploadThumbs(
  uploadId: string,
  thumbs: Thumb[],
  isCancelled: () => boolean,
): Promise<ThumbDeclaration[]> {
  const declared: ThumbDeclaration[] = []
  for (const thumb of thumbs) {
    if (isCancelled()) break
    try {
      const ticket = await requestThumbnailTicket(uploadId, {
        variant: thumb.variant,
        format: thumb.format,
        size: thumb.blob.size,
      })
      if (isCancelled()) break
      const form = new FormData()
      for (const [name, value] of ticket.post.fields) {
        form.append(name, value)
      }
      form.append('file', thumb.blob, `${thumb.variant}.${thumb.format}`)
      const response = await fetch(ticket.post.url, { method: 'POST', body: form })
      if (response.ok) {
        declared.push({ variant: thumb.variant, format: thumb.format })
      }
    } catch {
      // 忽略：缩略图不是主路径。
    }
  }
  return declared
}

async function completeWithRetry(
  uploadId: string,
  body: CompleteUploadBody,
  isAlive: () => boolean,
): Promise<CompleteUploadResponse> {
  for (let attempt = 0; ; attempt += 1) {
    try {
      return await completeUpload(uploadId, body)
    } catch (cause) {
      if (!isAlive()) throw abortError()
      const retryable =
        cause instanceof ApiError &&
        (cause.code === 'upload_not_visible' ||
          cause.code === 'network' ||
          cause.status === 502 ||
          cause.status === 503 ||
          cause.status === 504)
      if (!retryable || attempt >= COMPLETE_RETRY_DELAYS.length) throw cause
      await sleep(COMPLETE_RETRY_DELAYS[attempt])
      if (!isAlive()) throw abortError()
    }
  }
}

async function clearRuntimeCheckpoint(runtime: UploadRuntime): Promise<void> {
  if (runtime.checkpointUploadId) {
    const uploadId = runtime.checkpointUploadId
    runtime.checkpointUploadId = null
    await clearCheckpoint(uploadId).catch(() => undefined)
  }
  if (!runtime.everMultipart && !runtime.checkpointUploadId) return
  const saved = await loadCheckpoint(fingerprintOfFile(runtime.file)).catch(() => null)
  if (
    saved &&
    (!runtime.serverUploadId || saved.serverUploadId === runtime.serverUploadId)
  ) {
    await clearCheckpoint(saved.uploadId).catch(() => undefined)
  }
}

export function UploadQueueProvider({
  children,
  onUploaded,
}: {
  children: ReactNode
  onUploaded?: () => void
}) {
  const toast = useToast()
  const [items, setItems] = useState<UploadItem[]>([])
  const [rejections, setRejections] = useState<UploadRejection[]>([])
  const itemsRef = useRef(items)
  itemsRef.current = items

  const running = useRef(new Set<string>())
  const cancels = useRef(new Map<string, UploadHandle>())
  const paused = useRef(new Set<string>())
  // 暂停后旧的一次 run 还可能晚些抛出取消事件；用它判断回调是否已经过期。
  const runTokens = useRef(new Map<string, number>())
  const runtimes = useRef(new Map<string, UploadRuntime>())
  const previewUrls = useRef(new Map<string, string>())
  const batchStats = useRef({ done: 0, failed: 0 })
  const completed = useRef(onUploaded)
  completed.current = onUploaded
  const mounted = useRef(true)

  const patch = useCallback((id: string, changes: Partial<UploadItem>) => {
    if (!mounted.current) return
    setItems((prev) =>
      prev.map((item) => (item.id === id ? { ...item, ...changes } : item)),
    )
  }, [])

  const bumpToken = useCallback((id: string) => {
    const next = (runTokens.current.get(id) ?? 0) + 1
    runTokens.current.set(id, next)
    return next
  }, [])

  const cleanupPreview = useCallback((id: string) => {
    const url = previewUrls.current.get(id)
    if (url) {
      URL.revokeObjectURL(url)
      previewUrls.current.delete(id)
    }
  }, [])

  const setPreviewUrl = useCallback(
    (id: string, url: string) => {
      const previous = previewUrls.current.get(id)
      if (previous && previous !== url) URL.revokeObjectURL(previous)
      previewUrls.current.set(id, url)
      patch(id, { previewUrl: url })
    },
    [patch],
  )

  const runtimeFor = useCallback((item: UploadItem): UploadRuntime => {
    let runtime = runtimes.current.get(item.id)
    if (!runtime) {
      runtime = {
        file: item.file,
        prepared: false,
        meta: {},
        thumbs: [],
        thumbsDeclared: null,
        ticket: null,
        serverUploadId: null,
        uploaded: false,
        everMultipart: false,
        checkpointUploadId: null,
        lastProgressAt: 0,
      }
      runtimes.current.set(item.id, runtime)
    }
    return runtime
  }, [])

  const run = useCallback(
    async (item: UploadItem) => {
      const { id, file, contentType } = item
      const token = bumpToken(id)
      const runtime = runtimeFor(item)
      const alive = () => runTokens.current.get(id) === token
      const aborted = () => !alive() || paused.current.has(id)

      patch(id, {
        state: 'preparing',
        error: null,
        startedAt: item.startedAt ?? Date.now(),
        finishedAt: null,
        loaded: runtime.uploaded ? file.size : 0,
      })

      try {
        if (!isAllowedType(contentType)) {
          throw new Error('目前只支持照片和视频')
        }
        if (!isAllowedSize(file.size)) {
          throw new Error('文件超过 10 GB，暂时无法上传')
        }

        // 1. 浏览器端准备：元数据 + 缩略图/封面（只做一次）
        if (!runtime.prepared) {
          const prepared = await prepareMedia(file, contentType)
          if (!alive() || runtimes.current.get(id) !== runtime) return
          runtime.meta = prepared.meta
          runtime.thumbs = prepared.thumbs
          runtime.prepared = true
          const previewThumb =
            prepared.thumbs.find((thumb) => thumb.variant === '320') ??
            prepared.thumbs.find((thumb) => thumb.variant === 'cover') ??
            prepared.thumbs[0]
          if (previewThumb) {
            setPreviewUrl(id, URL.createObjectURL(previewThumb.blob))
          }
        }
        if (aborted()) return

        // 2. 确保有可用票据
        if (!runtime.uploaded) {
          if (!runtime.ticket) {
            const resumed = await resumeFromCheckpoint(file)
            if (aborted()) return
            if (resumed) {
              runtime.ticket = resumed
              runtime.serverUploadId = resumed.upload_id
              runtime.everMultipart = true
            }
          }

          if (!runtime.ticket) {
            const fresh = await createUpload({
              filename: file.name,
              size: file.size,
              content_type: contentType,
            })
            if (!alive()) {
              void abortUpload(fresh.upload_id).catch(() => undefined)
              return
            }
            runtime.ticket = fresh
            runtime.serverUploadId = fresh.upload_id
          } else {
            const current = runtime.ticket
            const expiring =
              current.mode === 'single'
                ? current.expires_at <= Date.now() + 30_000
                : current.sts.expires_at <= Date.now() + 30_000
            if (expiring) {
              if (current.mode === 'single') {
                await abortUpload(current.upload_id).catch(() => undefined)
                if (aborted()) return
                const fresh = await createUpload({
                  filename: file.name,
                  size: file.size,
                  content_type: contentType,
                })
                if (!alive()) {
                  void abortUpload(fresh.upload_id).catch(() => undefined)
                  return
                }
                runtime.ticket = fresh
                runtime.serverUploadId = fresh.upload_id
              } else {
                runtime.everMultipart = true
                const fresh = await refreshCredentials(current.upload_id)
                if (aborted()) return
                runtime.ticket = refreshedMultipartTicket(current, fresh)
              }
            }
          }
          if (aborted()) return
        }
        const ticket = runtime.ticket
        const serverUploadId = runtime.serverUploadId
        if (!ticket && !runtime.uploaded) {
          throw new Error('上传出了点问题，请重试')
        }
        if (!serverUploadId) {
          throw new Error('上传出了点问题，请重试')
        }

        // 3. 上传原始对象
        if (!runtime.uploaded) {
          patch(id, { state: 'uploading' })
          const onProgress = (loaded: number) => {
            if (!alive()) return
            const now = Date.now()
            if (loaded < file.size && now - runtime.lastProgressAt < 80) return
            runtime.lastProgressAt = now
            patch(id, { loaded })
          }
          const register = (handle: UploadHandle) => {
            cancels.current.set(id, handle)
          }
          if (ticket?.mode !== 'multipart') {
            if (!ticket) throw new Error('上传出了点问题，请重试')
            await uploadSingle(ticket, file, onProgress, register)
          } else {
            runtime.everMultipart = true
            await uploadMultipart(
              ticket,
              file,
              onProgress,
              register,
              async (checkpoint: Checkpoint) => {
                if (!alive()) return
                runtime.checkpointUploadId = checkpoint.uploadId
                await saveCheckpoint(checkpoint)
                if (!alive()) {
                  void clearCheckpoint(checkpoint.uploadId).catch(() => undefined)
                  return
                }
                patch(id, { resumable: true })
              },
            )
          }
          if (runtimes.current.get(id) === runtime) runtime.uploaded = true
          cancels.current.delete(id)
          if (aborted()) return
        }

        // 4. 上传缩略图（尽力而为）
        patch(id, { state: 'verifying', loaded: file.size })
        if (runtime.thumbsDeclared === null) {
          const declared = await uploadThumbs(
            serverUploadId,
            runtime.thumbs,
            aborted,
          )
          if (aborted()) return
          runtime.thumbsDeclared = declared
        }

        // 5. 完成复核（服务端 HeadObject + magic bytes）；可重试的冲突会退避重试
        const body: CompleteUploadBody = { size: file.size }
        if (Object.keys(runtime.meta).length > 0) body.meta = runtime.meta
        if (runtime.thumbsDeclared.length > 0) body.thumbs = runtime.thumbsDeclared
        await completeWithRetry(serverUploadId, body, alive)
        if (aborted()) return

        // 6. 清理续传状态并把条目置为完成
        if (runtime.everMultipart) {
          await clearRuntimeCheckpoint(runtime)
        }
        if (!alive()) return
        runtimes.current.delete(id)
        cancels.current.delete(id)
        paused.current.delete(id)
        batchStats.current.done += 1
        patch(id, {
          state: 'done',
          loaded: file.size,
          error: null,
          finishedAt: Date.now(),
        })
        completed.current?.()
      } catch (cause: unknown) {
        if (!alive()) return
        if (paused.current.has(id)) return
        if (isAbortLike(cause)) return
        cancels.current.delete(id)
        batchStats.current.failed += 1
        patch(id, {
          state: 'failed',
          error: userMessage(cause, '上传失败，请重试'),
          finishedAt: Date.now(),
        })
      } finally {
        if (runTokens.current.get(id) === token) {
          running.current.delete(id)
          cancels.current.delete(id)
          // 触发一次调度，让下一个排队项开始。
          if (mounted.current) setItems((prev) => [...prev])
        }
      }
    },
    [bumpToken, patch, runtimeFor, setPreviewUrl],
  )

  // 调度：有空位就启动排队项。
  useEffect(() => {
    for (const item of items) {
      if (running.current.size >= MAX_CONCURRENT) break
      if (item.state !== 'queued') continue
      if (running.current.has(item.id)) continue
      if (paused.current.has(item.id)) continue
      running.current.add(item.id)
      void run(item)
    }
  }, [items, run])

  // 一轮上传全部结束（不再有活跃/暂停项）时给一次汇总提示。
  const pendingCount = items.filter((item) => isPendingState(item.state)).length
  const previousPending = useRef(pendingCount)
  useEffect(() => {
    const previous = previousPending.current
    previousPending.current = pendingCount
    if (previous > 0 && pendingCount === 0) {
      const { done, failed } = batchStats.current
      if (done + failed > 0) {
        if (failed > 0) {
          toast.error(
            `有 ${failed} 个文件没能上传`,
            done > 0 ? `已上传 ${done} 个，可以到上传页重试` : '可以到上传页重试',
          )
        } else {
          toast.success(`已上传 ${done} 个文件`)
        }
        batchStats.current = { done: 0, failed: 0 }
      }
    }
  }, [pendingCount, toast])

  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
      for (const handle of cancels.current.values()) handle.cancel()
      cancels.current.clear()
      running.current.clear()
      for (const url of previewUrls.current.values()) URL.revokeObjectURL(url)
      previewUrls.current.clear()
    }
  }, [])

  const enqueue = useCallback(
    (files: File[] | FileList) => {
      const list = Array.from(files)
      if (list.length === 0) return
      const { accepted, rejected } = validateFiles(list)
      setRejections(rejected)
      if (accepted.length === 0) return
      const newItems: UploadItem[] = accepted.map(({ file, contentType }) => ({
        id: newId(),
        file,
        contentType,
        state: 'queued',
        loaded: 0,
        error: null,
        previewUrl: null,
        resumable: false,
        startedAt: null,
        finishedAt: null,
      }))
      setItems((prev) => [...prev, ...newItems])
      for (const item of newItems) {
        const fingerprint = fingerprintOfFile(item.file)
        void loadCheckpoint(fingerprint)
          .then((checkpoint) => {
            if (checkpoint && isResumable(checkpoint)) {
              patch(item.id, { resumable: true })
            }
          })
          .catch(() => undefined)
      }
    },
    [patch],
  )

  const pause = useCallback(
    (id: string) => {
      bumpToken(id)
      paused.current.add(id)
      cancels.current.get(id)?.cancel()
      cancels.current.delete(id)
      running.current.delete(id)
      patch(id, { state: 'paused' })
    },
    [bumpToken, patch],
  )

  const resume = useCallback(
    (id: string) => {
      paused.current.delete(id)
      patch(id, { state: 'queued', error: null, finishedAt: null })
    },
    [patch],
  )

  const remove = useCallback(
    (id: string) => {
      bumpToken(id)
      paused.current.delete(id)
      cancels.current.get(id)?.cancel()
      cancels.current.delete(id)
      running.current.delete(id)
      const runtime = runtimes.current.get(id)
      if (runtime) {
        if (runtime.serverUploadId) {
          void abortUpload(runtime.serverUploadId).catch(() => undefined)
        }
        if (runtime.everMultipart || runtime.checkpointUploadId) {
          void clearRuntimeCheckpoint(runtime).catch(() => undefined)
        }
        runtimes.current.delete(id)
      }
      cleanupPreview(id)
      setItems((prev) => prev.filter((item) => item.id !== id))
    },
    [bumpToken, cleanupPreview],
  )

  const clearFinished = useCallback(() => {
    const doneIds = itemsRef.current
      .filter((item) => item.state === 'done')
      .map((item) => item.id)
    for (const id of doneIds) cleanupPreview(id)
    setItems((prev) => prev.filter((item) => item.state !== 'done'))
  }, [cleanupPreview])

  const clearRejections = useCallback(() => setRejections([]), [])

  const api = useMemo<UploadQueueApi>(
    () => ({
      items,
      rejections,
      enqueue,
      pause,
      resume,
      retry: resume,
      remove,
      clearFinished,
      clearRejections,
    }),
    [
      items,
      rejections,
      enqueue,
      pause,
      resume,
      remove,
      clearFinished,
      clearRejections,
    ],
  )

  return (
    <UploadQueueContext.Provider value={api}>{children}</UploadQueueContext.Provider>
  )
}
