import type {
  AbortUploadResponse,
  ApiErrorPayload,
  BatchDeleteResponse,
  CompleteUploadBody,
  CompleteUploadResponse,
  DisplayMeta,
  FileItem,
  FileListResponse,
  Member,
  MemberInfo,
  MemberListResponse,
  RefreshCredentialsResponse,
  RestoreResponse,
  RevokeSessionsResponse,
  Role,
  Stats,
  ThumbDeclaration,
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
  const message = candidate?.error?.message ?? `请求没有成功，请稍后重试（${status}）`
  return new ApiError(status, code, message)
}

/**
 * 全局 401 监听：会话被撤销、过期或成员被停用时，任何接口都会返回 401。
 * 由 `useSession` 注册，统一把界面退回登录页；登录接口自身除外（那是凭据错误）。
 */
let unauthorizedListener: (() => void) | null = null

export function setUnauthorizedListener(listener: (() => void) | null): () => void {
  unauthorizedListener = listener
  return () => {
    if (unauthorizedListener === listener) unauthorizedListener = null
  }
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

export interface ApiFetchOptions {
  method?: string
  body?: unknown
  signal?: AbortSignal
}

export async function apiFetch<T>(
  path: string,
  init: ApiFetchOptions = {},
): Promise<T> {
  let response: Response
  try {
    response = await fetch(buildUrl(path), {
      method: init.method ?? 'GET',
      // cookie 是 host-only 的 HttpOnly 会话（#10），必须显式带凭证。
      credentials: 'include',
      headers:
        init.body === undefined ? {} : { 'content-type': 'application/json' },
      body: init.body === undefined ? undefined : JSON.stringify(init.body),
      signal: init.signal,
    })
  } catch (cause: unknown) {
    if (cause instanceof DOMException && cause.name === 'AbortError') {
      throw cause
    }
    throw new ApiError(0, 'network', '网络连接失败，请检查网络后重试')
  }

  if (!response.ok) {
    const error = parseApiError(response.status, await readJson(response))
    // `invalid_credentials` 是「这次填的凭据不对」（登录 / 改密时旧密码错误），
    // 不代表会话失效，不能把用户踢回登录页。
    if (
      response.status === 401 &&
      error.code !== 'invalid_credentials' &&
      path !== '/api/auth/login'
    ) {
      unauthorizedListener?.()
    }
    throw error
  }
  if (response.status === 204) return undefined as T
  return (await readJson(response)) as T
}

// ---------------------------------------------------------------------------
// 认证与账号
// ---------------------------------------------------------------------------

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

export async function changePassword(body: {
  current: string
  new: string
}): Promise<void> {
  await apiFetch<void>('/api/auth/password', { method: 'POST', body })
}

// ---------------------------------------------------------------------------
// 成员管理（管理员）
// ---------------------------------------------------------------------------

export function listMembers(): Promise<MemberListResponse> {
  return apiFetch<MemberListResponse>('/api/members')
}

export function createMember(body: {
  username: string
  password: string
  role?: Role
}): Promise<MemberInfo> {
  return apiFetch<MemberInfo>('/api/members', { method: 'POST', body })
}

export function updateMember(
  id: string,
  body: { disabled?: boolean; password?: string; role?: Role },
): Promise<MemberInfo> {
  return apiFetch<MemberInfo>(`/api/members/${encodeURIComponent(id)}`, {
    method: 'PATCH',
    body,
  })
}

export function revokeMemberSessions(id: string): Promise<RevokeSessionsResponse> {
  return apiFetch<RevokeSessionsResponse>(
    `/api/members/${encodeURIComponent(id)}/sessions/revoke`,
    { method: 'POST' },
  )
}

// ---------------------------------------------------------------------------
// 时间线、回收站与统计
// ---------------------------------------------------------------------------

export interface ListFilesOptions {
  cursor?: string | null
  deleted?: boolean
  limit?: number
}

export function listFiles(
  options: ListFilesOptions = {},
): Promise<FileListResponse> {
  const params = new URLSearchParams()
  if (options.cursor) params.set('cursor', options.cursor)
  if (options.deleted) params.set('deleted', '1')
  if (options.limit) params.set('limit', String(options.limit))
  const query = params.toString()
  return apiFetch<FileListResponse>(`/api/files${query ? `?${query}` : ''}`)
}

export function getFile(id: string): Promise<FileItem> {
  return apiFetch<FileItem>(`/api/files/${encodeURIComponent(id)}`)
}

export async function deleteFile(id: string): Promise<void> {
  await apiFetch<void>(`/api/files/${encodeURIComponent(id)}`, {
    method: 'DELETE',
  })
}

export function batchDeleteFiles(ids: string[]): Promise<BatchDeleteResponse> {
  return apiFetch<BatchDeleteResponse>('/api/files/batch-delete', {
    method: 'POST',
    body: { ids },
  })
}

export function restoreFile(id: string): Promise<RestoreResponse> {
  return apiFetch<RestoreResponse>(
    `/api/files/${encodeURIComponent(id)}/restore`,
    { method: 'POST' },
  )
}

export async function purgeFile(id: string): Promise<void> {
  await apiFetch<void>(`/api/files/${encodeURIComponent(id)}/purge`, {
    method: 'POST',
  })
}

export function stats(): Promise<Stats> {
  return apiFetch<Stats>('/api/stats')
}

// ---------------------------------------------------------------------------
// 上传票据与复核
// ---------------------------------------------------------------------------

export function createUpload(body: {
  filename: string
  size: number
  content_type: string
}): Promise<UploadTicket> {
  return apiFetch<UploadTicket>('/api/uploads', { method: 'POST', body })
}

export function refreshCredentials(
  uploadId: string,
): Promise<RefreshCredentialsResponse> {
  return apiFetch<RefreshCredentialsResponse>(
    `/api/uploads/${encodeURIComponent(uploadId)}/credentials`,
    { method: 'POST' },
  )
}

export function completeUpload(
  uploadId: string,
  body: CompleteUploadBody,
): Promise<CompleteUploadResponse> {
  return apiFetch<CompleteUploadResponse>(
    `/api/uploads/${encodeURIComponent(uploadId)}/complete`,
    { method: 'POST', body },
  )
}

export function abortUpload(uploadId: string): Promise<AbortUploadResponse> {
  return apiFetch<AbortUploadResponse>(
    `/api/uploads/${encodeURIComponent(uploadId)}/abort`,
    { method: 'POST' },
  )
}

export function requestThumbnailTicket(
  uploadId: string,
  body: { variant: string; format: string; size: number },
): Promise<ThumbnailTicket> {
  return apiFetch<ThumbnailTicket>(
    `/api/uploads/${encodeURIComponent(uploadId)}/thumbnail`,
    { method: 'POST', body },
  )
}

export type {
  BatchDeleteResponse,
  CompleteUploadBody,
  DisplayMeta,
  FileItem,
  Member,
  MemberInfo,
  Stats,
  ThumbDeclaration,
}
