/**
 * 配色偏好（系统 / 浅色 / 深色）。
 *
 * 依据 Modern Web Guidance 的 dark-mode-toggle：
 * - 默认跟随系统（不存储值，meta 保持 `light dark`）；
 * - 手动覆盖存 localStorage，并同步写入 `<meta name="color-scheme">`；
 * - CSS 把 meta 的选择映射回 `color-scheme`，颜色用 `light-dark()` 跟随。
 */

export const COLOR_SCHEME_STORAGE_KEY = 'hs-color-scheme'

export type ColorSchemePreference = 'system' | 'light' | 'dark'
export type MetaColorScheme = 'light dark' | 'light' | 'dark'

export function isColorSchemePreference(value: unknown): value is ColorSchemePreference {
  return value === 'system' || value === 'light' || value === 'dark'
}

export function preferenceToMetaContent(pref: ColorSchemePreference): MetaColorScheme {
  if (pref === 'light') return 'light'
  if (pref === 'dark') return 'dark'
  return 'light dark'
}

export function parseStoredPreference(raw: string | null): ColorSchemePreference {
  return raw === 'light' || raw === 'dark' ? raw : 'system'
}

export function readStoredPreference(): ColorSchemePreference {
  if (typeof localStorage === 'undefined') return 'system'
  try {
    return parseStoredPreference(localStorage.getItem(COLOR_SCHEME_STORAGE_KEY))
  } catch {
    return 'system'
  }
}

export function writeStoredPreference(pref: ColorSchemePreference): void {
  if (typeof localStorage === 'undefined') return
  try {
    if (pref === 'system') {
      localStorage.removeItem(COLOR_SCHEME_STORAGE_KEY)
    } else {
      localStorage.setItem(COLOR_SCHEME_STORAGE_KEY, pref)
    }
  } catch {
    // 站点数据被禁用时忽略：界面仍能临时切换。
  }
}

export function applyPreferenceToDocument(
  pref: ColorSchemePreference,
  root: Document = document,
): void {
  const meta = root.querySelector('meta[name="color-scheme"]')
  meta?.setAttribute('content', preferenceToMetaContent(pref))
}

/** 把偏好解析成当前实际渲染的配色，用于设置页显示「系统（当前为深色）」这类文案。 */
export function resolveScheme(
  pref: ColorSchemePreference,
  systemPrefersDark: boolean,
): 'light' | 'dark' {
  if (pref === 'light' || pref === 'dark') return pref
  return systemPrefersDark ? 'dark' : 'light'
}
