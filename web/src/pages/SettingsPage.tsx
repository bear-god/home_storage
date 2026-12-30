import { useState } from 'react'
import type { FormEvent } from 'react'
import { HardDrive, Image, LogOut, ShieldCheck, Trash2, Users } from 'lucide-react'
import { ApiError, changePassword } from '../api/client'
import type { Member, Stats } from '../api/types'
import { Avatar } from '../components/Avatar'
import { PasswordInput } from '../components/PasswordInput'
import { Spinner } from '../components/Spinner'
import { useToast } from '../components/Toast'
import { useColorScheme } from '../theme/useColorScheme'
import type { ColorSchemePreference } from '../theme/colorScheme'
import { userMessage } from '../utils/errors'
import { formatBytes } from '../utils/format'
import { roleLabel } from '../utils/roles'

interface Props {
  member: Member
  stats: Stats | null
  onSignOut: () => Promise<void>
}

const SCHEME_OPTIONS: Array<{
  value: ColorSchemePreference
  label: string
}> = [
  { value: 'system', label: '跟随系统' },
  { value: 'light', label: '浅色' },
  { value: 'dark', label: '深色' },
]

export default function SettingsPage({ member, stats, onSignOut }: Props) {
  const toast = useToast()
  const colorScheme = useColorScheme()

  const [current, setCurrent] = useState('')
  const [next, setNext] = useState('')
  const [confirm, setConfirm] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [success, setSuccess] = useState<string | null>(null)

  async function submitPassword(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    setError(null)
    setSuccess(null)
    if (!current) {
      setError('请输入当前密码')
      return
    }
    if (next.length < 8) {
      setError('新密码至少 8 位')
      return
    }
    if (next === current) {
      setError('新密码不能与当前密码相同')
      return
    }
    if (next !== confirm) {
      setError('两次输入的新密码不一致')
      return
    }
    setBusy(true)
    try {
      await changePassword({ current, new: next })
      setCurrent('')
      setNext('')
      setConfirm('')
      setSuccess('密码修改成功，其它设备需要重新登录。')
      toast.success('密码已修改', '其它设备需要重新登录')
    } catch (cause) {
      const message =
        cause instanceof ApiError && cause.code === 'invalid_credentials'
          ? '当前密码不正确'
          : userMessage(cause, '修改没有成功，请稍后重试')
      setError(message)
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="mx-auto max-w-3xl space-y-5">
      <header>
        <h1 className="text-2xl font-semibold tracking-tight text-ink">设置</h1>
      </header>

      <section className="card p-5 sm:p-6" aria-labelledby="account-heading">
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div className="flex min-w-0 items-center gap-3">
            <Avatar name={member.username} className="size-11 text-base" />
            <div className="min-w-0">
              <h2 id="account-heading" className="text-base font-semibold text-ink">
                {member.username}
              </h2>
              <p className="mt-0.5 text-sm text-ink-muted">
                {roleLabel(member.role)}
              </p>
            </div>
          </div>
          <button
            type="button"
            className="btn btn-secondary"
            onClick={() => void onSignOut()}
          >
            <LogOut aria-hidden="true" className="size-4" />
            退出登录
          </button>
        </div>
      </section>

      <section className="card p-5 sm:p-6" aria-labelledby="appearance-heading">
        <h2 id="appearance-heading" className="text-base font-semibold text-ink">
          外观
        </h2>
        <fieldset className="mt-4 space-y-2">
          <legend className="visually-hidden">主题</legend>
          {SCHEME_OPTIONS.map((option) => {
            const id = `scheme-${option.value}`
            const checked = colorScheme.preference === option.value
            const label =
              option.value === 'system'
                ? `${option.label}（当前为${colorScheme.resolved === 'dark' ? '深色' : '浅色'}）`
                : option.label
            return (
              <label
                key={option.value}
                htmlFor={id}
                className="flex cursor-pointer items-center gap-3 rounded-xl border border-line p-3 transition-colors hover:bg-surface-2/60 has-[:checked]:border-accent has-[:checked]:bg-accent-soft/40"
              >
                <input
                  id={id}
                  type="radio"
                  name="color-scheme"
                  value={option.value}
                  checked={checked}
                  onChange={() => colorScheme.setPreference(option.value)}
                  className="size-4 shrink-0"
                />
                <span className="min-w-0 text-sm font-medium text-ink">{label}</span>
              </label>
            )
          })}
        </fieldset>
      </section>

      <section className="card p-5 sm:p-6" aria-labelledby="password-heading">
        <h2 id="password-heading" className="text-base font-semibold text-ink">
          修改密码
        </h2>
        <p className="mt-1 text-sm text-ink-muted">
          修改成功后，其它设备上的登录会失效，需要用新密码重新登录；当前设备不受影响。
        </p>

        <form onSubmit={submitPassword} className="mt-4 space-y-4" noValidate>
          <div className="space-y-1.5">
            <label htmlFor="current-password" className="field-label">
              当前密码
            </label>
            <PasswordInput
              id="current-password"
              name="current-password"
              autoComplete="current-password"
              required
              value={current}
              onChange={(event) => setCurrent(event.target.value)}
            />
          </div>

          <div className="grid gap-4 sm:grid-cols-2">
            <div className="space-y-1.5">
              <label htmlFor="new-password" className="field-label">
                新密码
              </label>
              <PasswordInput
                id="new-password"
                name="new-password"
                autoComplete="new-password"
                required
                value={next}
                onChange={(event) => setNext(event.target.value)}
                aria-describedby="new-password-hint"
                placeholder="至少 8 位"
              />
              <p id="new-password-hint" className="field-hint">
                至少 8 位。
              </p>
            </div>
            <div className="space-y-1.5">
              <label htmlFor="confirm-new-password" className="field-label">
                确认新密码
              </label>
              <PasswordInput
                id="confirm-new-password"
                name="confirm-new-password"
                autoComplete="new-password"
                required
                value={confirm}
                onChange={(event) => setConfirm(event.target.value)}
              />
            </div>
          </div>

          {error ? (
            <p
              role="alert"
              className="rounded-xl bg-danger-soft px-3 py-2.5 text-sm text-danger-soft-ink"
            >
              {error}
            </p>
          ) : null}
          {success ? (
            <p
              role="status"
              className="rounded-xl bg-success-soft px-3 py-2.5 text-sm text-success-soft-ink"
            >
              {success}
            </p>
          ) : null}

          <div className="flex justify-end">
            <button type="submit" className="btn btn-primary" disabled={busy}>
              {busy ? <Spinner /> : <ShieldCheck aria-hidden="true" className="size-4" />}
              {busy ? '修改中…' : '修改密码'}
            </button>
          </div>
        </form>
      </section>

      <section className="card p-5 sm:p-6" aria-labelledby="storage-heading">
        <h2 id="storage-heading" className="text-base font-semibold text-ink">
          空间使用情况
        </h2>
        <p className="mt-1 text-sm text-ink-muted">
          全家人共用一个空间。删除的照片和视频会在回收站保留 30 天，之后自动清理。
        </p>
        {stats ? (
          <dl className="mt-4 grid grid-cols-2 gap-3 sm:grid-cols-4">
            <StatTile
              icon={Image}
              label="照片和视频"
              value={`${stats.files} 个`}
            />
            <StatTile
              icon={HardDrive}
              label="占用空间"
              value={formatBytes(stats.total_bytes)}
            />
            <StatTile
              icon={Trash2}
              label="回收站"
              value={`${stats.trashed_files} 项`}
              hint={stats.trashed_bytes > 0 ? formatBytes(stats.trashed_bytes) : undefined}
            />
            <StatTile icon={Users} label="家人" value={`${stats.members} 位`} />
          </dl>
        ) : (
          <p className="mt-4 text-sm text-ink-muted">正在读取…</p>
        )}
      </section>
    </div>
  )
}

function StatTile({
  icon: Icon,
  label,
  value,
  hint,
}: {
  icon: typeof Image
  label: string
  value: string
  hint?: string
}) {
  return (
    <div className="rounded-xl bg-surface-2/70 p-4">
      <dt className="flex items-center gap-1.5 text-xs text-ink-muted">
        <Icon aria-hidden="true" className="size-3.5" />
        {label}
      </dt>
      <dd className="mt-1.5 text-lg font-semibold tracking-tight text-ink">
        {value}
        {hint ? (
          <span className="ml-1.5 text-xs font-normal text-ink-muted">{hint}</span>
        ) : null}
      </dd>
    </div>
  )
}
