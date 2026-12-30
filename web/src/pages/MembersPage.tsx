import { useCallback, useEffect, useId, useState } from 'react'
import type { FormEvent } from 'react'
import {
  Ban,
  CheckCircle2,
  KeyRound,
  LogOut,
  RefreshCw,
  ShieldCheck,
  UserPlus,
  Users,
} from 'lucide-react'
import {
  ApiError,
  createMember,
  listMembers,
  revokeMemberSessions,
  updateMember,
} from '../api/client'
import type { Member, MemberInfo, Role } from '../api/types'
import { Avatar } from '../components/Avatar'
import { ConfirmDialog } from '../components/ConfirmDialog'
import { Dialog } from '../components/Dialog'
import { EmptyState } from '../components/EmptyState'
import { PasswordInput } from '../components/PasswordInput'
import { Spinner } from '../components/Spinner'
import { useToast } from '../components/Toast'
import { cn } from '../utils/cn'
import { userMessage } from '../utils/errors'
import {
  assignableRoles,
  canAssignRole,
  canChangeRole,
  canManageTarget,
  canRevokeSessions,
  roleLabel,
} from '../utils/roles'

interface Props {
  member: Member
  onChanged: () => void
  onSignOut: () => Promise<void>
}

interface ConfirmState {
  title: string
  description: string
  confirmLabel: string
  tone: 'default' | 'danger'
  action: () => Promise<void>
}

export default function MembersPage({ member, onChanged, onSignOut }: Props) {
  const toast = useToast()
  const [members, setMembers] = useState<MemberInfo[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [busyId, setBusyId] = useState<string | null>(null)
  const [confirm, setConfirm] = useState<ConfirmState | null>(null)

  const [createOpen, setCreateOpen] = useState(false)
  const [resetTarget, setResetTarget] = useState<MemberInfo | null>(null)

  const load = useCallback(async () => {
    setLoading(true)
    setError(null)
    try {
      const response = await listMembers()
      setMembers(response.items)
    } catch (cause) {
      if (cause instanceof ApiError && cause.status === 401) return
      setError(userMessage(cause, '暂时没能读取家人账号，请稍后重试'))
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    void load()
  }, [load])

  function replaceMember(updated: MemberInfo) {
    setMembers((prev) =>
      prev.map((entry) => (entry.id === updated.id ? updated : entry)),
    )
  }

  async function enableMember(target: MemberInfo) {
    if (busyId) return
    setBusyId(target.id)
    try {
      const updated = await updateMember(target.id, { disabled: false })
      replaceMember(updated)
      toast.success(`已启用账号「${target.username}」`)
      onChanged()
    } catch (cause) {
      toast.error('没能启用账号', userMessage(cause, '请稍后重试'))
    } finally {
      setBusyId(null)
    }
  }

  function requestDisable(target: MemberInfo) {
    const self = target.id === member.id
    setConfirm({
      title: '停用账号？',
      description: self
        ? `「${target.username}」是你当前使用的账号。停用后会马上退出登录，而且不能再登录。`
        : `停用后「${target.username}」会马上退出登录，而且不能再登录。`,
      confirmLabel: '停用',
      tone: 'danger',
      action: async () => {
        try {
          const updated = await updateMember(target.id, { disabled: true })
          replaceMember(updated)
          setConfirm(null)
          onChanged()
          if (self) {
            await onSignOut()
          } else {
            toast.success(`已停用账号「${target.username}」`)
          }
        } catch (cause) {
          throw cause
        }
      },
    })
  }

  async function changeRole(target: MemberInfo, nextRole: Role) {
    if (busyId) return
    if (
      !canChangeRole(member.role, target.role) ||
      !canAssignRole(member.role, nextRole)
    ) {
      return
    }
    setBusyId(target.id)
    try {
      const updated = await updateMember(target.id, { role: nextRole })
      replaceMember(updated)
      toast.success(`已将「${target.username}」设为${roleLabel(nextRole)}`)
      onChanged()
    } catch (cause) {
      toast.error('没能修改角色', userMessage(cause, '请稍后重试'))
    } finally {
      setBusyId(null)
    }
  }

  function requestRevokeSessions(target: MemberInfo) {
    const self = target.id === member.id
    setConfirm({
      title: self ? '退出其它设备？' : `让「${target.username}」退出登录？`,
      description: self
        ? '除了当前设备，其它已登录的设备都会退出，需要重新登录。'
        : `「${target.username}」在所有设备上的登录状态都会失效，需要重新登录。`,
      confirmLabel: self ? '退出其它设备' : '退出所有设备',
      tone: 'default',
      action: async () => {
        try {
          const result = await revokeMemberSessions(target.id)
          setConfirm(null)
          if (result.revoked > 0) {
            toast.success(
              self ? '已退出其它设备' : `已让「${target.username}」退出登录`,
              `已退出 ${result.revoked} 次登录`,
            )
          } else {
            toast.info('无需操作', '当前没有需要退出的登录')
          }
        } catch (cause) {
          throw cause
        }
      },
    })
  }

  return (
    <div className="space-y-5">
      <header className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight text-ink">家人</h1>
          <p className="mt-1 text-sm text-ink-muted">
            管理家人的账号、密码和登录状态
            {loading ? '' : ` · 共 ${members.length} 位`}
          </p>
        </div>
        <button
          type="button"
          className="btn btn-primary"
          onClick={() => setCreateOpen(true)}
        >
          <UserPlus aria-hidden="true" className="size-4" />
          添加家人
        </button>
      </header>

      {error ? (
        <div
          role="alert"
          className="flex flex-wrap items-center justify-between gap-2 rounded-xl bg-danger-soft px-3 py-2.5 text-sm text-danger-soft-ink"
        >
          <span>{error}</span>
          <button type="button" className="btn btn-sm btn-secondary" onClick={() => void load()}>
            <RefreshCw aria-hidden="true" className="size-3.5" />
            重试
          </button>
        </div>
      ) : null}

      {loading ? (
        <ul className="space-y-2.5" aria-busy="true">
          <p className="visually-hidden">正在加载家人列表</p>
          {Array.from({ length: 3 }, (_, index) => (
            <li
              key={index}
              aria-hidden="true"
              className="h-[76px] animate-pulse rounded-2xl bg-surface-2"
            />
          ))}
        </ul>
      ) : !error && members.length === 0 ? (
        <EmptyState
          icon={Users}
          title="还没有家人账号"
          description="添加家人的账号，大家就可以一起看照片和视频了。"
          action={
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => setCreateOpen(true)}
            >
              <UserPlus aria-hidden="true" className="size-4" />
              添加家人
            </button>
          }
        />
      ) : (
        <ul className="space-y-2.5">
          {members.map((entry) => {
            const self = entry.id === member.id
            const rowBusy = busyId === entry.id
            const manageable = canManageTarget(member.role, entry.role)
            const revocable = canRevokeSessions(member.role, entry.role, self)
            const roleChangeable = canChangeRole(member.role, entry.role)
            const nextRole: Role = entry.role === 'admin' ? 'user' : 'admin'
            return (
              <li
                key={entry.id}
                className={cn(
                  'card flex flex-wrap items-center justify-between gap-3 p-4',
                  entry.disabled && 'opacity-70',
                )}
              >
                <div className="flex min-w-0 items-center gap-3">
                  <Avatar name={entry.username} className="size-10" />
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <p className="truncate text-sm font-semibold text-ink">
                        {entry.username}
                      </p>
                      {self ? (
                        <span className="rounded-full bg-surface-2 px-2 py-0.5 text-[11px] font-medium text-ink-muted">
                          当前账号
                        </span>
                      ) : null}
                      {entry.role === 'user' ? (
                        <span className="rounded-full bg-surface-2 px-2 py-0.5 text-[11px] font-medium text-ink-muted">
                          {roleLabel(entry.role)}
                        </span>
                      ) : (
                        <span
                          className={cn(
                            'inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium',
                            entry.role === 'root'
                              ? 'bg-accent-soft text-accent-soft-ink'
                              : 'bg-warn-soft text-warn-soft-ink',
                          )}
                        >
                          <ShieldCheck aria-hidden="true" className="size-3" />
                          {roleLabel(entry.role)}
                        </span>
                      )}
                      {entry.disabled ? (
                        <span className="rounded-full bg-danger-soft px-2 py-0.5 text-[11px] font-medium text-danger-soft-ink">
                          已停用
                        </span>
                      ) : (
                        <span className="inline-flex items-center gap-1 rounded-full bg-success-soft px-2 py-0.5 text-[11px] font-medium text-success-soft-ink">
                          <CheckCircle2 aria-hidden="true" className="size-3" />
                          正常
                        </span>
                      )}
                    </div>
                    <p className="mt-0.5 text-xs text-ink-muted">
                      {entry.disabled ? '已停用，暂时无法登录' : '可以正常登录'}
                    </p>
                  </div>
                </div>

                <div className="flex flex-wrap items-center gap-1.5">
                  {manageable ? (
                    <>
                      <button
                        type="button"
                        className="btn btn-sm btn-secondary"
                        onClick={() => setResetTarget(entry)}
                        disabled={rowBusy}
                      >
                        <KeyRound aria-hidden="true" className="size-3.5" />
                        重置密码
                      </button>

                      {entry.disabled ? (
                        <button
                          type="button"
                          className="btn btn-sm btn-secondary"
                          onClick={() => void enableMember(entry)}
                          disabled={rowBusy}
                        >
                          {rowBusy ? (
                            <Spinner />
                          ) : (
                            <CheckCircle2 aria-hidden="true" className="size-3.5" />
                          )}
                          启用
                        </button>
                      ) : (
                        <button
                          type="button"
                          className="btn btn-sm btn-danger-ghost"
                          onClick={() => requestDisable(entry)}
                          disabled={rowBusy}
                        >
                          <Ban aria-hidden="true" className="size-3.5" />
                          停用
                        </button>
                      )}

                      {roleChangeable ? (
                        <button
                          type="button"
                          className="btn btn-sm btn-secondary"
                          onClick={() => void changeRole(entry, nextRole)}
                          disabled={rowBusy}
                        >
                          {rowBusy ? (
                            <Spinner />
                          ) : nextRole === 'admin' ? (
                            <ShieldCheck aria-hidden="true" className="size-3.5" />
                          ) : (
                            <Users aria-hidden="true" className="size-3.5" />
                          )}
                          {nextRole === 'admin' ? '设为管理员' : '设为家人'}
                        </button>
                      ) : null}
                    </>
                  ) : null}

                  {revocable ? (
                    <button
                      type="button"
                      className="btn btn-sm btn-secondary"
                      onClick={() => requestRevokeSessions(entry)}
                      disabled={rowBusy}
                    >
                      <LogOut aria-hidden="true" className="size-3.5" />
                      {self ? '退出其它设备' : '退出所有设备'}
                    </button>
                  ) : null}
                </div>
              </li>
            )
          })}
        </ul>
      )}

      <CreateMemberDialog
        open={createOpen}
        actorRole={member.role}
        onClose={() => setCreateOpen(false)}
        onCreated={(created) => {
          setMembers((prev) => [...prev, created])
          setCreateOpen(false)
          toast.success(`已创建账号「${created.username}」`)
          onChanged()
        }}
      />

      <ResetPasswordDialog
        target={resetTarget}
        onClose={() => setResetTarget(null)}
        onDone={(target) => {
          setResetTarget(null)
          toast.success(`已重置「${target.username}」的密码`, '对方需要用新密码重新登录')
        }}
      />

      <ConfirmDialog
        open={confirm !== null}
        title={confirm?.title ?? ''}
        description={confirm?.description}
        confirmLabel={confirm?.confirmLabel}
        tone={confirm?.tone}
        onConfirm={async () => {
          if (confirm) await confirm.action()
        }}
        onClose={() => setConfirm(null)}
      />
    </div>
  )
}

function CreateMemberDialog({
  open,
  actorRole,
  onClose,
  onCreated,
}: {
  open: boolean
  actorRole: Role
  onClose: () => void
  onCreated: (member: MemberInfo) => void
}) {
  const titleId = useId()
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [confirmPassword, setConfirmPassword] = useState('')
  const [role, setRole] = useState<Role>('user')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const roles = assignableRoles(actorRole)

  useEffect(() => {
    if (open) {
      setUsername('')
      setPassword('')
      setConfirmPassword('')
      setRole('user')
      setError(null)
    }
  }, [open])

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const trimmed = username.trim()
    if (!trimmed) {
      setError('请填写用户名')
      return
    }
    if (password.length < 8) {
      setError('密码至少 8 位')
      return
    }
    if (password !== confirmPassword) {
      setError('两次输入的密码不一致')
      return
    }
    setBusy(true)
    setError(null)
    try {
      const roleToCreate = canAssignRole(actorRole, role) ? role : 'user'
      const created = await createMember({
        username: trimmed,
        password,
        role: roleToCreate,
      })
      onCreated(created)
    } catch (cause) {
      setError(userMessage(cause, '创建没有成功，请稍后重试'))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog
      open={open}
      onClose={() => {
        if (!busy) onClose()
      }}
      closeDisabled={busy}
      labelledBy={titleId}
    >
      <form onSubmit={submit} className="space-y-4 p-5 sm:p-6">
        <div>
          <h1 id={titleId} className="text-lg font-semibold text-ink">
            添加家人
          </h1>
          <p className="mt-1 text-sm text-ink-muted">
            为家人创建一个账号，之后就可以用这个用户名和密码登录。
          </p>
        </div>

        <div className="space-y-1.5">
          <label htmlFor="member-username" className="field-label">
            用户名
          </label>
          <input
            id="member-username"
            name="username"
            autoComplete="off"
            autoCapitalize="none"
            spellCheck={false}
            maxLength={64}
            required
            value={username}
            onChange={(event) => setUsername(event.target.value)}
            className="input"
            placeholder="请输入用户名"
          />
        </div>

        <div className="space-y-1.5">
          <label htmlFor="member-password" className="field-label">
            初始密码
          </label>
          <PasswordInput
            id="member-password"
            name="password"
            autoComplete="new-password"
            required
            value={password}
            onChange={(event) => setPassword(event.target.value)}
            aria-describedby="member-password-hint"
            placeholder="至少 8 位"
          />
          <p id="member-password-hint" className="field-hint">
            至少 8 位，创建后请告诉对方。
          </p>
        </div>

        <div className="space-y-1.5">
          <label htmlFor="member-password-confirm" className="field-label">
            确认密码
          </label>
          <PasswordInput
            id="member-password-confirm"
            name="password-confirm"
            autoComplete="new-password"
            required
            value={confirmPassword}
            onChange={(event) => setConfirmPassword(event.target.value)}
          />
        </div>

        {roles.length > 1 ? (
          <fieldset className="space-y-1.5">
            <legend className="field-label">角色</legend>
            <div className="grid gap-2 sm:grid-cols-2">
              {roles.map((option) => {
                const id = `member-role-${option}`
                return (
                  <label
                    key={option}
                    htmlFor={id}
                    className="flex cursor-pointer items-start gap-2.5 rounded-xl border border-line p-3 transition-colors hover:bg-surface-2/60 has-[:checked]:border-accent has-[:checked]:bg-accent-soft/40"
                  >
                    <input
                      id={id}
                      type="radio"
                      name="member-role"
                      value={option}
                      checked={role === option}
                      onChange={() => setRole(option)}
                      className="mt-0.5 size-4 shrink-0"
                    />
                    <span className="min-w-0">
                      <span className="block text-sm font-medium text-ink">
                        {roleLabel(option)}
                      </span>
                      <span className="mt-0.5 block text-xs leading-5 text-ink-muted">
                        {option === 'admin'
                          ? '管理员可以管理家人账号，并清理回收站里的文件。'
                          : '可以上传、浏览和恢复照片和视频。'}
                      </span>
                    </span>
                  </label>
                )
              })}
            </div>
          </fieldset>
        ) : null}

        {error ? (
          <p
            role="alert"
            className="rounded-xl bg-danger-soft px-3 py-2.5 text-sm text-danger-soft-ink"
          >
            {error}
          </p>
        ) : null}

        <div className="flex flex-wrap justify-end gap-2 pt-1">
          <button
            type="button"
            className="btn btn-secondary"
            onClick={onClose}
            disabled={busy}
          >
            取消
          </button>
          <button type="submit" className="btn btn-primary" disabled={busy}>
            {busy ? <Spinner /> : null}
            {busy ? '创建中…' : '创建家人'}
          </button>
        </div>
      </form>
    </Dialog>
  )
}

function ResetPasswordDialog({
  target,
  onClose,
  onDone,
}: {
  target: MemberInfo | null
  onClose: () => void
  onDone: (target: MemberInfo) => void
}) {
  const titleId = useId()
  const [password, setPassword] = useState('')
  const [confirmPassword, setConfirmPassword] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (target) {
      setPassword('')
      setConfirmPassword('')
      setError(null)
    }
  }, [target])

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!target || busy) return
    if (password.length < 8) {
      setError('密码至少 8 位')
      return
    }
    if (password !== confirmPassword) {
      setError('两次输入的密码不一致')
      return
    }
    setBusy(true)
    setError(null)
    try {
      await updateMember(target.id, { password })
      onDone(target)
    } catch (cause) {
      setError(userMessage(cause, '重置没有成功，请稍后重试'))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog
      open={target !== null}
      onClose={() => {
        if (!busy) onClose()
      }}
      closeDisabled={busy}
      labelledBy={titleId}
    >
      {target ? (
        <form onSubmit={submit} className="space-y-4 p-5 sm:p-6">
          <div>
            <h1 id={titleId} className="text-lg font-semibold text-ink">
              重置密码
            </h1>
            <p className="mt-1 text-sm text-ink-muted">
              为「{target.username}」设置新密码。重置后，对方需要用新密码重新登录，已登录的设备也会退出。
            </p>
          </div>

          <div className="space-y-1.5">
            <label htmlFor="reset-password" className="field-label">
              新密码
            </label>
            <PasswordInput
              id="reset-password"
              name="new-password"
              autoComplete="new-password"
              required
              value={password}
              onChange={(event) => setPassword(event.target.value)}
              aria-describedby="reset-password-hint"
              placeholder="至少 8 位"
            />
            <p id="reset-password-hint" className="field-hint">
              至少 8 位。
            </p>
          </div>

          <div className="space-y-1.5">
            <label htmlFor="reset-password-confirm" className="field-label">
              确认新密码
            </label>
            <PasswordInput
              id="reset-password-confirm"
              name="new-password-confirm"
              autoComplete="new-password"
              required
              value={confirmPassword}
              onChange={(event) => setConfirmPassword(event.target.value)}
            />
          </div>

          {error ? (
            <p
              role="alert"
              className="rounded-xl bg-danger-soft px-3 py-2.5 text-sm text-danger-soft-ink"
            >
              {error}
            </p>
          ) : null}

          <div className="flex flex-wrap justify-end gap-2 pt-1">
            <button
              type="button"
              className="btn btn-secondary"
              onClick={onClose}
              disabled={busy}
            >
              取消
            </button>
            <button type="submit" className="btn btn-primary" disabled={busy}>
              {busy ? <Spinner /> : null}
              {busy ? '重置中…' : '重置密码'}
            </button>
          </div>
        </form>
      ) : null}
    </Dialog>
  )
}
