import { Link } from 'react-router'
import type { TeamRef } from '../api'

export default function TeamLink({ team, className }: { team: TeamRef; className?: string }) {
  return (
    <Link to={`/teams/${team.id}`} className={`team-link ${className ?? ''}`.trim()} title={team.name}>
      {team.abbreviation}
    </Link>
  )
}
