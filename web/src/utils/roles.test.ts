import { describe, expect, it } from 'vitest'
import type { Role } from '../api/types'
import {
  assignableRoles,
  canAccessMembers,
  canAssignRole,
  canChangeRole,
  canManageTarget,
  canPurgeTrash,
  canRevokeSessions,
  roleLabel,
} from './roles'

const ALL_ROLES: Role[] = ['root', 'admin', 'user']

describe('roleLabel', () => {
  it('返回中文角色名称', () => {
    expect(roleLabel('root')).toBe('超级管理员')
    expect(roleLabel('admin')).toBe('管理员')
    expect(roleLabel('user')).toBe('家人')
  })
})

describe('页面与回收站权限', () => {
  it('只有超级管理员和管理员能进入家人页面', () => {
    expect(ALL_ROLES.filter(canAccessMembers)).toEqual(['root', 'admin'])
  })

  it('只有超级管理员和管理员能彻底删除回收站内容', () => {
    expect(ALL_ROLES.filter(canPurgeTrash)).toEqual(['root', 'admin'])
  })
})

describe('管理目标账号', () => {
  it('超级管理员可管理管理员和家人，但不能管理超级管理员', () => {
    expect(canManageTarget('root', 'admin')).toBe(true)
    expect(canManageTarget('root', 'user')).toBe(true)
    expect(canManageTarget('root', 'root')).toBe(false)
  })

  it('管理员只能管理家人', () => {
    expect(canManageTarget('admin', 'user')).toBe(true)
    expect(canManageTarget('admin', 'admin')).toBe(false)
    expect(canManageTarget('admin', 'root')).toBe(false)
  })

  it('家人不能管理任何账号', () => {
    for (const target of ALL_ROLES) {
      expect(canManageTarget('user', target)).toBe(false)
    }
  })
})

describe('角色分配', () => {
  it('可分配角色只包含管理员和家人，且按操作者区分', () => {
    expect(assignableRoles('root')).toEqual(['admin', 'user'])
    expect(assignableRoles('admin')).toEqual(['user'])
    expect(assignableRoles('user')).toEqual([])
  })

  it('任何操作者都不能分配超级管理员', () => {
    for (const actor of ALL_ROLES) {
      expect(canAssignRole(actor, 'root')).toBe(false)
    }
  })

  it('超级管理员可分配管理员和家人，管理员只能分配家人', () => {
    expect(canAssignRole('root', 'admin')).toBe(true)
    expect(canAssignRole('root', 'user')).toBe(true)
    expect(canAssignRole('admin', 'admin')).toBe(false)
    expect(canAssignRole('admin', 'user')).toBe(true)
    expect(canAssignRole('user', 'admin')).toBe(false)
    expect(canAssignRole('user', 'user')).toBe(false)
  })

  it('只有超级管理员能调整他人角色', () => {
    expect(canChangeRole('root', 'admin')).toBe(true)
    expect(canChangeRole('root', 'user')).toBe(true)
    expect(canChangeRole('root', 'root')).toBe(false)
    expect(canChangeRole('admin', 'user')).toBe(false)
    expect(canChangeRole('admin', 'admin')).toBe(false)
    expect(canChangeRole('user', 'user')).toBe(false)
  })
})

describe('退出会话权限', () => {
  it('管理员和超级管理员可退出自己的其它设备', () => {
    expect(canRevokeSessions('root', 'root', true)).toBe(true)
    expect(canRevokeSessions('admin', 'admin', true)).toBe(true)
  })

  it('家人不能退出任何会话', () => {
    for (const target of ALL_ROLES) {
      expect(canRevokeSessions('user', target, false)).toBe(false)
      expect(canRevokeSessions('user', target, target === 'user')).toBe(false)
    }
  })

  it('退出他人会话遵循管理层级', () => {
    expect(canRevokeSessions('root', 'admin', false)).toBe(true)
    expect(canRevokeSessions('root', 'user', false)).toBe(true)
    expect(canRevokeSessions('root', 'root', false)).toBe(false)
    expect(canRevokeSessions('admin', 'user', false)).toBe(true)
    expect(canRevokeSessions('admin', 'admin', false)).toBe(false)
    expect(canRevokeSessions('admin', 'root', false)).toBe(false)
  })
})
