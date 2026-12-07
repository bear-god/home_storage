import { useCallback, useEffect, useRef, useState } from 'react'
import { listFiles } from '../api/client'
import type { FileItem } from '../api/types'

/**
 * 时间线的分页加载。
 *
 * 游标是不透明串（#10），前端只负责原样回传，不解析它。
 * 回收站没有游标（服务端不分页），第一次加载后 `hasMore` 就是 false。
 */
export function useTimeline(deleted: boolean) {
  const [items, setItems] = useState<FileItem[]>([])
  const [cursor, setCursor] = useState<string | null>(null)
  const [hasMore, setHasMore] = useState(true)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const inFlight = useRef(false)
  // 切换「时间线 / 回收站」时，晚到的响应不能污染当前列表。
  const generation = useRef(0)

  const fetchPage = useCallback(
    async (nextCursor: string | null, replace: boolean) => {
      if (inFlight.current) return
      inFlight.current = true
      const current = generation.current
      setLoading(true)
      setError(null)
      try {
        const page = await listFiles({ cursor: nextCursor, deleted })
        if (current !== generation.current) return
        setItems((prev) => (replace ? page.items : [...prev, ...page.items]))
        setCursor(page.next_cursor)
        setHasMore(Boolean(page.next_cursor))
      } catch (cause: unknown) {
        if (current !== generation.current) return
        setError(cause instanceof Error ? cause.message : '加载失败')
      } finally {
        inFlight.current = false
        if (current === generation.current) setLoading(false)
      }
    },
    [deleted],
  )

  useEffect(() => {
    generation.current += 1
    setItems([])
    setCursor(null)
    setHasMore(true)
    setLoading(true)
    void fetchPage(null, true)
    // 依赖里只放 fetchPage：它在 deleted 变化时会重新生成。
  }, [fetchPage])

  const loadMore = useCallback(() => {
    if (inFlight.current || !hasMore) return
    void fetchPage(cursor, false)
  }, [cursor, hasMore, fetchPage])

  const reload = useCallback(() => {
    generation.current += 1
    setItems([])
    setCursor(null)
    setHasMore(true)
    void fetchPage(null, true)
  }, [fetchPage])

  return { items, loading, hasMore, error, loadMore, reload }
}
