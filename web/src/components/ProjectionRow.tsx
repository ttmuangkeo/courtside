import { useId, useState } from 'react'
import { Link } from 'react-router'
import type { Factor, ProjectionRow as Projection, TeamRef } from '../api'
import { signed } from '../format'
import TeamLink from './TeamLink'

const FACTOR_LABEL: Record<Factor, string> = {
  minutes: 'Minutes',
  usage: 'Usage',
  dvp: 'DvP',
  opp_starter_out: 'Opp. starter out',
  pace: 'Pace',
  head_to_head: 'Head-to-head',
  arena: 'Arena',
}

/** Color by the value as displayed, so a delta that rounds to `+0.0` is never red. */
const tone = (n: number) => (signed(n).startsWith('+') ? 'over' : 'under')

export default function ProjectionRow({ row, team }: { row: Projection; team: TeamRef }) {
  const [open, setOpen] = useState(false)
  const panelId = useId()

  return (
    <li className="proj-item">
      <div className="proj-line">
        <Link to={`/players/${row.player.id}`} className="proj-name">
          {row.player.name}
        </Link>
        <TeamLink team={team} className="abbr" />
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
      <ul id={panelId} className="adjustments" hidden={!open}>
        <li>
          Baseline {row.baseline_fp.toFixed(1)} → {row.projected_fp.toFixed(1)}
        </li>
        {row.adjustments.map((a, i) => (
          <li key={i}>
            <span className={tone(a.delta_fp)}>{FACTOR_LABEL[a.factor]}</span>
            {' · '}
            {a.reason} <span className="muted">n={a.n}</span>
          </li>
        ))}
      </ul>
    </li>
  )
}
