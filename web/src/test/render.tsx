import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, render } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, vi } from 'vitest'
import App from '../App'

/** Renders the real app at `path` with a fresh query client (no retries). */
export function renderAt(path: string) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[path]}>
        <App />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

/**
 * Stubs `fetch`. Keys are a URL path with optional query, e.g. `/api/teams` or
 * `/api/schedule?date=2026-12-07`. Values are JSON bodies (200), or a
 * `Response` for anything else. Unknown URLs get a 404 `{"error": ...}`.
 */
export function mockApi(routes: Record<string, unknown>) {
  const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
    const url = new URL(String(input), 'http://localhost')
    const hit = routes[url.pathname + url.search] ?? routes[url.pathname]
    if (hit instanceof Response) return hit.clone()
    if (hit === undefined) return Response.json({ error: 'not found' }, { status: 404 })
    return Response.json(hit)
  })
  vi.stubGlobal('fetch', fetchMock)
  return fetchMock
}

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})
