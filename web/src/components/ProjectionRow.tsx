import { useId, useState } from 'react'
import { Link } from 'react-router'
import type { ProjectionRow as Projection, TeamRef } from '../api'
import { signed } from '../format'
import TeamLink from './TeamLink'

export default function ProjectionRow({ row, team }: { row: Projection; team: TeamRef }) {
  const [open, setOpen] = useState(false)
  const panelId = useId()
  const tone = row.delta >= 0 ? 'over' : 'under'

  return (
    <li className="proj-item">
      <div className="proj-line">
        <Link to={`/players/${row.player.id}`} className="proj-name">
          {row.player.name}
        </Link>
        <TeamLink team={team} className="abbr" />
        <button
          type="button"
          className={`proj-toggle ${tone}`}
          aria-expanded={open}
          aria-controls={panelId}
          onClick={() => setOpen((o) => !o)}
        >
          <span className="sr-only">{row.player.name} </span>
          <span className="proj-fp">{row.projected_fp.toFixed(1)} proj</span>
          <span className="proj-delta">{signed(row.delta)}</span>
          <span className="proj-conf">{row.confidence}</span>
        </button>
      </div>
      <ul id={panelId} className="adjustments" hidden={!open}>
        {row.adjustments.map((a, i) => (
          <li key={i}>
            <span className={a.delta_fp >= 0 ? 'over' : 'under'}>{signed(a.delta_fp)}</span>
            {' · '}
            {a.reason} <span className="muted">n={a.n}</span>
          </li>
        ))}
      </ul>
    </li>
  )
}
