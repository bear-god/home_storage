import { useEffect } from 'react'
import type { MouseEvent, ReactNode } from 'react'
import {
  HardDrive,
  Images,
  LogOut,
  Settings,
  Trash2,
  UploadCloud,
  Users,
} from 'lucide-react'
import type { LucideIcon } from 'lucide-react'
import type { Member, Stats } from '../api/types'
import { useUploadQueue } from '../uploads/UploadQueue'
import { isActiveState, isPendingState } from '../uploads/queueModel'
import { aggregateProgress } from '../uploads/plan'
import type { RouteName } from '../router/useHashRoute'
import { routeHref } from '../router/useHashRoute'
import { cn } from '../utils/cn'
import { formatBytes } from '../utils/format'
import { canAccessMembers, roleLabel } from '../utils/roles'
import { Avatar } from './Avatar'
import { Logo } from './Logo'

interface NavEntry {
  route: RouteName
  label: string
  icon: LucideIcon
}

const NAV: NavEntry[] = [
  { route: 'timeline', label: '时间线', icon: Images },
  { route: 'trash', label: '回收站', icon: Trash2 },
  { route: 'uploads', label: '上传', icon: UploadCloud },
  { route: 'members', label: '家人', icon: Users },
  { route: 'settings', label: '设置', icon: Settings },
]

interface AppShellProps {
  member: Member
  route: RouteName
  stats: Stats | null
  onSignOut: () => Promise<void>
  children: ReactNode
}

export function AppShell({
  member,
  route,
  stats,
  onSignOut,
  children,
}: AppShellProps) {
  const queue = useUploadQueue()
  const navItems = NAV.filter((entry) =>
    entry.route === 'members' ? canAccessMembers(member.role) : true,
  )

  const pendingItems = queue.items.filter((item) => isPendingState(item.state))
  const activeCount = queue.items.filter((item) => isActiveState(item.state)).length
  const overall = aggregateProgress(
    pendingItems.map((item) => ({ loaded: item.loaded, total: item.file.size })),
  )
  const pendingCount = pendingItems.length
  const uploadBadge =
    pendingCount > 0
      ? activeCount > 0
        ? `${Math.round(overall.ratio * 100)}%`
        : '暂停中'
      : null

  const currentLabel =
    navItems.find((entry) => entry.route === route)?.label ?? '时间线'

  useEffect(() => {
    document.title = `${currentLabel} · 家庭文件服务`
  }, [currentLabel])

  useEffect(() => {
    window.scrollTo(0, 0)
  }, [route])

  function skipToContent(event: MouseEvent<HTMLAnchorElement>) {
    event.preventDefault()
    const target = document.getElementById('main-content')
    if (target) {
      target.focus()
      target.scrollIntoView()
    }
  }

  return (
    <div className="min-h-dvh bg-canvas lg:grid lg:grid-cols-[16rem_minmax(0,1fr)]">
      <a href="#main-content" onClick={skipToContent} className="skip-link">
        跳到主要内容
      </a>

      <aside className="sticky top-0 hidden h-dvh flex-col border-r border-line bg-surface/60 px-3 py-5 lg:flex">
        <a
          href={routeHref('timeline')}
          className="mb-6 rounded-xl px-2 py-1"
          aria-label="家庭文件服务，回到时间线"
        >
          <Logo />
        </a>

        <nav aria-label="主导航" className="flex-1 space-y-1">
          {navItems.map((entry) => {
            const active = entry.route === route
            const Icon = entry.icon
            return (
              <a
                key={entry.route}
                href={routeHref(entry.route)}
                aria-current={active ? 'page' : undefined}
                className="nav-item"
              >
                <Icon aria-hidden="true" className="size-4.5 shrink-0" />
                <span className="flex-1">{entry.label}</span>
                {entry.route === 'uploads' && uploadBadge ? (
                  <span className="rounded-full bg-accent-soft px-2 py-0.5 text-[11px] font-medium text-accent-soft-ink">
                    {uploadBadge}
                  </span>
                ) : null}
              </a>
            )
          })}
        </nav>

        <div className="space-y-2.5 pt-4">
          <div className="rounded-xl border border-line bg-surface p-3">
            <div className="flex items-center justify-between text-xs text-ink-muted">
              <span>家庭空间</span>
              <HardDrive aria-hidden="true" className="size-3.5" />
            </div>
            <p className="mt-1.5 text-sm font-semibold text-ink">
              {stats ? `${stats.files} 个照片和视频` : '—'}
            </p>
            <p className="mt-0.5 text-xs text-ink-muted">
              {stats ? `占用 ${formatBytes(stats.total_bytes)}` : '正在读取…'}
            </p>
            {stats && stats.trashed_files > 0 ? (
              <p className="mt-1 text-[11px] text-ink-subtle">
                回收站 {stats.trashed_files} 项 · {formatBytes(stats.trashed_bytes)}
              </p>
            ) : null}
          </div>

          <div className="flex items-center gap-2.5 rounded-xl px-1.5 py-1.5">
            <Avatar name={member.username} />
            <div className="min-w-0 flex-1">
              <p className="truncate text-sm font-medium text-ink">
                {member.username}
              </p>
              <p className="text-xs text-ink-muted">
                {roleLabel(member.role)}
              </p>
            </div>
            <button
              type="button"
              onClick={() => void onSignOut()}
              aria-label="退出登录"
              className="btn btn-icon btn-ghost"
            >
              <LogOut aria-hidden="true" className="size-4" />
            </button>
          </div>
        </div>
      </aside>

      <div className="flex min-h-dvh min-w-0 flex-col">
        <header className="sticky top-0 z-40 flex h-14 shrink-0 items-center justify-between gap-3 border-b border-line bg-canvas/85 px-4 backdrop-blur-md lg:hidden">
          <a
            href={routeHref('timeline')}
            className="rounded-xl"
            aria-label="家庭文件服务，回到时间线"
          >
            <Logo />
          </a>
          <div className="flex items-center gap-2">
            {uploadBadge ? (
              <a
                href={routeHref('uploads')}
                className="inline-flex min-h-8 items-center gap-1.5 rounded-full bg-accent-soft px-2.5 py-1 text-xs font-medium text-accent-soft-ink"
              >
                <UploadCloud aria-hidden="true" className="size-3.5" />
                {uploadBadge}
              </a>
            ) : null}
            <a
              href={routeHref('settings')}
              aria-label="设置"
              className="rounded-full"
            >
              <Avatar name={member.username} className="size-9" />
            </a>
          </div>
        </header>

        <main
          id="main-content"
          tabIndex={-1}
          className="mx-auto w-full max-w-7xl flex-1 px-4 pb-24 pt-5 outline-none sm:px-6 lg:px-8 lg:pb-10 lg:pt-8"
        >
          {children}
        </main>
      </div>

      <nav
        aria-label="主导航"
        className="fixed inset-x-0 bottom-0 z-40 border-t border-line bg-surface/90 px-1 pt-1 backdrop-blur-md lg:hidden"
        style={{ paddingBottom: 'max(0.25rem, env(safe-area-inset-bottom, 0px))' }}
      >
        <ul
          className="grid"
          style={{
            gridTemplateColumns: `repeat(${navItems.length}, minmax(0, 1fr))`,
          }}
        >
          {navItems.map((entry) => {
            const active = entry.route === route
            const Icon = entry.icon
            return (
              <li key={entry.route}>
                <a
                  href={routeHref(entry.route)}
                  aria-current={active ? 'page' : undefined}
                  className={cn(
                    'flex min-h-12 flex-col items-center justify-center gap-0.5 rounded-xl px-1 py-1 text-[11px] font-medium transition-colors',
                    active
                      ? 'bg-accent-soft text-accent-soft-ink'
                      : 'text-ink-muted hover:text-ink',
                  )}
                >
                  <span className="relative">
                    <Icon aria-hidden="true" className="size-5" />
                    {entry.route === 'uploads' && pendingCount > 0 ? (
                      <span
                        aria-hidden="true"
                        className="absolute -right-2 -top-1 inline-flex min-w-4 items-center justify-center rounded-full bg-accent px-1 text-[10px] font-semibold leading-4 text-accent-fg"
                      >
                        {activeCount > 0 ? activeCount : pendingCount}
                      </span>
                    ) : null}
                  </span>
                  <span>{entry.label}</span>
                </a>
              </li>
            )
          })}
        </ul>
      </nav>
    </div>
  )
}
