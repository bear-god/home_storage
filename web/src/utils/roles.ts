import type { Role } from '../api/types'

const MANAGER_ROLES: Role[] = ['root', 'admin']

const ASSIGNABLE_BY: Record<Role, Role[]> = {
  root: ['admin', 'user'],
  admin: ['user'],
  user: [],
}

/** 展示用的角色名称。 */
export function roleLabel(role: Role): string {
  switch (role) {
    case 'root':
      return '超级管理员'
    case 'admin':
      return '管理员'
    case 'user':
      return '家人'
  }
}

/** 只有超级管理员和管理员可以进入「家人」页面。 */
export function canAccessMembers(role: Role): boolean {
  return MANAGER_ROLES.includes(role)
}

/** 只有超级管理员和管理员可以彻底删除回收站内容。 */
export function canPurgeTrash(role: Role): boolean {
  return canAccessMembers(role)
}

/**
 * 操作者能否管理目标账号（改密、停用/启用、切换角色等）。
 * 超级管理员可管理管理员和普通家人（不能管理自己）；管理员只能管理普通家人。
 */
export function canManageTarget(actor: Role, target: Role): boolean {
  return ASSIGNABLE_BY[actor].includes(target)
}

/** 操作者能够分配的角色（永远不能分配超级管理员）。 */
export function assignableRoles(actor: Role): Role[] {
  return ASSIGNABLE_BY[actor]
}

/** 操作者能否把角色设为指定值。 */
export function canAssignRole(actor: Role, role: Role): boolean {
  if (role === 'root') return false
  return ASSIGNABLE_BY[actor].includes(role)
}

/** 只有超级管理员可以调整他人角色（管理员/家人之间切换，且目标不是超级管理员）。 */
export function canChangeRole(actor: Role, target: Role): boolean {
  return actor === 'root' && canManageTarget(actor, target)
}

/**
 * 操作者能否让目标账号的会话失效。
 * 管理员及超级管理员可以退出自己的其它设备；退出他人会话遵循管理层级，普通家人不可操作。
 */
export function canRevokeSessions(
  actor: Role,
  target: Role,
  isSelf: boolean,
): boolean {
  if (actor === 'user') return false
  if (isSelf) return true
  return canManageTarget(actor, target)
}
