import { useCallback, useEffect, useState } from 'react'
import { ApiError, stats as fetchStats } from '../api/client'
import type { Stats } from '../api/types'
import { userMessage } from '../utils/errors'

/** 读取 /api/stats；`version` 变化（上传完成、删除、成员变更）时自动刷新。 */
export function useStats(version: number): {
  stats: Stats | null
  loading: boolean
  error: string | null
  reload: () => void
} {
  const [data, setData] = useState<Stats | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [reloadKey, setReloadKey] = useState(0)

  useEffect(() => {
    let cancelled = false
    setLoading(true)
    fetchStats()
      .then((value) => {
        if (cancelled) return
        setData(value)
        setError(null)
      })
      .catch((cause: unknown) => {
        if (cancelled) return
        if (cause instanceof ApiError && cause.status === 401) return
        setError(userMessage(cause, '暂时无法读取空间使用情况'))
      })
      .finally(() => {
        if (!cancelled) setLoading(false)
      })
    return () => {
      cancelled = true
    }
  }, [version, reloadKey])

  const reload = useCallback(() => setReloadKey((value) => value + 1), [])

  return { stats: data, loading, error, reload }
}
