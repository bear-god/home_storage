import { useCallback, useEffect, useState } from 'react'
import { stats } from '../api/client'
import type { Member, Stats } from '../api/types'
import TimelinePage from './TimelinePage'
import UploadPanel from './UploadPanel'

interface Props {
  member: Member
  onSignOut: () => Promise<void>
}

type Tab = 'timeline' | 'upload'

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
  const [tab, setTab] = useState<Tab>('timeline')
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
    <main className="mx-auto max-w-3xl space-y-4 p-4 sm:p-6">
      <header className="flex items-center justify-between">
        <div>
          <h1 className="text-lg font-semibold text-slate-900">家庭文件服务</h1>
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

      <section className="rounded-2xl bg-white p-4 shadow-sm">
        {summary ? (
          <dl className="grid grid-cols-3 gap-3 text-slate-900">
            <div>
              <dt className="text-xs text-slate-500">照片与视频</dt>
              <dd className="text-base font-semibold">{summary.files}</dd>
            </div>
            <div>
              <dt className="text-xs text-slate-500">占用</dt>
              <dd className="text-base font-semibold">
                {formatBytes(summary.total_bytes)}
              </dd>
            </div>
            <div>
              <dt className="text-xs text-slate-500">回收站</dt>
              <dd className="text-base font-semibold">{summary.trashed_files} 项</dd>
            </div>
          </dl>
        ) : (
          <p className="text-sm text-slate-500">正在读取…</p>
        )}
      </section>

      <nav className="inline-flex overflow-hidden rounded-lg border border-slate-300 text-sm">
        <button
          type="button"
          onClick={() => setTab('timeline')}
          className={`px-4 py-1.5 ${
            tab === 'timeline' ? 'bg-slate-900 text-white' : 'bg-white text-slate-600'
          }`}
        >
          时间线
        </button>
        <button
          type="button"
          onClick={() => setTab('upload')}
          className={`px-4 py-1.5 ${
            tab === 'upload' ? 'bg-slate-900 text-white' : 'bg-white text-slate-600'
          }`}
        >
          上传
        </button>
      </nav>

      {tab === 'timeline' ? (
        <TimelinePage member={member} onChanged={refresh} />
      ) : (
        <UploadPanel onUploaded={() => refresh()} />
      )}
    </main>
  )
}
