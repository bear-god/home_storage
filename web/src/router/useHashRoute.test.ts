import { describe, expect, it } from 'vitest'
import { parseRoute, routeHref } from './useHashRoute'

describe('parseRoute', () => {
  it('解析已知路由', () => {
    expect(parseRoute('#/timeline')).toBe('timeline')
    expect(parseRoute('#/trash')).toBe('trash')
    expect(parseRoute('#/uploads')).toBe('uploads')
    expect(parseRoute('#/members')).toBe('members')
    expect(parseRoute('#/settings')).toBe('settings')
  })

  it('容忍缺少斜杠、大小写、查询串与尾斜杠', () => {
    expect(parseRoute('#members')).toBe('members')
    expect(parseRoute('#/TRASH')).toBe('trash')
    expect(parseRoute('#/uploads?x=1')).toBe('uploads')
    expect(parseRoute('#/settings/')).toBe('settings')
  })

  it('未知或空 hash 回落时间线', () => {
    expect(parseRoute('')).toBe('timeline')
    expect(parseRoute('#')).toBe('timeline')
    expect(parseRoute('#/')).toBe('timeline')
    expect(parseRoute('#/unknown')).toBe('timeline')
    expect(parseRoute('#main-content')).toBe('timeline')
  })
})

describe('routeHref', () => {
  it('生成 hash 链接', () => {
    expect(routeHref('timeline')).toBe('#/timeline')
    expect(routeHref('settings')).toBe('#/settings')
  })
})
