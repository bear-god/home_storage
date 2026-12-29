import { useCallback, useEffect, useState } from 'react'

export const ROUTES = ['timeline', 'trash', 'uploads', 'members', 'settings'] as const
export type RouteName = (typeof ROUTES)[number]

/** 解析 `#/timeline` 这类 hash；无法识别时回落到时间线。 */
export function parseRoute(hash: string): RouteName {
  const cleaned = hash.replace(/^#\/?/, '').split(/[?/]/)[0]?.toLowerCase() ?? ''
  return (ROUTES as readonly string[]).includes(cleaned)
    ? (cleaned as RouteName)
    : 'timeline'
}

export function routeHref(route: RouteName): string {
  return `#/${route}`
}

function currentRoute(): RouteName {
  if (typeof window === 'undefined') return 'timeline'
  return parseRoute(window.location.hash)
}

export function useHashRoute(): {
  route: RouteName
  navigate: (route: RouteName) => void
} {
  const [route, setRoute] = useState<RouteName>(currentRoute)

  useEffect(() => {
    const onHashChange = () => setRoute(currentRoute())
    window.addEventListener('hashchange', onHashChange)
    return () => window.removeEventListener('hashchange', onHashChange)
  }, [])

  const navigate = useCallback((next: RouteName) => {
    const href = routeHref(next)
    if (window.location.hash !== href) {
      window.location.hash = href
    }
    setRoute(next)
  }, [])

  return { route, navigate }
}
