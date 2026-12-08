import type { Game, Schedule, TeamRef } from '../api'

export const BOS: TeamRef = { id: 2, abbreviation: 'BOS', name: 'Boston Celtics' }
export const NYK: TeamRef = { id: 18, abbreviation: 'NYK', name: 'New York Knicks' }
export const LAL: TeamRef = { id: 13, abbreviation: 'LAL', name: 'Los Angeles Lakers' }
export const DEN: TeamRef = { id: 7, abbreviation: 'DEN', name: 'Denver Nuggets' }

export const finalGame: Game = {
  id: 401,
  date: '2026-12-08',
  tip_at: '2026-12-09T00:30:00Z',
  status: 'final',
  venue: { name: 'TD Garden', city: 'Boston' },
  home: BOS,
  away: NYK,
  home_score: 112,
  away_score: 104,
}

export const scheduledGame: Game = {
  id: 402,
  date: '2026-12-08',
  tip_at: '2026-12-09T03:00:00Z',
  status: 'scheduled',
  venue: null,
  home: DEN,
  away: LAL,
  home_score: null,
  away_score: null,
}

export const schedule: Schedule = {
  date: '2026-12-08',
  prev_date: '2026-12-07',
  next_date: '2026-12-09',
  games: [finalGame, scheduledGame],
}

export const teams: TeamRef[] = [BOS, DEN, LAL, NYK]
