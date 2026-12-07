import { useCallback, useEffect, useState } from 'react'
import { stats } from '../api/client'
import type { Member, Stats } from '../api/types'
import UploadPanel from './UploadPanel'

interface Props {
  member: Member
  onSignOut: () => Promise<void>
}

function formatBytes(bytes: number): string {
  if (bytes <= 0) return '0 B'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  const index = Math.min(
    units.length - 1,
    Math.floor(Math.log(bytes) / Math.log(1024)),
  )
  const value = bytes / 1024 ** index
  return `${value.toFixed(index === 0 ? 0 : 1)} ${units[index]}`
}

export default function HomePage({ member, onSignOut }: Props) {
  const [summary, setSummary] = useState<Stats | null>(null)
  const [message, setMessage] = useState<string | null>(null)

  const refresh = useCallback(() => {
    let cancelled = false
    stats()
      .then((value) => {
        if (!cancelled) setSummary(value)
      })
      .catch(() => {
        if (!cancelled) setMessage('读取统计失败')
      })
    return () => {
      cancelled = true
    }
  }, [])

  useEffect(() => refresh(), [refresh])

  return (
    <main className="mx-auto max-w-2xl space-y-6 p-6">
      <header className="flex items-center justify-between">
        <div>
          <h1 className="text-xl font-semibold text-slate-900">家庭文件服务</h1>
          <p className="text-sm text-slate-500">
            {member.username}
            {member.is_admin ? '（管理员）' : ''}
          </p>
        </div>
        <button
          type="button"
          onClick={() => {
            void onSignOut()
          }}
          className="rounded-lg border border-slate-300 px-3 py-1.5 text-sm text-slate-700"
        >
          退出登录
        </button>
      </header>

      {message ? (
        <p role="alert" className="rounded-lg bg-red-50 px-3 py-2 text-sm text-red-700">
          {message}
        </p>
      ) : null}

      <section className="rounded-2xl bg-white p-6 shadow-sm">
        <h2 className="text-sm font-medium text-slate-500">共享空间</h2>
        {summary ? (
          <dl className="mt-3 grid grid-cols-2 gap-4 text-slate-900 sm:grid-cols-3">
            <div>
              <dt className="text-xs text-slate-500">照片与视频</dt>
              <dd className="text-lg font-semibold">{summary.files}</dd>
            </div>
            <div>
              <dt className="text-xs text-slate-500">占用</dt>
              <dd className="text-lg font-semibold">
                {formatBytes(summary.total_bytes)}
              </dd>
            </div>
            <div>
              <dt className="text-xs text-slate-500">回收站</dt>
              <dd className="text-lg font-semibold">
                {summary.trashed_files} 项 · {formatBytes(summary.trashed_bytes)}
              </dd>
            </div>
          </dl>
        ) : (
          <p className="mt-3 text-sm text-slate-500">正在读取…</p>
        )}
      </section>

      <UploadPanel onUploaded={refresh} />

      <section className="rounded-2xl border border-dashed border-slate-300 p-6 text-center text-sm text-slate-500">
        时间线还在施工中（见 #22，等原型票 #7 定视觉方向）。
      </section>
    </main>
  )
}
