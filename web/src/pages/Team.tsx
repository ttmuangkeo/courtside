import { useQuery } from '@tanstack/react-query'
import { Link, useParams } from 'react-router'
import { ApiError, getTeam } from '../api'
import { Empty, ErrorState, Loading } from '../components/States'

export default function Team() {
  const { id = '' } = useParams()
  const query = useQuery({ queryKey: ['team', id], queryFn: () => getTeam(id) })

  if (query.isPending) return <Loading />
  if (query.error instanceof ApiError && query.error.status === 404) return <Empty message="Team not found" />
  if (query.isError) return <ErrorState error={query.error} onRetry={() => query.refetch()} />

  const { team, roster, recent } = query.data

  return (
    <>
      <h1>{team.name}</h1>
      <section>
        <h2>Roster</h2>
        {roster.length === 0 ? (
          <Empty message="No current roster" />
        ) : (
          <ul className="list">
            {roster.map(({ player, injury }) => (
              <li key={player.id} className="roster-item">
                <div className="row-split">
                  <Link to={`/players/${player.id}`} className="row">
                    {player.name}
                  </Link>
                  <span className="muted">{player.position}</span>
                </div>
                {injury && (
                  <p className="injury">
                    <span className="badge">{injury.status}</span>
                    {injury.comment && <span className="muted"> {injury.comment}</span>}
                  </p>
                )}
              </li>
            ))}
          </ul>
        )}
      </section>
      <section>
        <h2>Recent games</h2>
        {recent.length === 0 ? (
          <Empty message="No recent games" />
        ) : (
          <ul className="list">
            {recent.map((g) => (
              <li key={g.game_id}>
                <Link to={`/games/${g.game_id}`} className="row">
                  <span>
                    {g.result} {g.team_score}–{g.opp_score} {g.home ? 'vs' : '@'} {g.opponent.abbreviation}
                  </span>
                  <span className="muted">{g.date}</span>
                </Link>
              </li>
            ))}
          </ul>
        )}
      </section>
    </>
  )
}
