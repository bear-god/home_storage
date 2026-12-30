import { ApiError } from '../api/client'

/**
 * 把接口错误转成面向家人的提示。
 *
 * 服务端 message 只用英文，所有已知 code 都在这里映射成中文；
 * 没有收录的 code 才沿用服务端文案。
 */
const FRIENDLY_MESSAGES: Record<string, string> = {
  network: '网络连接失败，请检查网络后重试',
  unauthenticated: '登录已过期，请重新登录',
  forbidden: '没有权限进行这个操作',
  not_found: '没有找到这个内容',
  rate_limited: '尝试次数过多，请稍后再试',
  invalid_credentials: '用户名或密码不正确',
  internal: '服务暂时出了点问题，请稍后再试',
  invalid_cursor: '列表需要刷新一下，请重试',
  invalid_username: '用户名不符合要求，请检查后重试',
  weak_password: '密码至少需要 8 位',
  username_taken: '这个用户名已经有人用了，换一个试试',
  invalid_role: '角色设置不正确，请选择管理员或家人',
  content_type_not_allowed: '目前只支持照片和视频',
  size_exceeded: '文件超过 10 GB，暂时无法上传',
  invalid_variant: '缩略图规格不受支持',
  invalid_format: '文件格式不受支持，请换一个文件试试',
  conflict: '这个操作已经无法继续了',
  upload_not_visible: '文件还在处理中，请稍候再试',
  size_mismatch: '文件大小不一致，请重新上传',
  content_type_mismatch: '文件格式不一致，请重新上传',
  magic_mismatch: '文件内容与格式不符，请换一个文件试试',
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
