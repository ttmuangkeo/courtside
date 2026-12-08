// Mirrors the Rust DTOs in crates/api/src/dto.rs. Dates are `YYYY-MM-DD`
// strings and timestamps are RFC 3339 strings.

export interface TeamRef {
  id: number
  abbreviation: string
  name: string
}

export interface PlayerRef {
  id: number
  name: string
  position: string | null
}

export interface Venue {
  name: string
  city: string | null
}

export type GameStatus =
  | 'scheduled'
  | 'live'
  | 'final'
  | 'postponed'
  | 'canceled'
  | 'delayed'
  | 'other'

export interface Game {
  id: number
  date: string
  tip_at: string
  status: GameStatus
  venue: Venue | null
  home: TeamRef
  away: TeamRef
  home_score: number | null
  away_score: number | null
}

export interface Schedule {
  date: string
  prev_date: string
  next_date: string
  games: Game[]
}

export interface WinLoss {
  wins: number
  losses: number
}

export interface Dvp {
  /** Guards, forwards or centers. */
  position: 'G' | 'F' | 'C'
  pct: number
  games: number
}

export interface Side {
  team: TeamRef
  last10: WinLoss
  pace: number | null
  pace_games: number
  dvp: Dvp[]
}

export interface Strip {
  home: Side
  away: Side
  league_pace: number | null
  series: Game[]
}

export interface Out {
  player: PlayerRef
  team_id: number
  status: string
  comment: string | null
}

export type Factor =
  | 'minutes'
  | 'usage'
  | 'dvp'
  | 'opp_starter_out'
  | 'pace'
  | 'head_to_head'
  | 'arena'

export interface Adjustment {
  factor: Factor
  delta_fp: number
  n: number
  /** Share of the raw effect kept after sample-size shrinkage, 0..1 (1 = not scaled down). */
  kept: number
  reason: string
}

export type Call = 'start' | 'sit'
export type Note = 'big_night' | 'quieter_night'

export interface Verdict {
  call: Call
  note: Note | null
  driver: Factor | null
}

export interface Freed {
  player: PlayerRef
  minutes: number
}

export interface Minutes {
  usual: number
  expected: number
  bump: boolean
  freed_by: Freed[]
}

export interface ProjectionRow {
  player: PlayerRef
  team_id: number
  baseline_fp: number
  projected_fp: number
  delta: number
  confidence: 'low' | 'medium' | 'high'
  adjustments: Adjustment[]
  verdict: Verdict
  minutes: Minutes
}

export interface Matchup {
  game: Game
  strip: Strip
  outs: Out[]
  projections: ProjectionRow[]
  notes: string[]
}

export interface Injury {
  status: string
  comment: string | null
  observed_at: string
}

export interface RosterEntry {
  player: PlayerRef
  injury: Injury | null
}

export interface TeamGame {
  game_id: number
  date: string
  opponent: TeamRef
  home: boolean
  team_score: number
  opp_score: number
  result: 'W' | 'L'
}

export interface TeamPage {
  team: TeamRef
  roster: RosterEntry[]
  recent: TeamGame[]
}

export interface LogLine {
  game_id: number
  date: string
  opponent: TeamRef
  home: boolean
  started: boolean
  dnp: string | null
  minutes: number | null
  pts: number | null
  reb: number | null
  ast: number | null
  stl: number | null
  blk: number | null
  tov: number | null
  fgm: number | null
  fga: number | null
  tpm: number | null
  tpa: number | null
  ftm: number | null
  fta: number | null
  fp: number | null
}

export interface PlayerPage {
  player: PlayerRef
  team: TeamRef | null
  injury: Injury | null
  injury_history: Injury[]
  log: LogLine[]
}

export class ApiError extends Error {
  status: number

  constructor(status: number, message: string) {
    super(message)
    this.name = 'ApiError'
    this.status = status
  }
}

async function get<T>(path: string): Promise<T> {
  const res = await fetch(path)
  if (!res.ok) {
    let message = `Request failed (${res.status})`
    try {
      const body = await res.json()
      if (typeof body?.error === 'string') message = body.error
    } catch {
      // keep the generic message
    }
    throw new ApiError(res.status, message)
  }
  return res.json() as Promise<T>
}

export const getSchedule = (date?: string) =>
  get<Schedule>(date ? `/api/schedule?date=${encodeURIComponent(date)}` : '/api/schedule')
export const getTeams = () => get<TeamRef[]>('/api/teams')
export const getMatchup = (id: string) => get<Matchup>(`/api/games/${encodeURIComponent(id)}`)
export const getTeam = (id: string) => get<TeamPage>(`/api/teams/${encodeURIComponent(id)}`)
export const getPlayer = (id: string) => get<PlayerPage>(`/api/players/${encodeURIComponent(id)}`)
