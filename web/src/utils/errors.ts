import { ApiError } from '../api/client'

/**
 * 把接口错误转成面向家人的提示。
 *
 * 服务端已经有不少中文 message，但有些偏内部（票据、对象、游标等）。
 * 这里按错误 code 统一成更自然的说法；没有收录的 code 仍沿用服务端文案。
 */
const FRIENDLY_MESSAGES: Record<string, string> = {
  network: '网络连接失败，请检查网络后重试',
  internal: '服务暂时出了点问题，请稍后再试',
  not_found: '没有找到这个内容',
  forbidden: '没有权限进行这个操作',
  invalid_cursor: '列表需要刷新一下，请重试',
  username_taken: '这个用户名已经有人用了，换一个试试',
  weak_password: '密码至少需要 8 位',
  last_admin: '至少要保留一个可用的管理员账号',
  content_type_not_allowed: '目前只支持照片和视频',
  size_exceeded: '文件超过 10 GB，暂时无法上传',
  upload_not_visible: '文件还在处理中，请稍候再试',
  size_mismatch: '文件大小不一致，请重新上传',
  content_type_mismatch: '文件格式不一致，请重新上传',
  magic_mismatch: '文件内容与格式不符，请换一个文件试试',
  conflict: '这个操作已经无法继续了',
}

export function userMessage(
  error: unknown,
  fallback = '操作没有成功，请稍后重试',
): string {
  if (error instanceof ApiError) {
    return FRIENDLY_MESSAGES[error.code] ?? error.message ?? fallback
  }
  if (error instanceof Error && error.message) return error.message
  return fallback
}
