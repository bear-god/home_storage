import { describe, expect, it, vi } from 'vitest'
import {
  applyPreferenceToDocument,
  isColorSchemePreference,
  parseStoredPreference,
  preferenceToMetaContent,
  resolveScheme,
} from './colorScheme'

describe('preferenceToMetaContent', () => {
  it('系统偏好映射为 light dark，手动偏好写死', () => {
    expect(preferenceToMetaContent('system')).toBe('light dark')
    expect(preferenceToMetaContent('light')).toBe('light')
    expect(preferenceToMetaContent('dark')).toBe('dark')
  })
})

describe('parseStoredPreference', () => {
  it('只认 light / dark，其它一律回落系统', () => {
    expect(parseStoredPreference('dark')).toBe('dark')
    expect(parseStoredPreference('light')).toBe('light')
    expect(parseStoredPreference(null)).toBe('system')
    expect(parseStoredPreference('system')).toBe('system')
    expect(parseStoredPreference('sepia')).toBe('system')
  })
})

describe('resolveScheme', () => {
  it('手动偏好覆盖系统；系统偏好跟随系统', () => {
    expect(resolveScheme('light', true)).toBe('light')
    expect(resolveScheme('dark', false)).toBe('dark')
    expect(resolveScheme('system', true)).toBe('dark')
    expect(resolveScheme('system', false)).toBe('light')
  })
})

describe('isColorSchemePreference', () => {
  it('识别三个合法值', () => {
    expect(isColorSchemePreference('system')).toBe(true)
    expect(isColorSchemePreference('light')).toBe(true)
    expect(isColorSchemePreference('dark')).toBe(true)
    expect(isColorSchemePreference('auto')).toBe(false)
    expect(isColorSchemePreference(null)).toBe(false)
  })
})

describe('applyPreferenceToDocument', () => {
  it('把偏好写进 meta[name="color-scheme"]', () => {
    const setAttribute = vi.fn()
    const fakeDocument = {
      querySelector: vi.fn(() => ({ setAttribute })),
    } as unknown as Document
    applyPreferenceToDocument('dark', fakeDocument)
    expect(fakeDocument.querySelector).toHaveBeenCalledWith(
      'meta[name="color-scheme"]',
    )
    expect(setAttribute).toHaveBeenCalledWith('content', 'dark')
  })

  it('找不到 meta 时安静跳过', () => {
    const fakeDocument = {
      querySelector: vi.fn(() => null),
    } as unknown as Document
    expect(() => applyPreferenceToDocument('light', fakeDocument)).not.toThrow()
  })
})
