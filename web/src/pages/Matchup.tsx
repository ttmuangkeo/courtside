import { useQuery } from '@tanstack/react-query'
import { Link, useParams } from 'react-router'
import { getMatchup, type Game } from '../api'
import ProjectionRow from '../components/ProjectionRow'
import { ErrorState, Loading } from '../components/States'
import TeamLink from '../components/TeamLink'
import TeamStrip from '../components/TeamStrip'

function statusLine(game: Game) {
  switch (game.status) {
    case 'postponed':
      return 'Postponed — not projected'
    case 'canceled':
      return 'Canceled — not projected'
    case 'scheduled':
      return new Date(game.tip_at).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })
    case 'final':
      return game.home_score !== null && game.away_score !== null
        ? `Final · ${game.away_score}–${game.home_score}`
        : 'Final'
    default:
      return game.status[0].toUpperCase() + game.status.slice(1)
  }
}

export default function Matchup() {
  const { id = '' } = useParams()
  const query = useQuery({ queryKey: ['matchup', id], queryFn: () => getMatchup(id) })

  if (query.isPending) return <Loading />
  if (query.isError) return <ErrorState error={query.error} onRetry={() => query.refetch()} />

  const { game, strip, outs, projections, notes } = query.data
  const team = (teamId: number) => (teamId === strip.home.team.id ? strip.home.team : strip.away.team)

  return (
    <>
      <header className="matchup-head">
        <h1>
          <TeamLink team={game.away} /> @ <TeamLink team={game.home} />
        </h1>
        <p className="muted">
          {game.date} · {statusLine(game)}
          {game.venue && ` · ${game.venue.name}`}
        </p>
      </header>
      {notes.map((n) => (
        <p key={n} role="note" className="banner">
          {n}
        </p>
      ))}
      <TeamStrip strip={strip} />
      {outs.length > 0 && (
        <section aria-label="Out">
          <h2>Out</h2>
          <ul className="list">
            {outs.map((o) => (
              <li key={o.player.id} className="row out">
                <Link to={`/players/${o.player.id}`}>{o.player.name}</Link>
                <TeamLink team={team(o.team_id)} className="abbr" />
                <span>{o.status}</span>
                {o.comment && <span className="muted">{o.comment}</span>}
              </li>
            ))}
          </ul>
        </section>
      )}
      {projections.length > 0 && (
        <section aria-label="Projections">
          <h2>Projections</h2>
          <ul className="list">
            {projections.map((p) => (
              <ProjectionRow key={p.player.id} row={p} team={team(p.team_id)} />
            ))}
          </ul>
        </section>
      )}
    </>
  )
}
