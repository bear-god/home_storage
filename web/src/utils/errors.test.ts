import { describe, expect, it } from 'vitest'
import { ApiError } from '../api/client'
import { userMessage } from './errors'

describe('userMessage', () => {
  it('把内部错误码翻译成面向家人的提示', () => {
    expect(userMessage(new ApiError(409, 'upload_not_visible', '对象还没落到存储上'))).toBe(
      '文件还在处理中，请稍候再试',
    )
    expect(userMessage(new ApiError(400, 'magic_mismatch', '文件内容与申报类型不符，已拒绝'))).toBe(
      '文件内容与格式不符，请换一个文件试试',
    )
    expect(userMessage(new ApiError(409, 'username_taken', '这个用户名已经被占用'))).toBe(
      '这个用户名已经有人用了，换一个试试',
    )
  })

  it('没有收录的 code 沿用服务端文案', () => {
    expect(
      userMessage(new ApiError(429, 'rate_limited', '尝试过于频繁，请 30 秒后再试')),
    ).toBe('尝试过于频繁，请 30 秒后再试')
  })

  it('普通 Error 使用自身 message，其余返回兜底', () => {
    expect(userMessage(new Error('上传中断，请重试'))).toBe('上传中断，请重试')
    expect(userMessage(null)).toBe('操作没有成功，请稍后重试')
    expect(userMessage(undefined, '加载失败，请稍后重试')).toBe('加载失败，请稍后重试')
  })
})
