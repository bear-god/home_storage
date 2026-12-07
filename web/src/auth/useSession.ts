import { useCallback, useEffect, useState } from 'react'
import { ApiError, login as loginApi, logout as logoutApi, me } from '../api/client'
import type { Member } from '../api/types'

export interface Session {
  loading: boolean
  member: Member | null
  /** 只有「连不上服务器」这类真错误才进这里；401 不算错误。 */
  error: string | null
  signIn: (username: string, password: string) => Promise<void>
  signOut: () => Promise<void>
}

/**
 * 登录态。
 *
 * cookie 是 HttpOnly 的（#10），前端读不到它，所以「我登录了吗」只能靠
 * `GET /api/auth/me` 问一次服务端。
 */
export function useSession(): Session {
  const [member, setMember] = useState<Member | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false

    me()
      .then((value) => {
        if (!cancelled) setMember(value)
      })
      .catch((cause: unknown) => {
        if (cancelled) return
        // 401 表示「还没登录」，是正常状态，不该显示成错误。
        if (cause instanceof ApiError && cause.status === 401) {
          setMember(null)
          return
        }
        setError(cause instanceof Error ? cause.message : '无法连接服务器')
      })
      .finally(() => {
        if (!cancelled) setLoading(false)
      })

    return () => {
      cancelled = true
    }
  }, [])

  const signIn = useCallback(async (username: string, password: string) => {
    setError(null)
    const value = await loginApi(username, password)
    setMember(value)
  }, [])

  const signOut = useCallback(async () => {
    try {
      await logoutApi()
    } finally {
      // 即使请求失败也要把本地状态清掉：让用户停留在「已登录」的假象更糟。
      setMember(null)
    }
  }, [])

  return { loading, member, error, signIn, signOut }
}
