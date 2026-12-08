import { useId, useState } from 'react'
import { Link } from 'react-router'
import type { Adjustment, Factor, Note, ProjectionRow as Projection } from '../api'
import { signed } from '../format'

const FACTOR_LABEL: Record<Factor, string> = {
  minutes: 'Minutes',
  usage: 'Usage',
  dvp: 'Defense vs. position',
  opp_starter_out: 'Opp. starter out',
  pace: 'Pace',
  head_to_head: 'Head-to-head',
  arena: 'Arena',
}

const NOTE_LABEL: Record<Note, string> = {
  big_night: 'big night',
  quieter_night: 'quieter night',
}

const capitalize = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)

/** The adjustment the engine named as the verdict's driver (first match). */
const driverAdjustment = (row: Projection): Adjustment | undefined =>
  row.verdict.driver ? row.adjustments.find((a) => a.factor === row.verdict.driver) : undefined

/** Color by the value as displayed, so a delta that rounds to `+0.0` is never red. */
const tone = (n: number) => (signed(n).startsWith('+') ? 'over' : 'under')

/** The engine prefixes every reason with its signed delta ("+0.4: "); we show that separately. */
const body = (reason: string) => {
  const s = reason.replace(/^[+-]\d+(\.\d+)?: /, '')
  return s.charAt(0).toUpperCase() + s.slice(1)
}

/** How much to trust a factor, from the share of its raw effect the model kept. */
function evidence(kept: number): string | null {
  if (kept >= 1) return null // not scaled down (Minutes)
  const label = kept < 0.3 ? 'Thin sample' : kept < 0.6 ? 'Some evidence' : 'Solid evidence'
  return `${label} · counts ${Math.round(kept * 100)}%`
}

/** One sentence: where the projection lands vs. usual, and what moved it most. */
function summary(row: Projection): string {
  const { call, note } = row.verdict
  const lead = `${call === 'start' ? 'Start.' : 'Sit.'}${note ? ` ${capitalize(NOTE_LABEL[note])}.` : ''} `
  return lead + detail(row)
}

function detail(row: Projection): string {
  const proj = row.projected_fp.toFixed(1)
  const base = row.baseline_fp.toFixed(1)
  const gap = Math.abs(row.delta)
  const head =
    gap < 0.5
      ? `Projected ${proj}, about the same as the usual ${base}.`
      : `Projected ${proj}, ${gap.toFixed(1)} ${row.delta > 0 ? 'above' : 'below'} the usual ${base}.`
  const top = driverAdjustment(row)
  if (!top || Math.abs(top.delta_fp) < 0.05) return head
  const thin = top.kept < 0.3 ? ', which rests on a thin sample' : ''
  return `${head} Biggest factor: ${FACTOR_LABEL[top.factor]} (${signed(top.delta_fp)})${thin}.`
}

export default function ProjectionRow({ row }: { row: Projection }) {
  const [open, setOpen] = useState(false)
  const panelId = useId()
  const driver = driverAdjustment(row)

  return (
    <li className="proj-item">
      <div className="proj-line">
        <Link to={`/players/${row.player.id}`} className="proj-name">
          {row.player.name}
        </Link>
        <button
          type="button"
          className={`proj-toggle ${tone(row.delta)}`}
          aria-expanded={open}
          aria-controls={panelId}
          onClick={() => setOpen((o) => !o)}
        >
          <span className="sr-only">{row.player.name} </span>
          <span className="proj-fp">
            {row.projected_fp.toFixed(1)}
            <span className="sr-only"> proj</span>
          </span>
          <span className="proj-delta">{signed(row.delta)}</span>
          <span className="proj-conf">{row.confidence}</span>
        </button>
      </div>
      <p className="proj-meta">
        <span className={`verdict ${row.verdict.call}`}>{row.verdict.call === 'start' ? 'START' : 'SIT'}</span>
        {(row.verdict.note || row.verdict.driver) && (
          <span className="verdict-line">
            {row.verdict.note && NOTE_LABEL[row.verdict.note]}
            {row.verdict.note && row.verdict.driver && ' · '}
            {row.verdict.driver && FACTOR_LABEL[row.verdict.driver]}
            {driver && (
              <>
                {' '}
                <span className={tone(driver.delta_fp)}>{signed(driver.delta_fp)}</span>
              </>
            )}
          </span>
        )}
        {row.minutes.bump && (
          <span className="min-bump">
            +{Math.round(row.minutes.expected - row.minutes.usual)} min
            {row.minutes.freed_by.length > 0 &&
              ` · ${row.minutes.freed_by.map((f) => f.player.name).join(', ')} out`}
          </span>
        )}
      </p>
      <div id={panelId} className="adjustments" hidden={!open}>
        <p className="adj-summary">{summary(row)}</p>
        {row.adjustments.length > 0 && (
          <ul className="adj-list">
            {row.adjustments.map((a, i) => {
              const ev = evidence(a.kept)
              return (
                <li key={i} className="adj">
                  <span className={`adj-delta ${tone(a.delta_fp)}`}>{signed(a.delta_fp)}</span>
                  <span className="adj-body">
                    <span className="adj-label">{FACTOR_LABEL[a.factor]}</span>{' '}
                    <span className="adj-text">{body(a.reason)}</span>
                    {ev && <span className="adj-evidence muted">{ev}</span>}
                  </span>
                </li>
              )
            })}
          </ul>
        )}
        <p className="adj-legend muted">
          FP = fantasy points. Each factor adds to or subtracts from the usual. Factors based on
          few games are scaled down: “counts 13%” means only 13% of the raw difference was used.
          The {row.confidence} tag is how much to trust the projection overall.
        </p>
      </div>
    </li>
  )
}
