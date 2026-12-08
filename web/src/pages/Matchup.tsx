import { useQuery } from '@tanstack/react-query'
import { Link, useParams } from 'react-router'
import { ApiError, getMatchup, type Game, type TeamRef } from '../api'
import ProjectionRow from '../components/ProjectionRow'
import { Empty, ErrorState, Loading } from '../components/States'
import TeamLink from '../components/TeamLink'
import TeamStrip from '../components/TeamStrip'
import { statusText } from '../format'

function statusLine(game: Game) {
  switch (game.status) {
    case 'postponed':
    case 'canceled':
      return `${statusText(game)} — not projected`
    case 'final':
      return game.home_score !== null && game.away_score !== null
        ? `Final · ${game.away_score}–${game.home_score}`
        : 'Final'
    default:
      return statusText(game)
  }
}

export default function Matchup() {
  const { id = '' } = useParams()
  const query = useQuery({ queryKey: ['matchup', id], queryFn: () => getMatchup(id) })

  if (query.isPending) return <Loading />
  if (query.error instanceof ApiError && query.error.status === 404) return <Empty message="Game not found" />
  if (query.isError) return <ErrorState error={query.error} onRetry={() => query.refetch()} />

  const { game, strip, outs, projections, notes } = query.data
  const team = (teamId: number): TeamRef => {
    if (teamId === strip.home.team.id) return strip.home.team
    if (teamId === strip.away.team.id) return strip.away.team
    // Should not happen; link by id rather than to the wrong team.
    return { id: teamId, abbreviation: String(teamId), name: String(teamId) }
  }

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
      {notes.map((n, i) => (
        <p key={i} role="note" className="banner">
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
      {[strip.away.team, strip.home.team].map((t) => {
        // Relies on the API contract: engine order (delta descending, ties by player id).
        const rows = projections.filter((p) => p.team_id === t.id)
        if (rows.length === 0) return null
        return (
          <section key={t.id} aria-label={`${t.name} projections`}>
            <h2>
              <TeamLink team={t} /> projections
            </h2>
            <ul className="list">
              {rows.map((p) => (
                <ProjectionRow key={p.player.id} row={p} />
              ))}
            </ul>
          </section>
        )
      })}
    </>
  )
}
