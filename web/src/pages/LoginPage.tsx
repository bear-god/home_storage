import { useState } from 'react'
import type { FormEvent } from 'react'
import { Images, Users, Zap } from 'lucide-react'
import { Logo } from '../components/Logo'
import { PasswordInput } from '../components/PasswordInput'
import { Spinner } from '../components/Spinner'
import { userMessage } from '../utils/errors'

interface Props {
  onSignIn: (username: string, password: string) => Promise<void>
  flash?: string | null
  onDismissFlash?: () => void
}

const HIGHLIGHTS = [
  {
    icon: Images,
    title: '方便',
    detail: '打开就能看，想找的照片和视频，一点就到眼前。',
  },
  {
    icon: Zap,
    title: '快速',
    detail: '上传、加载都轻快，大视频也能稳稳送达。',
  },
  {
    icon: Users,
    title: '共享',
    detail: '一处上传，家人同看，把同一份回忆聚在一起。',
  },
]

export default function LoginPage({ onSignIn, flash, onDismissFlash }: Props) {
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [busy, setBusy] = useState(false)
  const [message, setMessage] = useState<string | null>(null)

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    setBusy(true)
    setMessage(null)
    try {
      await onSignIn(username, password)
    } catch (cause: unknown) {
      setMessage(userMessage(cause, '登录没有成功，请稍后重试'))
    } finally {
      setBusy(false)
    }
  }

  return (
    <main className="relative min-h-dvh overflow-hidden bg-canvas">
      <div
        aria-hidden="true"
        className="pointer-events-none absolute -left-32 -top-32 size-[28rem] rounded-full bg-accent-soft opacity-70 blur-3xl"
      />
      <div
        aria-hidden="true"
        className="pointer-events-none absolute -bottom-40 -right-24 size-[30rem] rounded-full bg-warn-soft opacity-60 blur-3xl"
      />

      <div className="relative mx-auto grid min-h-dvh max-w-6xl items-center gap-10 px-5 py-10 sm:px-8 lg:grid-cols-[1.05fr_minmax(0,26rem)] lg:justify-between lg:gap-16">
        <section className="hidden flex-col lg:flex">
          <Logo />
          <h1 className="mt-12 max-w-xl text-4xl font-semibold leading-tight tracking-tight text-ink">
            把家的照片与视频，
            <br />
            安放在一处。
          </h1>
          <p className="mt-5 max-w-lg text-base leading-7 text-ink-muted">
            一家人的朝夕与远方，都值得被温柔收着。原图原样留存，想起时随手翻看，只有家人能看见。
          </p>
          <ul className="mt-10 space-y-5">
            {HIGHLIGHTS.map((item) => (
              <li key={item.title} className="flex items-start gap-3">
                <span className="mt-0.5 flex size-9 shrink-0 items-center justify-center rounded-xl bg-surface text-accent shadow-sm">
                  <item.icon aria-hidden="true" className="size-4.5" />
                </span>
                <div>
                  <p className="text-sm font-medium text-ink">{item.title}</p>
                  <p className="mt-0.5 text-sm leading-6 text-ink-muted">
                    {item.detail}
                  </p>
                </div>
              </li>
            ))}
          </ul>
        </section>

        <section className="mx-auto w-full max-w-md lg:max-w-none">
          <div className="mb-8 flex justify-center lg:hidden">
            <Logo />
          </div>

          <form
            onSubmit={submit}
            className="card space-y-5 p-6 shadow-sm sm:p-8"
            noValidate={false}
          >
            <h2 className="text-xl font-semibold tracking-tight text-ink">
              欢迎回来
            </h2>

            {flash ? (
              <div
                role="status"
                className="flex items-start gap-2 rounded-xl bg-warn-soft px-3 py-2.5 text-sm text-warn-soft-ink"
              >
                <span className="min-w-0 flex-1">{flash}</span>
                {onDismissFlash ? (
                  <button
                    type="button"
                    onClick={onDismissFlash}
                    className="-my-0.5 rounded px-1 text-xs font-medium underline-offset-2 hover:underline"
                  >
                    知道了
                  </button>
                ) : null}
              </div>
            ) : null}

            <div className="space-y-1.5">
              <label htmlFor="login-username" className="field-label">
                用户名
              </label>
              <input
                id="login-username"
                name="username"
                autoComplete="username"
                autoCapitalize="none"
                spellCheck={false}
                required
                autoFocus
                value={username}
                onChange={(event) => setUsername(event.target.value)}
                className="input"
                placeholder="请输入用户名"
              />
            </div>

            <div className="space-y-1.5">
              <label htmlFor="login-password" className="field-label">
                密码
              </label>
              <PasswordInput
                id="login-password"
                name="password"
                autoComplete="current-password"
                required
                value={password}
                onChange={(event) => setPassword(event.target.value)}
              />
            </div>

            {message ? (
              <p
                role="alert"
                className="rounded-xl bg-danger-soft px-3 py-2.5 text-sm text-danger-soft-ink"
              >
                {message}
              </p>
            ) : null}

            <button
              type="submit"
              disabled={busy}
              aria-busy={busy}
              className="btn btn-primary btn-lg w-full"
            >
              {busy ? <Spinner /> : null}
              {busy ? '登录中…' : '登录'}
            </button>

            <p className="text-center text-xs leading-5 text-ink-subtle">
              还没有账号？请让家庭管理员帮你开通。
            </p>
          </form>
        </section>
      </div>
    </main>
  )
}
