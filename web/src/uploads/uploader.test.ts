import { describe, expect, it } from 'vitest'
import { aliOssRegion, uploadErrorMessage } from './uploader'

describe('aliOssRegion', () => {
  it('给标准地域 ID 补上 oss- 前缀', () => {
    expect(aliOssRegion('cn-chengdu')).toBe('oss-cn-chengdu')
  })

  it('已经带前缀时保持不变', () => {
    expect(aliOssRegion('oss-cn-chengdu')).toBe('oss-cn-chengdu')
  })
})

describe('uploadErrorMessage', () => {
  it('授权问题与服务端故障分开说明', () => {
    expect(uploadErrorMessage(403)).toBe('上传授权已过期，请重试')
    expect(uploadErrorMessage(503)).toBe('服务暂时不可用，请稍后重试')
  })

  it('其它失败给出通用提示，不暴露 HTTP 状态码', () => {
    const message = uploadErrorMessage(400)
    expect(message).toBe('上传失败，请稍后重试')
    expect(message).not.toContain('HTTP')
  })
})
