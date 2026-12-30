import { useCallback, useState } from 'react'
import { RefreshCw, ShieldAlert, WifiOff } from 'lucide-react'
import { useSession } from './auth/useSession'
import type { Member } from './api/types'
import { AppShell } from './components/AppShell'
import { EmptyState } from './components/EmptyState'
import { FullScreenLoading } from './components/Spinner'
import { ToastProvider } from './components/Toast'
import { useStats } from './hooks/useStats'
import { useHashRoute } from './router/useHashRoute'
import { UploadQueueProvider } from './uploads/UploadQueue'
import { canAccessMembers } from './utils/roles'
import LoginPage from './pages/LoginPage'
import MembersPage from './pages/MembersPage'
import SettingsPage from './pages/SettingsPage'
import TimelinePage from './pages/TimelinePage'
import TrashPage from './pages/TrashPage'
import UploadsPage from './pages/UploadsPage'

export default function App() {
  const session = useSession()

  if (session.loading) {
    return <FullScreenLoading label="正在加载…" />
  }

  if (session.error) {
    return <ConnectionError message={session.error} onRetry={session.retry} />
  }

  if (!session.member) {
    return (
      <LoginPage
        onSignIn={session.signIn}
        flash={session.flash}
        onDismissFlash={session.clearFlash}
      />
    )
  }

  return (
    <ToastProvider>
      <AuthenticatedApp member={session.member} onSignOut={session.signOut} />
    </ToastProvider>
  )
}

function AuthenticatedApp({
  member,
  onSignOut,
}: {
  member: Member
  onSignOut: () => Promise<void>
}) {
  const { route, navigate } = useHashRoute()
  const [statsVersion, setStatsVersion] = useState(0)
  const [timelineVersion, setTimelineVersion] = useState(0)
  const refreshStats = useCallback(() => setStatsVersion((value) => value + 1), [])
  const refreshTimeline = useCallback(
    () => setTimelineVersion((value) => value + 1),
    [],
  )
  const handleUploaded = useCallback(() => {
    refreshTimeline()
    refreshStats()
  }, [refreshStats, refreshTimeline])

  const { stats } = useStats(statsVersion)

  return (
    <UploadQueueProvider onUploaded={handleUploaded}>
      <AppShell member={member} route={route} stats={stats} onSignOut={onSignOut}>
        {route === 'timeline' ? (
          <TimelinePage
            member={member}
            stats={stats}
            version={timelineVersion}
            onChanged={refreshStats}
            onUploadClick={() => navigate('uploads')}
          />
        ) : null}

        {route === 'trash' ? (
          <TrashPage member={member} onChanged={refreshStats} />
        ) : null}

        {route === 'uploads' ? <UploadsPage /> : null}

        {route === 'members' ? (
          canAccessMembers(member.role) ? (
            <MembersPage
              member={member}
              onChanged={refreshStats}
              onSignOut={onSignOut}
            />
          ) : (
            <ForbiddenPage />
          )
        ) : null}

        {route === 'settings' ? (
          <SettingsPage member={member} stats={stats} onSignOut={onSignOut} />
        ) : null}
      </AppShell>
    </UploadQueueProvider>
  )
}

function ForbiddenPage() {
  return (
    <EmptyState
      icon={ShieldAlert}
      title="这个页面只有管理员能进入"
      description="如需调整家人账号，请让管理员来操作。"
      action={
        <a href="#/timeline" className="btn btn-secondary">
          返回时间线
        </a>
      }
    />
  )
}

function ConnectionError({
  message,
  onRetry,
}: {
  message: string
  onRetry: () => void
}) {
  return (
    <main className="grid min-h-dvh place-content-center bg-canvas p-6">
      <div className="card flex max-w-md flex-col items-center gap-3 p-8 text-center">
        <span className="flex size-12 items-center justify-center rounded-full bg-danger-soft text-danger-soft-ink">
          <WifiOff aria-hidden="true" className="size-6" />
        </span>
        <h1 className="text-lg font-semibold text-ink">暂时无法连接</h1>
        <p className="text-sm leading-6 text-ink-muted">{message}</p>
        <button type="button" className="btn btn-primary mt-1" onClick={onRetry}>
          <RefreshCw aria-hidden="true" className="size-4" />
          重试
        </button>
      </div>
    </main>
  )
}
