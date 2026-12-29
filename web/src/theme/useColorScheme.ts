import { useCallback, useEffect, useSyncExternalStore } from 'react'
import {
  COLOR_SCHEME_STORAGE_KEY,
  applyPreferenceToDocument,
  readStoredPreference,
  resolveScheme,
  writeStoredPreference,
} from './colorScheme'
import type { ColorSchemePreference } from './colorScheme'

function subscribeSystemPreference(onChange: () => void): () => void {
  const media = window.matchMedia('(prefers-color-scheme: dark)')
  media.addEventListener('change', onChange)
  return () => media.removeEventListener('change', onChange)
}

function systemPrefersDark(): boolean {
  return window.matchMedia('(prefers-color-scheme: dark)').matches
}

function subscribeStorage(onChange: () => void): () => void {
  const handler = (event: StorageEvent) => {
    if (event.key === COLOR_SCHEME_STORAGE_KEY) onChange()
  }
  window.addEventListener('storage', handler)
  return () => window.removeEventListener('storage', handler)
}

export interface ColorSchemeState {
  preference: ColorSchemePreference
  resolved: 'light' | 'dark'
  setPreference: (pref: ColorSchemePreference) => void
}

export function useColorScheme(): ColorSchemeState {
  const preference = useSyncExternalStore(
    subscribeStorage,
    readStoredPreference,
    () => 'system' as const,
  )
  const prefersDark = useSyncExternalStore(
    subscribeSystemPreference,
    systemPrefersDark,
    () => false,
  )

  useEffect(() => {
    applyPreferenceToDocument(preference)
  }, [preference])

  const setPreference = useCallback((pref: ColorSchemePreference) => {
    writeStoredPreference(pref)
    applyPreferenceToDocument(pref)
    // 触发 storage 订阅的组件（包括跨标签页）重新读取。
    window.dispatchEvent(new StorageEvent('storage', { key: COLOR_SCHEME_STORAGE_KEY }))
  }, [])

  return {
    preference,
    resolved: resolveScheme(preference, prefersDark),
    setPreference,
  }
}
