import type { Game, Matchup, Schedule, TeamRef } from '../api'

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

export const matchup: Matchup = {
  game: { ...scheduledGame, id: 401, home: BOS, away: NYK, venue: { name: 'TD Garden', city: 'Boston' } },
  strip: {
    home: {
      team: BOS,
      last10: { wins: 7, losses: 3 },
      pace: 98.4,
      pace_games: 10,
      dvp: [
        { position: 'PG', pct: 8.2, games: 10 },
        { position: 'SG', pct: 1.1, games: 10 },
        { position: 'SF', pct: -0.4, games: 10 },
        { position: 'PF', pct: -3.0, games: 10 },
        { position: 'C', pct: -5.1, games: 10 },
      ],
    },
    away: { team: NYK, last10: { wins: 4, losses: 6 }, pace: null, pace_games: 0, dvp: [] },
    league_pace: 99.1,
    series: [{ ...finalGame, id: 390, date: '2026-11-20' }],
  },
  outs: [
    {
      player: { id: 102, name: 'Jrue Holiday', position: 'PG' },
      team_id: 2,
      status: 'Out',
      comment: 'Left knee soreness',
    },
  ],
  projections: [
    {
      player: { id: 201, name: 'Jayson Tatum', position: 'SF' },
      team_id: 2,
      baseline_fp: 40.2,
      projected_fp: 44.0,
      delta: 3.8,
      confidence: 'high',
      adjustments: [
        { factor: 'usage', delta_fp: 2.1, n: 10, reason: 'Holiday OUT: usage up' },
        { factor: 'dvp', delta_fp: 1.7, n: 8, reason: 'NYK allows more to SFs' },
      ],
    },
    {
      player: { id: 301, name: 'Jalen Brunson', position: 'PG' },
      team_id: 18,
      baseline_fp: 45.0,
      projected_fp: 42.4,
      delta: -2.6,
      confidence: 'medium',
      adjustments: [{ factor: 'pace', delta_fp: -2.6, n: 6, reason: 'Slow pace expected' }],
    },
  ],
  notes: ['note: no injury report on file yet'],
}
