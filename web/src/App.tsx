import { useEffect, useState } from 'react'

/**
 * 骨架阶段的唯一页面：向后端要一次健康检查，证明前后端能通。
 *
 * 它不是最终界面——时间线、上传、详情都在后面的执行票里（#21 / #22），
 * 视觉方向由 #7 的原型票决定。
 */

const API_BASE = import.meta.env.VITE_API_BASE ?? ''

type Status = 'checking' | 'ok' | 'error'

export default function App() {
  const [status, setStatus] = useState<Status>('checking')

  useEffect(() => {
    let cancelled = false

    fetch(`${API_BASE}/api/healthz`, { credentials: 'include' })
      .then((res) => (res.ok ? res.json() : Promise.reject(new Error(String(res.status)))))
      .then(() => {
        if (!cancelled) setStatus('ok')
      })
      .catch(() => {
        if (!cancelled) setStatus('error')
      })

    return () => {
      cancelled = true
    }
  }, [])

  return (
    <main style={{ fontFamily: 'system-ui, sans-serif', padding: '2rem', lineHeight: 1.6 }}>
      <h1>家庭文件服务</h1>
      <p>骨架阶段：这里以后是照片墙。</p>
      <p>
        后端健康检查：<strong>{STATUS_LABEL[status]}</strong>
      </p>
    </main>
  )
}

const STATUS_LABEL: Record<Status, string> = {
  checking: '检查中…',
  ok: '正常',
  error: '连不上后端',
}
