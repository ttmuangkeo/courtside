import { useQuery } from '@tanstack/react-query'
import { Link, useParams } from 'react-router'
import { getSchedule, type Game } from '../api'
import { Empty, ErrorState, Loading } from '../components/States'

function statusText(game: Game) {
  if (game.status === 'live') return 'Live'
  if (game.status === 'final') return 'Final'
  if (game.status === 'scheduled') {
    return new Date(game.tip_at).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })
  }
  return game.status[0].toUpperCase() + game.status.slice(1)
}

function GameRow({ game }: { game: Game }) {
  const scored = game.home_score !== null && game.away_score !== null
  return (
    <li>
      <Link to={`/games/${game.id}`} className="row game">
        <span className="teams">
          {game.away.abbreviation} @ {game.home.abbreviation}
        </span>
        {scored && (
          <span className="score">
            <span>{game.away_score}</span>
            <span>{game.home_score}</span>
          </span>
        )}
        <span className={`chip ${game.status}`}>{statusText(game)}</span>
      </Link>
    </li>
  )
}

export default function Schedule() {
  const { date } = useParams()
  const query = useQuery({ queryKey: ['schedule', date ?? null], queryFn: () => getSchedule(date) })

  if (query.isPending) return <Loading />
  if (query.isError) return <ErrorState error={query.error} onRetry={() => query.refetch()} />

  const { data } = query
  return (
    <>
      <nav className="daynav" aria-label="Day">
        <Link to={`/day/${data.prev_date}`}>‹ Previous</Link>
        <h1>{data.date}</h1>
        <Link to={`/day/${data.next_date}`}>Next ›</Link>
      </nav>
      {data.games.length === 0 ? (
        <Empty message="No games on this date" />
      ) : (
        <ul className="list">
          {data.games.map((g) => (
            <GameRow key={g.id} game={g} />
          ))}
        </ul>
      )}
    </>
  )
}
