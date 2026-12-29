import { useCallback, useEffect, useRef, useState } from 'react'
import {
  ApiError,
  login as loginApi,
  logout as logoutApi,
  me,
  setUnauthorizedListener,
} from '../api/client'
import type { Member } from '../api/types'
import { userMessage } from '../utils/errors'

export interface Session {
  loading: boolean
  member: Member | null
  /** 只有「连不上服务器」这类真错误才进这里；401 不算错误。 */
  error: string | null
  /** 登录页展示的一次性提示，例如「登录已过期，请重新登录」。 */
  flash: string | null
  signIn: (username: string, password: string) => Promise<void>
  signOut: () => Promise<void>
  retry: () => void
  clearFlash: () => void
}

/**
 * 登录态。
 *
 * cookie 是 HttpOnly 的（#10），前端读不到它，所以「我登录了吗」只能靠
 * `GET /api/auth/me` 问一次服务端。会话过期或被管理员撤销时，任何接口的
 * 401 都会通过 `setUnauthorizedListener` 把界面退回登录页。
 */
export function useSession(): Session {
  const [member, setMember] = useState<Member | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [flash, setFlash] = useState<string | null>(null)
  const [attempt, setAttempt] = useState(0)
  const memberRef = useRef<Member | null>(member)
  memberRef.current = member

  useEffect(() => {
    let cancelled = false
    setLoading(true)
    setError(null)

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
        setError(userMessage(cause, '暂时无法连接，请稍后重试'))
      })
      .finally(() => {
        if (!cancelled) setLoading(false)
      })

    return () => {
      cancelled = true
    }
  }, [attempt])

  useEffect(() => {
    return setUnauthorizedListener(() => {
      if (memberRef.current) {
        setFlash('登录已过期，请重新登录')
      }
      setMember(null)
    })
  }, [])

  const signIn = useCallback(async (username: string, password: string) => {
    setError(null)
    setFlash(null)
    const value = await loginApi(username, password)
    setMember(value)
  }, [])

  const signOut = useCallback(async () => {
    setFlash(null)
    try {
      await logoutApi()
    } catch {
      // 即使请求失败也要把本地状态清掉：停在「已登录」的假象更糟。
    } finally {
      setMember(null)
    }
  }, [])

  const retry = useCallback(() => {
    setAttempt((value) => value + 1)
  }, [])

  const clearFlash = useCallback(() => setFlash(null), [])

  return { loading, member, error, flash, signIn, signOut, retry, clearFlash }
}
