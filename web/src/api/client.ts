import type {
  ApiErrorPayload,
  FileItem,
  FileListResponse,
  Member,
  RefreshCredentialsResponse,
  Stats,
  ThumbnailTicket,
  UploadTicket,
} from './types'

/** 生产环境指向 `https://hs-api.beargod.cool`；留空表示同源（本地由 Vite 代理）。 */
export const API_BASE: string = import.meta.env.VITE_API_BASE ?? ''

export class ApiError extends Error {
  readonly status: number
  readonly code: string

  constructor(status: number, code: string, message: string) {
    super(message)
    this.name = 'ApiError'
    this.status = status
    this.code = code
  }
}

/** 拼出完整 URL。抽成纯函数是为了能被单测覆盖。 */
export function buildUrl(path: string): string {
  return `${API_BASE}${path}`
}

/**
 * 把服务端的错误响应翻译成 `ApiError`。
 *
 * 服务端一定会给 `{error:{code,message}}`；但网络中间层（网关、CDN）可能返回
 * 一段 HTML，所以这里必须能优雅退化，而不是让 `res.json()` 抛一个没信息的错。
 */
export function parseApiError(status: number, payload: unknown): ApiError {
  const candidate = payload as ApiErrorPayload | null
  const code = candidate?.error?.code ?? 'unknown'
  const message = candidate?.error?.message ?? `请求失败（HTTP ${status}）`
  return new ApiError(status, code, message)
}

async function readJson(response: Response): Promise<unknown> {
  const text = await response.text()
  if (!text) return null
  try {
    return JSON.parse(text)
  } catch {
    return null
  }
}

export async function apiFetch<T>(
  path: string,
  init: { method?: string; body?: unknown; signal?: AbortSignal } = {},
): Promise<T> {
  const response = await fetch(buildUrl(path), {
    method: init.method ?? 'GET',
    // cookie 是 host-only 的 HttpOnly 会话（#10），必须显式带凭证。
    credentials: 'include',
    headers:
      init.body === undefined ? {} : { 'content-type': 'application/json' },
    body: init.body === undefined ? undefined : JSON.stringify(init.body),
    signal: init.signal,
  })

  if (!response.ok) {
    throw parseApiError(response.status, await readJson(response))
  }
  if (response.status === 204) return undefined as T
  return (await readJson(response)) as T
}

export function login(username: string, password: string): Promise<Member> {
  return apiFetch<Member>('/api/auth/login', {
    method: 'POST',
    body: { username, password },
  })
}

export async function logout(): Promise<void> {
  await apiFetch<void>('/api/auth/logout', { method: 'POST' })
}

export function me(): Promise<Member> {
  return apiFetch<Member>('/api/auth/me')
}

export function listFiles(
  options: { cursor?: string | null; deleted?: boolean } = {},
): Promise<FileListResponse> {
  const params = new URLSearchParams()
  if (options.cursor) params.set('cursor', options.cursor)
  if (options.deleted) params.set('deleted', '1')
  const query = params.toString()
  return apiFetch<FileListResponse>(`/api/files${query ? `?${query}` : ''}`)
}

export async function deleteFile(id: string): Promise<void> {
  await apiFetch<void>(`/api/files/${encodeURIComponent(id)}`, {
    method: 'DELETE',
  })
}

export function batchDeleteFiles(
  ids: string[],
): Promise<{ deleted: number; failed: string[] }> {
  return apiFetch<{ deleted: number; failed: string[] }>(
    '/api/files/batch-delete',
    { method: 'POST', body: { ids } },
  )
}

export function restoreFile(id: string): Promise<unknown> {
  return apiFetch<unknown>(`/api/files/${encodeURIComponent(id)}/restore`, {
    method: 'POST',
  })
}

export async function purgeFile(id: string): Promise<void> {
  await apiFetch<void>(`/api/files/${encodeURIComponent(id)}/purge`, {
    method: 'POST',
  })
}

export function stats(): Promise<Stats> {
  return apiFetch<Stats>('/api/stats')
}

export function createUpload(body: {
  filename: string
  size: number
  content_type: string
}): Promise<UploadTicket> {
  return apiFetch<UploadTicket>('/api/uploads', { method: 'POST', body })
}

export function refreshCredentials(uploadId: string): Promise<RefreshCredentialsResponse> {
  return apiFetch<RefreshCredentialsResponse>(
    `/api/uploads/${encodeURIComponent(uploadId)}/credentials`,
    { method: 'POST' },
  )
}

export function completeUpload(
  uploadId: string,
  body: unknown,
): Promise<unknown> {
  return apiFetch<unknown>(`/api/uploads/${uploadId}/complete`, {
    method: 'POST',
    body,
  })
}

export function abortUpload(uploadId: string): Promise<void> {
  return apiFetch<void>(`/api/uploads/${uploadId}/abort`, { method: 'POST' })
}

export function requestThumbnailTicket(
  uploadId: string,
  body: { variant: string; format: string; size: number },
): Promise<ThumbnailTicket> {
  return apiFetch<ThumbnailTicket>(`/api/uploads/${uploadId}/thumbnail`, {
    method: 'POST',
    body,
  })
}

export type { FileItem, Member, Stats }
