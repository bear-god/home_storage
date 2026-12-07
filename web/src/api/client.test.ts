import { describe, expect, it } from 'vitest'
import { ApiError, buildUrl, parseApiError } from './client'

describe('buildUrl', () => {
  it('把路径拼到 API 源后面', () => {
    // 测试环境里 VITE_API_BASE 为空，等价于同源。
    expect(buildUrl('/api/files')).toBe('/api/files')
  })
})

describe('parseApiError', () => {
  it('取出服务端给的 code 与 message', () => {
    const error = parseApiError(409, {
      error: { code: 'upload_not_visible', message: '对象还没落到存储上' },
    })
    expect(error).toBeInstanceOf(ApiError)
    expect(error.status).toBe(409)
    expect(error.code).toBe('upload_not_visible')
    expect(error.message).toBe('对象还没落到存储上')
  })

  it('响应体不是预期形状时也要给出可读的错误', () => {
    const error = parseApiError(502, '<html>bad gateway</html>')
    expect(error.code).toBe('unknown')
    expect(error.message).toContain('502')
  })

  it('空响应体同样能退化', () => {
    const error = parseApiError(500, null)
    expect(error.status).toBe(500)
    expect(error.message).toContain('500')
  })
})
