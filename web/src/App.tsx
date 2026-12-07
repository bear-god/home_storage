import { useSession } from './auth/useSession'
import HomePage from './pages/HomePage'
import LoginPage from './pages/LoginPage'

export default function App() {
  const session = useSession()

  if (session.loading) {
    return (
      <main className="flex min-h-screen items-center justify-center text-slate-500">
        正在检查登录状态…
      </main>
    )
  }

  if (session.error) {
    return (
      <main className="flex min-h-screen flex-col items-center justify-center gap-2 p-6 text-center">
        <p className="font-medium text-slate-900">连不上服务器</p>
        <p className="text-sm text-slate-500">{session.error}</p>
      </main>
    )
  }

  if (!session.member) {
    return <LoginPage onSignIn={session.signIn} />
  }

  return <HomePage member={session.member} onSignOut={session.signOut} />
}
