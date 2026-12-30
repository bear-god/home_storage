import { afterEach, describe, expect, it, vi } from 'vitest'
import {
  ApiError,
  apiFetch,
  buildUrl,
  createMember,
  listFiles,
  login,
  parseApiError,
  setUnauthorizedListener,
  updateMember,
} from './client'

afterEach(() => {
  vi.unstubAllGlobals()
  setUnauthorizedListener(null)
})

function mockFetch(
  handler: (url: string, init?: RequestInit) => Response | Promise<Response>,
): Array<{ url: string; init?: RequestInit }> {
  const calls: Array<{ url: string; init?: RequestInit }> = []
  const fn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url =
      typeof input === 'string'
        ? input
        : input instanceof URL
          ? input.href
          : input.url
    calls.push({ url, init })
    return handler(url, init)
  })
  vi.stubGlobal('fetch', fn)
  return calls
}

function jsonResponse(payload: unknown, status = 200): Response {
  return new Response(JSON.stringify(payload), {
    status,
    headers: { 'content-type': 'application/json' },
  })
}

describe('buildUrl', () => {
  it('把路径拼到 API 源后面', () => {
    // 测试环境里 VITE_API_BASE 为空，等价于同源。
    expect(buildUrl('/api/files')).toBe('/api/files')
  })
})

describe('parseApiError', () => {
  it('取出服务端给的 code 与 message', () => {
    const error = parseApiError(409, {
      error: { code: 'upload_not_visible', message: 'object not stored yet' },
    })
    expect(error).toBeInstanceOf(ApiError)
    expect(error.status).toBe(409)
    expect(error.code).toBe('upload_not_visible')
    expect(error.message).toBe('object not stored yet')
  })

  it('响应体不是预期形状时也要给出可读的错误', () => {
    const error = parseApiError(502, '<html>bad gateway</html>')
    expect(error.code).toBe('unknown')
    expect(error.message).toContain('502')
  })

  it('空响应体同样能退化', () => {
    const error = parseApiError(500, null)
    expect(error.status).toBe(500)
    expect(error.message).toContain('500')
  })
})

describe('apiFetch', () => {
  it('带 credentials 与 JSON 头，并解析响应', async () => {
    const calls = mockFetch(() => jsonResponse({ ok: true }))
    const result = await apiFetch<{ ok: boolean }>('/api/example', {
      method: 'POST',
      body: { a: 1 },
    })
    expect(result).toEqual({ ok: true })
    expect(calls[0].url).toBe('/api/example')
    expect(calls[0].init?.credentials).toBe('include')
    expect((calls[0].init?.headers as Record<string, string>)['content-type']).toBe(
      'application/json',
    )
    expect(calls[0].init?.body).toBe('{"a":1}')
  })

  it('GET 请求不带 content-type', async () => {
    const calls = mockFetch(() => jsonResponse({ items: [] }))
    await apiFetch('/api/files')
    expect(calls[0].init?.headers).toEqual({})
  })

  it('204 返回 undefined', async () => {
    mockFetch(() => new Response(null, { status: 204 }))
    await expect(apiFetch<void>('/api/files/1', { method: 'DELETE' })).resolves.toBeUndefined()
  })

  it('非 2xx 抛 ApiError', async () => {
    mockFetch(() =>
      jsonResponse({ error: { code: 'forbidden', message: 'permission denied' } }, 403),
    )
    await expect(apiFetch('/api/members')).rejects.toMatchObject({
      status: 403,
      code: 'forbidden',
      message: 'permission denied',
    })
  })

  it('网络异常转成 status 0 / network 的 ApiError', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => {
        throw new TypeError('Failed to fetch')
      }),
    )
    await expect(apiFetch('/api/files')).rejects.toMatchObject({
      status: 0,
      code: 'network',
    })
  })

  it('401 触发全局未登录监听，但登录/改密的凭据错误除外', async () => {
    const listener = vi.fn()
    setUnauthorizedListener(listener)
    mockFetch(() =>
      jsonResponse({ error: { code: 'unauthenticated', message: 'login required' } }, 401),
    )
    await expect(apiFetch('/api/files')).rejects.toMatchObject({ status: 401 })
    expect(listener).toHaveBeenCalledTimes(1)

    mockFetch(() =>
      jsonResponse({ error: { code: 'invalid_credentials', message: 'invalid username or password' } }, 401),
    )
    await expect(login('mom', 'bad')).rejects.toMatchObject({ status: 401 })
    await expect(
      apiFetch('/api/auth/password', { method: 'POST', body: {} }),
    ).rejects.toMatchObject({ status: 401, code: 'invalid_credentials' })
    expect(listener).toHaveBeenCalledTimes(1)
  })
})

describe('接口封装', () => {
  it('listFiles 正确拼接游标、回收站与 limit 参数', async () => {
    const calls = mockFetch(() => jsonResponse({ items: [], next_cursor: null }))
    await listFiles({ cursor: 'abc', deleted: true, limit: 200 })
    expect(calls[0].url).toBe('/api/files?cursor=abc&deleted=1&limit=200')
  })

  it('listFiles 默认不带查询串', async () => {
    const calls = mockFetch(() => jsonResponse({ items: [], next_cursor: null }))
    await listFiles()
    expect(calls[0].url).toBe('/api/files')
  })

  it('updateMember 用 PATCH 并对 id 做 URL 编码', async () => {
    const calls = mockFetch(() =>
      jsonResponse({ id: 'a/b', username: 'kid', role: 'user', disabled: true }),
    )
    await updateMember('a/b', { disabled: true })
    expect(calls[0].url).toBe('/api/members/a%2Fb')
    expect(calls[0].init?.method).toBe('PATCH')
    expect(calls[0].init?.body).toBe('{"disabled":true}')
  })

  it('updateMember 支持修改角色', async () => {
    const calls = mockFetch(() =>
      jsonResponse({ id: 'm1', username: 'kid', role: 'admin', disabled: false }),
    )
    await updateMember('m1', { role: 'admin' })
    expect(calls[0].init?.method).toBe('PATCH')
    expect(calls[0].init?.body).toBe('{"role":"admin"}')
  })

  it('createMember 可携带角色', async () => {
    const calls = mockFetch(() =>
      jsonResponse({ id: 'm2', username: 'mom', role: 'admin', disabled: false }),
    )
    await createMember({ username: 'mom', password: 'secret123', role: 'admin' })
    expect(calls[0].url).toBe('/api/members')
    expect(calls[0].init?.method).toBe('POST')
    expect(calls[0].init?.body).toBe(
      '{"username":"mom","password":"secret123","role":"admin"}',
    )
  })
})
