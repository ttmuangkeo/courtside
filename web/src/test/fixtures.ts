import type { Game, Matchup, PlayerPage, Schedule, TeamPage, TeamRef } from '../api'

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
        { position: 'G', pct: 8.2, games: 10 },
        { position: 'F', pct: -5.1, games: 10 },
        { position: 'C', pct: 1.1, games: 10 },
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
        { factor: 'usage', delta_fp: 2.1, n: 10, kept: 0.5, reason: '+2.1: Holiday is OUT' },
        {
          factor: 'dvp',
          delta_fp: 1.7,
          n: 8,
          kept: 0.44,
          reason: '+1.7: this opponent gives up 9% more FP per minute to forwards',
        },
      ],
      verdict: { call: 'start', note: 'big_night', driver: 'usage' },
      minutes: {
        usual: 34,
        expected: 39.4,
        bump: true,
        freed_by: [{ player: { id: 102, name: 'Jrue Holiday', position: 'PG' }, minutes: 30.1 }],
      },
    },
    {
      player: { id: 202, name: 'Derrick White', position: 'SG' },
      team_id: 2,
      baseline_fp: 21.0,
      projected_fp: 20.0,
      delta: -1.0,
      confidence: 'medium',
      adjustments: [
        {
          factor: 'dvp',
          delta_fp: -1.0,
          n: 8,
          kept: 0.44,
          reason: '-1.0: this opponent gives up 5% fewer FP per minute to guards',
        },
      ],
      verdict: { call: 'sit', note: null, driver: 'dvp' },
      minutes: { usual: 30, expected: 30, bump: false, freed_by: [] },
    },
    {
      player: { id: 203, name: 'Sam Hauser', position: 'SF' },
      team_id: 2,
      baseline_fp: 18.0,
      projected_fp: 17.0,
      delta: -1.0,
      confidence: 'low',
      adjustments: [],
      verdict: { call: 'sit', note: null, driver: null },
      minutes: { usual: 22, expected: 22, bump: false, freed_by: [] },
    },
    {
      player: { id: 301, name: 'Jalen Brunson', position: 'PG' },
      team_id: 18,
      baseline_fp: 45.0,
      projected_fp: 42.4,
      delta: -2.6,
      confidence: 'medium',
      adjustments: [
        { factor: 'pace', delta_fp: -2.6, n: 6, kept: 0.55, reason: '-2.6: slow pace expected' },
        {
          factor: 'head_to_head',
          delta_fp: -0.04,
          n: 3,
          kept: 0.13,
          reason: '-0.0: in 3 past games vs this opponent',
        },
      ],
      verdict: { call: 'start', note: null, driver: 'pace' },
      minutes: { usual: 35, expected: 35, bump: false, freed_by: [] },
    },
  ],
  notes: ['No injury report on file as of 2026-12-08 20:00 UTC — nobody is treated as OUT.'],
}

export const teamPage: TeamPage = {
  team: BOS,
  roster: [
    {
      player: { id: 101, name: 'Jayson Tatum', position: 'SF' },
      injury: { status: 'Out', comment: 'Wrist surgery', observed_at: '2026-12-06T12:00:00Z' },
    },
    { player: { id: 102, name: 'Derrick White', position: 'SG' }, injury: null },
  ],
  recent: [
    { game_id: 401, date: '2026-12-08', opponent: NYK, home: true, team_score: 112, opp_score: 104, result: 'W' },
    { game_id: 390, date: '2026-12-05', opponent: DEN, home: false, team_score: 99, opp_score: 103, result: 'L' },
  ],
}

const noStats = {
  minutes: null,
  pts: null,
  reb: null,
  ast: null,
  stl: null,
  blk: null,
  tov: null,
  fgm: null,
  fga: null,
  tpm: null,
  tpa: null,
  ftm: null,
  fta: null,
  fp: null,
}

export const playerPage: PlayerPage = {
  player: { id: 101, name: 'Jayson Tatum', position: 'SF' },
  team: BOS,
  injury: { status: 'Out', comment: 'Wrist surgery', observed_at: '2026-12-06T12:00:00Z' },
  injury_history: [
    { status: 'Out', comment: 'Wrist surgery', observed_at: '2026-12-06T12:00:00Z' },
    { status: 'Questionable', comment: 'Sore ankle', observed_at: '2026-11-20T12:00:00Z' },
  ],
  log: [
    {
      game_id: 401,
      date: '2026-12-08',
      opponent: NYK,
      home: true,
      started: true,
      dnp: null,
      minutes: 36,
      pts: 28,
      reb: 8,
      ast: 5,
      stl: 1,
      blk: 0,
      tov: 2,
      fgm: 10,
      fga: 20,
      tpm: 3,
      tpa: 8,
      ftm: 5,
      fta: 6,
      fp: 47.25,
    },
    { game_id: 390, date: '2026-12-05', opponent: DEN, home: false, started: false, dnp: "COACH'S DECISION", ...noStats },
  ],
}
