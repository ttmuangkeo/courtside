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
