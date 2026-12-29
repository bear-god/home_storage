import { useCallback, useEffect, useRef, useState } from 'react'
import { ApiError, listFiles } from '../api/client'
import type { FileItem } from '../api/types'
import { userMessage } from '../utils/errors'

/**
 * 时间线 / 回收站的分页加载。
 *
 * 游标是不透明串（#10），前端只负责原样回传，不解析它。
 * 回收站没有游标（服务端不分页，返回前 N 条），第一次加载后 `hasMore` 就是 false。
 *
 * `version` 变化时（有新上传完成）重新拉第一页；本地删除/恢复则通过
 * `removeLocal` 直接从列表里摘掉，不打断用户当前滚动位置。
 */
export function useTimeline(deleted: boolean, version = 0) {
  const [items, setItems] = useState<FileItem[]>([])
  const [cursor, setCursor] = useState<string | null>(null)
  const [hasMore, setHasMore] = useState(true)
  const [loading, setLoading] = useState(true)
  const [loadingMore, setLoadingMore] = useState(false)
  const [error, setError] = useState<string | null>(null)
  // 切换「时间线 / 回收站」或刷新时，晚到的响应不能污染当前列表。
  const generation = useRef(0)
  // 只对「当前这一代」去重。旧一代的请求在途时，新一代（切换标签页、
  // StrictMode 重放 effect）仍必须能发起，否则列表会永远停在加载中。
  const inFlightGeneration = useRef<number | null>(null)

  const fetchPage = useCallback(
    async (nextCursor: string | null, replace: boolean) => {
      const current = generation.current
      if (inFlightGeneration.current === current) return
      inFlightGeneration.current = current
      if (replace) setLoading(true)
      else setLoadingMore(true)
      setError(null)
      try {
        const page = await listFiles({
          cursor: nextCursor,
          deleted,
          limit: deleted ? 200 : 60,
        })
        if (current !== generation.current) return
        setItems((prev) => (replace ? page.items : [...prev, ...page.items]))
        setCursor(page.next_cursor)
        setHasMore(Boolean(page.next_cursor))
      } catch (cause: unknown) {
        if (current !== generation.current) return
        if (cause instanceof ApiError && cause.status === 401) return
        setError(userMessage(cause, '加载失败，请稍后重试'))
      } finally {
        if (inFlightGeneration.current === current) {
          inFlightGeneration.current = null
        }
        if (current === generation.current) {
          setLoading(false)
          setLoadingMore(false)
        }
      }
    },
    [deleted],
  )

  useEffect(() => {
    generation.current += 1
    setItems([])
    setCursor(null)
    setHasMore(true)
    setError(null)
    setLoading(true)
    setLoadingMore(false)
    void fetchPage(null, true)
  }, [fetchPage, version])

  const loadMore = useCallback(() => {
    if (!hasMore || loading || loadingMore) return
    if (inFlightGeneration.current === generation.current) return
    void fetchPage(cursor, false)
  }, [cursor, hasMore, loading, loadingMore, fetchPage])

  const reload = useCallback(() => {
    generation.current += 1
    setItems([])
    setCursor(null)
    setHasMore(true)
    setError(null)
    setLoadingMore(false)
    void fetchPage(null, true)
  }, [fetchPage])

  const retry = useCallback(() => {
    if (items.length === 0) {
      reload()
    } else if (hasMore) {
      loadMore()
    }
  }, [items.length, hasMore, reload, loadMore])

  const removeLocal = useCallback((ids: Iterable<string>) => {
    const idSet = new Set(ids)
    if (idSet.size === 0) return
    setItems((prev) => prev.filter((item) => !idSet.has(item.id)))
  }, [])

  return {
    items,
    loading,
    loadingMore,
    hasMore,
    error,
    loadMore,
    reload,
    retry,
    removeLocal,
  }
}
