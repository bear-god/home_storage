import { useCallback, useEffect, useRef, useState } from 'react'
import {
  completeUpload,
  createUpload,
  refreshCredentials,
  requestThumbnailTicket,
} from '../api/client'
import { clearCheckpoint, isResumable, loadCheckpoint, saveCheckpoint } from './checkpoint'
import type { Checkpoint, FileFingerprint } from './checkpoint'
import type { MultipartTicket } from '../api/types'
import { guessContentType, isAllowedSize, isAllowedType } from './plan'
import { makeThumbnails, makeVideoCover } from './thumbnails'
import type { Thumb } from './thumbnails'
import { uploadMultipart, uploadSingle } from './uploader'
import type { UploadHandle } from './uploader'

export type ItemState =
  | 'queued'
  | 'preparing'
  | 'uploading'
  | 'verifying'
  | 'paused'
  | 'done'
  | 'failed'

export interface UploadItem {
  id: string
  file: File
  state: ItemState
  loaded: number
  error: string | null
}

/** 同时传的文件数。分片内部的并发由 ali-oss 的 `parallel` 控制（#9）。 */
const MAX_CONCURRENT = 2

/**
 * 如果 IndexedDB 里有同一文件的可用分片 checkpoint，就用原来的后端上传记录
 * 续签 STS 并继续上传。否则返回 null，让调用方新建上传记录。
 */
async function resumeFromCheckpoint(file: File): Promise<MultipartTicket | null> {
  const fingerprint: FileFingerprint = {
    name: file.name,
    size: file.size,
    lastModified: file.lastModified,
  }
  const existing = await loadCheckpoint(fingerprint).catch(() => null)
  if (!existing) return null
  if (!isResumable(existing)) {
    await clearCheckpoint(existing.uploadId).catch(() => undefined)
    return null
  }
  try {
    const fresh = await refreshCredentials(existing.serverUploadId)
    if (fresh.upload_id !== existing.serverUploadId || fresh.key !== existing.objectKey) {
      throw new Error('续传票据与 checkpoint 不一致')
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

function newId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID()
  }
  // 非安全上下文（局域网 http）里 randomUUID 不可用。
  return `item-${Date.now()}-${Math.random().toString(16).slice(2)}`
}

/**
 * 上传缩略图。**尽力而为**：任何一步失败都只是少一张缩略图，
 * 绝不让主上传失败（#4）。
 */
async function uploadThumbs(
  uploadId: string,
  thumbs: Thumb[],
): Promise<{ variant: string; format: string }[]> {
  const declared: { variant: string; format: string }[] = []
  for (const thumb of thumbs) {
    try {
      const ticket = await requestThumbnailTicket(uploadId, {
        variant: thumb.variant,
        format: thumb.format,
        size: thumb.blob.size,
      })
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

export interface UploadQueue {
  items: UploadItem[]
  enqueue: (files: File[]) => void
  pause: (id: string) => void
  resume: (id: string) => void
  remove: (id: string) => void
  clearFinished: () => void
}

export function useUploadQueue(onCompleted?: () => void): UploadQueue {
  const [items, setItems] = useState<UploadItem[]>([])
  const running = useRef(new Set<string>())
  const cancels = useRef(new Map<string, UploadHandle>())
  const paused = useRef(new Set<string>())
  // 暂停后旧的一次 run 还可能晚些抛出取消事件；用它判断回调是否已经过期。
  const runTokens = useRef(new Map<string, number>())
  const completed = useRef(onCompleted)
  completed.current = onCompleted

  const patch = useCallback((id: string, changes: Partial<UploadItem>) => {
    setItems((prev) =>
      prev.map((item) => (item.id === id ? { ...item, ...changes } : item)),
    )
  }, [])

  const bumpToken = useCallback((id: string) => {
    const next = (runTokens.current.get(id) ?? 0) + 1
    runTokens.current.set(id, next)
    return next
  }, [])

  const run = useCallback(
    async (item: UploadItem) => {
      const token = bumpToken(item.id)
      patch(item.id, { state: 'preparing', loaded: 0, error: null })
      try {
        const contentType = guessContentType(item.file.name, item.file.type)
        if (!isAllowedType(contentType)) {
          throw new Error('只支持照片与视频')
        }
        if (!isAllowedSize(item.file.size)) {
          throw new Error('文件大小超出允许范围')
        }

        // 缩略图与主上传并行准备；失败不阻断。
        // 图片出两档缩略图，视频只抽一帧封面（#4）。
        const thumbs: Thumb[] = []
        if (item.file.type.startsWith('image/')) {
          thumbs.push(...(await makeThumbnails(item.file).catch(() => [])))
        } else if (item.file.type.startsWith('video/')) {
          const cover = await makeVideoCover(item.file).catch(() => null)
          if (cover) thumbs.push(cover)
        }

        const ticket =
          (await resumeFromCheckpoint(item.file)) ??
          (await createUpload({
            filename: item.file.name,
            size: item.file.size,
            content_type: contentType,
          }))
        patch(item.id, { state: 'uploading' })

        const register = (handle: UploadHandle) => {
          cancels.current.set(item.id, handle)
        }
        const onProgress = (loaded: number) => patch(item.id, { loaded })

        if (ticket.mode === 'single') {
          await uploadSingle(ticket, item.file, onProgress, register)
        } else {
          await uploadMultipart(
            ticket,
            item.file,
            onProgress,
            register,
            async (checkpoint: Checkpoint) => saveCheckpoint(checkpoint),
          )
        }

        const declaredThumbs = await uploadThumbs(ticket.upload_id, thumbs)

        patch(item.id, { state: 'verifying' })
        await completeUpload(ticket.upload_id, {
          size: item.file.size,
          thumbs: declaredThumbs,
        })

        if (ticket.mode === 'multipart') {
          const saved = await loadCheckpoint({
            name: item.file.name,
            size: item.file.size,
            lastModified: item.file.lastModified,
          }).catch(() => null)
          if (saved) await clearCheckpoint(saved.uploadId).catch(() => undefined)
        }

        patch(item.id, { state: 'done', loaded: item.file.size })
        completed.current?.()
      } catch (cause: unknown) {
        if (runTokens.current.get(item.id) !== token) return
        if (paused.current.has(item.id)) {
          // 用户主动暂停导致的取消，不该显示成失败。
          return
        }
        patch(item.id, {
          state: 'failed',
          error: cause instanceof Error ? cause.message : '上传失败',
        })
      } finally {
        if (runTokens.current.get(item.id) !== token) return
        running.current.delete(item.id)
        cancels.current.delete(item.id)
        // 触发一次调度，让下一个排队项开始。
        setItems((prev) => [...prev])
      }
    },
    [bumpToken, patch],
  )

  // 调度：有空位就启动排队项。
  useEffect(() => {
    for (const item of items) {
      if (running.current.size >= MAX_CONCURRENT) break
      if (item.state !== 'queued') continue
      if (running.current.has(item.id)) continue
      running.current.add(item.id)
      void run(item)
    }
  }, [items, run])

  const enqueue = useCallback((files: File[]) => {
    if (files.length === 0) return
    setItems((prev) => [
      ...prev,
      ...files.map((file) => ({
        id: newId(),
        file,
        state: 'queued' as ItemState,
        loaded: 0,
        error: null,
      })),
    ])
  }, [])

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
      patch(id, { state: 'queued', error: null })
    },
    [patch],
  )

  const remove = useCallback((id: string) => {
    bumpToken(id)
    cancels.current.get(id)?.cancel()
    cancels.current.delete(id)
    running.current.delete(id)
    paused.current.delete(id)
    setItems((prev) => prev.filter((item) => item.id !== id))
  }, [bumpToken])

  const clearFinished = useCallback(() => {
    setItems((prev) => prev.filter((item) => item.state !== 'done'))
  }, [])

  return { items, enqueue, pause, resume, remove, clearFinished }
}
