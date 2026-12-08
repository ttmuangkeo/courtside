import type { Game } from './api'

const MINUS = '−'

/** One decimal with an explicit sign: `+3.8`, `−2.6`, `+0.0`. */
export function signed(n: number): string {
  const s = Math.abs(n).toFixed(1)
  return n < 0 && s !== '0.0' ? `${MINUS}${s}` : `+${s}`
}

/** Rounded integer percent with an explicit sign: `+8%`, `−5%`, `+0%`. */
export function signedPct(n: number): string {
  const r = Math.round(Math.abs(n))
  return n < 0 && r !== 0 ? `${MINUS}${r}%` : `+${r}%`
}

/** Local tip time, e.g. `7:30 PM`. */
export function tipTime(iso: string): string {
  return new Date(iso).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })
}

/** Short status for a game: `Live`, `Final`, the local tip time, or the status capitalized. */
export function statusText(game: Game): string {
  if (game.status === 'live') return 'Live'
  if (game.status === 'final') return 'Final'
  if (game.status === 'scheduled') return tipTime(game.tip_at)
  return game.status[0].toUpperCase() + game.status.slice(1)
}
