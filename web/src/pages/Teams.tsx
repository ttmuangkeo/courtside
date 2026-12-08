import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { getTeams } from '../api'
import { Empty, ErrorState, Loading } from '../components/States'

export default function Teams() {
  const query = useQuery({ queryKey: ['teams'], queryFn: getTeams })

  if (query.isPending) return <Loading />
  if (query.isError) return <ErrorState error={query.error} onRetry={() => query.refetch()} />

  return (
    <>
      <h1>Teams</h1>
      {query.data.length === 0 ? (
        <Empty message="No teams" />
      ) : (
        <ul className="list">
          {query.data.map((t) => (
            <li key={t.id}>
              <Link to={`/teams/${t.id}`} className="row">
                <span className="abbr">{t.abbreviation}</span>
                <span>{t.name}</span>
              </Link>
            </li>
          ))}
        </ul>
      )}
    </>
  )
}
