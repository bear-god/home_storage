import { describe, expect, it } from 'vitest'
import { ApiError } from '../api/client'
import { userMessage } from './errors'

describe('userMessage', () => {
  it('把后端错误码翻译成面向家人的提示', () => {
    expect(userMessage(new ApiError(409, 'upload_not_visible', 'object not stored yet'))).toBe(
      '文件还在处理中，请稍候再试',
    )
    expect(userMessage(new ApiError(400, 'magic_mismatch', 'magic bytes mismatch'))).toBe(
      '文件内容与格式不符，请换一个文件试试',
    )
    expect(userMessage(new ApiError(409, 'username_taken', 'username already taken'))).toBe(
      '这个用户名已经有人用了，换一个试试',
    )
    expect(userMessage(new ApiError(429, 'rate_limited', 'too many attempts'))).toBe(
      '尝试次数过多，请稍后再试',
    )
    expect(userMessage(new ApiError(401, 'invalid_credentials', 'invalid username or password'))).toBe(
      '用户名或密码不正确',
    )
    expect(userMessage(new ApiError(400, 'invalid_username', 'username is too long'))).toBe(
      '用户名不符合要求，请检查后重试',
    )
    expect(userMessage(new ApiError(400, 'invalid_variant', 'unknown thumbnail variant'))).toBe(
      '缩略图规格不受支持',
    )
    expect(userMessage(new ApiError(400, 'invalid_format', 'thumbnail must be webp or jpeg'))).toBe(
      '文件格式不受支持，请换一个文件试试',
    )
    expect(userMessage(new ApiError(401, 'unauthenticated', 'login required'))).toBe(
      '登录已过期，请重新登录',
    )
    expect(userMessage(new ApiError(400, 'invalid_role', 'invalid role'))).toBe(
      '角色设置不正确，请选择管理员或家人',
    )
  })

  it('后端错误码全部有中文映射', () => {
    const codes = [
      'unauthenticated',
      'forbidden',
      'not_found',
      'rate_limited',
      'invalid_credentials',
      'internal',
      'invalid_cursor',
      'invalid_username',
      'weak_password',
      'username_taken',
      'invalid_role',
      'content_type_not_allowed',
      'size_exceeded',
      'invalid_variant',
      'invalid_format',
      'conflict',
      'upload_not_visible',
      'size_mismatch',
      'content_type_mismatch',
      'magic_mismatch',
    ]
    for (const code of codes) {
      const message = userMessage(new ApiError(400, code, 'server detail'))
      expect(message).not.toBe('server detail')
    }
  })

  it('没有收录的 code 沿用服务端文案', () => {
    expect(userMessage(new ApiError(418, 'some_new_code', 'server detail'))).toBe('server detail')
  })

  it('普通 Error 使用自身 message，其余返回兜底', () => {
    expect(userMessage(new Error('上传中断，请重试'))).toBe('上传中断，请重试')
    expect(userMessage(null)).toBe('操作没有成功，请稍后重试')
    expect(userMessage(undefined, '加载失败，请稍后重试')).toBe('加载失败，请稍后重试')
  })
})
