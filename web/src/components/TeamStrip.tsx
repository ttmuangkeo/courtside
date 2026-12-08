import { Link } from 'react-router'
import type { Dvp, Side, Strip } from '../api'
import { signedPct } from '../format'
import TeamLink from './TeamLink'

/** Every position bucket (G, F, C), the most generous defense first. */
function byPct(dvp: Dvp[]): Dvp[] {
  return [...dvp].sort((a, b) => b.pct - a.pct)
}

function SideColumn({ side, leaguePace }: { side: Side; leaguePace: number | null }) {
  const chips = byPct(side.dvp)
  let pace = '—'
  if (side.pace !== null) {
    pace = leaguePace === null ? side.pace.toFixed(1) : `${side.pace.toFixed(1)} (lg ${leaguePace.toFixed(1)})`
  }
  return (
    <section className="side" aria-label={side.team.abbreviation}>
      <h3>
        <TeamLink team={side.team} />
      </h3>
      <dl>
        <dt>Last 10</dt>
        <dd>
          {side.last10.wins}-{side.last10.losses}
        </dd>
        <dt>Pace</dt>
        <dd>{pace}</dd>
        <dt>DvP</dt>
        <dd>
          {chips.length === 0 ? (
            '—'
          ) : (
            <span className="chips">
              {chips.map((d) => (
                <span key={d.position} className="dvp-chip">
                  {d.position} {signedPct(d.pct)}
                </span>
              ))}
            </span>
          )}
        </dd>
      </dl>
    </section>
  )
}

export default function TeamStrip({ strip }: { strip: Strip }) {
  return (
    <section className="strip" aria-label="Team comparison">
      <h2 className="sr-only">Team comparison</h2>
      <div className="sides">
        <SideColumn side={strip.away} leaguePace={strip.league_pace} />
        <SideColumn side={strip.home} leaguePace={strip.league_pace} />
      </div>
      {strip.series.length > 0 && (
        <>
          <h3>Season series</h3>
          <ul className="list">
            {strip.series.map((g) => (
              <li key={g.id}>
                <Link to={`/games/${g.id}`} className="row">
                  <span className="muted">{g.date}</span>
                  <span>
                    {g.away.abbreviation}
                    {g.away_score !== null && ` ${g.away_score}`} @ {g.home.abbreviation}
                    {g.home_score !== null && ` ${g.home_score}`}
                  </span>
                </Link>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  )
}
