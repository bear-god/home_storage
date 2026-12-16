import { describe, expect, it } from 'vitest'
import { aliOssRegion } from './uploader'

describe('aliOssRegion', () => {
  it('给标准地域 ID 补上 oss- 前缀', () => {
    expect(aliOssRegion('cn-chengdu')).toBe('oss-cn-chengdu')
  })

  it('已经带前缀时保持不变', () => {
    expect(aliOssRegion('oss-cn-chengdu')).toBe('oss-cn-chengdu')
  })
})
