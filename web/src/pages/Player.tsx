import { useQuery } from '@tanstack/react-query'
import { useParams } from 'react-router'
import { ApiError, getPlayer, type LogLine } from '../api'
import { Empty, ErrorState, Loading } from '../components/States'
import TeamLink from '../components/TeamLink'

const HEADERS = ['Date', 'Opp', 'MIN', 'PTS', 'REB', 'AST', 'STL', 'BLK', 'TO', 'FG', '3PT', 'FT', 'FP']

const made = (m: number | null, a: number | null) => `${m}-${a}`

function LogRow({ line }: { line: LogLine }) {
  return (
    <tr>
      <td>{line.date}</td>
      <td>
        {line.home ? 'vs' : '@'} <TeamLink team={line.opponent} />
      </td>
      {line.minutes === null ? (
        <td colSpan={HEADERS.length - 2} className="dnp">
          {line.dnp ?? 'DNP'}
        </td>
      ) : (
        <>
          <td>{line.minutes}</td>
          <td>{line.pts}</td>
          <td>{line.reb}</td>
          <td>{line.ast}</td>
          <td>{line.stl}</td>
          <td>{line.blk}</td>
          <td>{line.tov}</td>
          <td>{made(line.fgm, line.fga)}</td>
          <td>{made(line.tpm, line.tpa)}</td>
          <td>{made(line.ftm, line.fta)}</td>
          <td>{line.fp?.toFixed(1)}</td>
        </>
      )}
    </tr>
  )
}

export default function Player() {
  const { id = '' } = useParams()
  const query = useQuery({ queryKey: ['player', id], queryFn: () => getPlayer(id) })

  if (query.isPending) return <Loading />
  if (query.error instanceof ApiError && query.error.status === 404) return <Empty message="Player not found" />
  if (query.isError) return <ErrorState error={query.error} onRetry={() => query.refetch()} />

  const { player, team, injury, injury_history, log } = query.data

  return (
    <>
      <header>
        <h1>{player.name}</h1>
        <p className="muted">
          {player.position}
          {team && <> · <TeamLink team={team} /></>}
        </p>
        {injury && (
          <p className="injury">
            <span className="badge">{injury.status}</span>
            {injury.comment && <span className="muted"> {injury.comment}</span>}
          </p>
        )}
      </header>
      <section>
        <h2>Game log</h2>
        {log.length === 0 ? (
          <Empty message="No games this season" />
        ) : (
          <div className="table-scroll">
            <table aria-label="Game log">
              <thead>
                <tr>
                  {HEADERS.map((h) => (
                    <th key={h} scope="col">
                      {h}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {log.map((line) => (
                  <LogRow key={line.game_id} line={line} />
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>
      <section>
        <h2>Injury history</h2>
        {injury_history.length === 0 ? (
          <Empty message="No injury history" />
        ) : (
          <ul className="list">
            {injury_history.map((i, idx) => (
              <li key={`${i.observed_at}-${idx}`} className="roster-item">
                <span className="badge">{i.status}</span>
                {i.comment && <span> {i.comment}</span>}
                <span className="muted"> · {i.observed_at.slice(0, 10)}</span>
              </li>
            ))}
          </ul>
        )}
      </section>
    </>
  )
}
