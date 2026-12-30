/**
 * 接口形状。
 *
 * 决策票 #10 规定契约的唯一来源是 Rust 侧 `utoipa` 生成的 OpenAPI，再由
 * `openapi-typescript` 生成这些类型。**目前还没接上**，所以这里是手写版本——
 * 接上生成器后整个文件应当被替换，而不是长期并存。
 *
 * 这里的字段与 `backend/src/api/*.rs` 的 JSON 响应逐一对应。
 */

export type Role = 'root' | 'admin' | 'user'

export interface Member {
  id: string
  username: string
  role: Role
}

export interface MemberInfo extends Member {
  disabled: boolean
}

export interface MemberListResponse {
  items: MemberInfo[]
}

export interface FileItem {
  id: string
  original_name: string
  content_type: string
  size_bytes: number
  width: number | null
  height: number | null
  duration_ms: number | null
  taken_at: number | null
  created_at: number
  deleted_at: number | null
  uploaded_by: { id: string; username: string }
  url: string | null
  thumb_url: string | null
  thumb_1280_url: string | null
  cover_url: string | null
  expires_at: number | null
}

export interface FileListResponse {
  items: FileItem[]
  next_cursor: string | null
}

export interface Stats {
  members: number
  files: number
  total_bytes: number
  trashed_files: number
  trashed_bytes: number
}

export interface BatchDeleteResponse {
  deleted: number
  failed: string[]
}

export interface RestoreResponse {
  id: string
  deleted_at: null
}

export interface RevokeSessionsResponse {
  revoked: number
}

/** PostObject 表单票据：`url` 是 bucket 域名，`fields` 必须先 append，`file` 最后。 */
export interface PostTicket {
  url: string
  fields: [string, string][]
}

export interface StsCredentials {
  access_key_id: string
  access_key_secret: string
  security_token: string
  expires_at: number
}

export interface SingleTicket {
  upload_id: string
  mode: 'single'
  key: string
  expires_at: number
  post: PostTicket
}

export interface MultipartTicket {
  upload_id: string
  mode: 'multipart'
  key: string
  expires_at: number
  bucket: string
  region: string
  sts: StsCredentials
  part_size: number
}

export type UploadTicket = SingleTicket | MultipartTicket

export interface ThumbnailTicket {
  key: string
  expires_at: number
  post: PostTicket
}

export interface RefreshCredentialsResponse {
  upload_id: string
  key: string
  sts: StsCredentials
  part_size: number
}

export type ThumbVariant = '320' | '1280' | 'cover'
export type ThumbFormat = 'webp' | 'jpeg'

export interface ThumbDeclaration {
  variant: ThumbVariant
  format: ThumbFormat
}

export interface DisplayMeta {
  width?: number | null
  height?: number | null
  duration_ms?: number | null
  taken_at?: number | null
}

export interface CompleteUploadBody {
  size: number
  etag?: string
  meta?: DisplayMeta
  thumbs?: ThumbDeclaration[]
}

export interface CompleteUploadResponse {
  id: string
  status: 'active'
  thumbs_present?: string[]
}

export interface AbortUploadResponse {
  id: string
  status: 'aborted'
}

/** 服务端的统一错误形状：#10 规定 `{"error": {"code", "message"}}`。 */
export interface ApiErrorPayload {
  error?: {
    code?: string
    message?: string
  }
}
