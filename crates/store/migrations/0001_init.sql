-- Courtside initial schema.
--
-- Foreign-key policy (deliberate):
--   * games -> teams / venues are real FKs: a game is meaningless without them,
--     and ingest upserts catalog rows before games.
--   * players.team_id is a plain nullable bigint with NO FK. The league-wide
--     injuries feed upserts players for all 30 teams before any Team row exists
--     on a fresh database, so an FK would make that ingest fail.
--   * Fact tables (box_score_lines, lineups, injury_snapshots) have NO FKs.
--     A game summary can be ingested before the scoreboard that introduces its
--     game/players, and those upserts must never fail on ordering.

CREATE TABLE teams (
    id           bigint PRIMARY KEY,
    abbreviation text NOT NULL,
    name         text NOT NULL
);

CREATE TABLE venues (
    id   bigint PRIMARY KEY,
    name text NOT NULL,
    city text
);

CREATE TABLE players (
    id       bigint PRIMARY KEY,
    name     text NOT NULL,
    position text,
    team_id  bigint -- no FK, see header
);

CREATE TABLE games (
    id        bigint PRIMARY KEY,
    tip_at    timestamptz NOT NULL,
    -- NBA "game day" in US Eastern time (see domain::nba_game_date); stored so
    -- day queries are a plain indexed equality.
    game_date date NOT NULL,
    home_id   bigint NOT NULL REFERENCES teams (id),
    away_id   bigint NOT NULL REFERENCES teams (id),
    venue_id  bigint REFERENCES venues (id),
    status    text NOT NULL
);
CREATE INDEX games_game_date_idx ON games (game_date);

-- One row per player per game. A DNP line has dnp set and all stats NULL.
CREATE TABLE box_score_lines (
    game_id    bigint   NOT NULL,
    player_id  bigint   NOT NULL,
    team_id    bigint   NOT NULL,
    started    boolean  NOT NULL,
    dnp        text,
    minutes    smallint,
    pts        smallint,
    fgm        smallint,
    fga        smallint,
    tpm        smallint,
    tpa        smallint,
    ftm        smallint,
    fta        smallint,
    oreb       smallint,
    dreb       smallint,
    reb        smallint,
    ast        smallint,
    stl        smallint,
    blk        smallint,
    tov        smallint,
    pf         smallint,
    plus_minus smallint,
    PRIMARY KEY (game_id, player_id)
);

-- Append-only history: a row is written only when status/comment changes.
CREATE TABLE injury_snapshots (
    id          bigserial PRIMARY KEY,
    player_id   bigint      NOT NULL,
    team_id     bigint,
    status      text        NOT NULL,
    comment     text,
    observed_at timestamptz NOT NULL
);
CREATE INDEX injury_snapshots_player_idx ON injury_snapshots (player_id, observed_at DESC);

CREATE TABLE lineups (
    game_id      bigint      NOT NULL,
    team_id      bigint      NOT NULL,
    player_id    bigint      NOT NULL,
    confirmed_at timestamptz NOT NULL,
    source       text        NOT NULL,
    PRIMARY KEY (game_id, player_id)
);

-- Index of archived raw ESPN responses (the bytes live on disk at `path`).
CREATE TABLE raw_responses (
    id         bigserial PRIMARY KEY,
    endpoint   text        NOT NULL,
    params     jsonb       NOT NULL,
    fetched_at timestamptz NOT NULL,
    sha256     text        NOT NULL,
    path       text        NOT NULL,
    bytes      bigint      NOT NULL
);
CREATE INDEX raw_responses_endpoint_idx ON raw_responses (endpoint, fetched_at DESC);
-- Backs the (fetched_at, id) keyset pagination in Store::raw_page.
CREATE INDEX raw_responses_keyset_idx ON raw_responses (fetched_at, id);
