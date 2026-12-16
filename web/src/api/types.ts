/**
 * 接口形状。
 *
 * 决策票 #10 规定契约的唯一来源是 Rust 侧 `utoipa` 生成的 OpenAPI，再由
 * `openapi-typescript` 生成这些类型。**目前还没接上**，所以这里是手写版本——
 * 接上生成器后整个文件应当被替换，而不是长期并存。
 */

export interface Member {
  id: string
  username: string
  is_admin: boolean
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

/** PostObject 表单票据：`url` 是 bucket 域名，`fields` 是必须先 append 的字段（`file` 最后）。 */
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

/** 服务端的统一错误形状：#10 规定 `{"error": {"code", "message"}}`。 */
export interface ApiErrorPayload {
  error?: {
    code?: string
    message?: string
  }
}
