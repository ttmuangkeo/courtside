//! Box score lines (one per player per game).

use courtside_domain::{BoxScoreLine, GameId};

use crate::catalog::dedupe_last;
use crate::{Result, Store, small};

impl Store {
    /// Upsert box score lines keyed by `(game_id, player_id)`. Idempotent: a
    /// re-ingest of the same summary rewrites the same rows. A DNP line carries
    /// `dnp` and has all stat columns NULL.
    pub async fn upsert_box_lines(&self, lines: &[BoxScoreLine]) -> Result<()> {
        let lines = dedupe_last(lines, |l| (l.game, l.player));

        // One Vec per column; stat columns are nullable (None for DNP lines).
        let mut game_ids = Vec::new();
        let mut player_ids = Vec::new();
        let mut team_ids = Vec::new();
        let mut started = Vec::new();
        let mut dnp = Vec::new();
        let mut cols: [Vec<Option<i16>>; 17] = Default::default();
        for l in &lines {
            game_ids.push(l.game.0);
            player_ids.push(l.player.0);
            team_ids.push(l.team.0);
            started.push(l.started);
            dnp.push(l.dnp.clone());
            let vals: [Option<i16>; 17] = match &l.stats {
                None => [None; 17],
                Some(s) => [
                    Some(small("minutes", s.minutes)?),
                    Some(small("pts", s.pts)?),
                    Some(small("fgm", s.fgm)?),
                    Some(small("fga", s.fga)?),
                    Some(small("tpm", s.tpm)?),
                    Some(small("tpa", s.tpa)?),
                    Some(small("ftm", s.ftm)?),
                    Some(small("fta", s.fta)?),
                    Some(small("oreb", s.oreb)?),
                    Some(small("dreb", s.dreb)?),
                    Some(small("reb", s.reb)?),
                    Some(small("ast", s.ast)?),
                    Some(small("stl", s.stl)?),
                    Some(small("blk", s.blk)?),
                    Some(small("tov", s.tov)?),
                    Some(small("pf", s.pf)?),
                    Some(s.plus_minus),
                ],
            };
            for (col, v) in cols.iter_mut().zip(vals) {
                col.push(v);
            }
        }
        let [
            minutes,
            pts,
            fgm,
            fga,
            tpm,
            tpa,
            ftm,
            fta,
            oreb,
            dreb,
            reb,
            ast,
            stl,
            blk,
            tov,
            pf,
            plus_minus,
        ] = &cols;

        sqlx::query!(
            "INSERT INTO box_score_lines (
                 game_id, player_id, team_id, started, dnp, minutes, pts, fgm, fga, tpm, tpa,
                 ftm, fta, oreb, dreb, reb, ast, stl, blk, tov, pf, plus_minus)
             SELECT * FROM UNNEST(
                 $1::bigint[], $2::bigint[], $3::bigint[], $4::bool[], $5::text[],
                 $6::smallint[], $7::smallint[], $8::smallint[], $9::smallint[],
                 $10::smallint[], $11::smallint[], $12::smallint[], $13::smallint[],
                 $14::smallint[], $15::smallint[], $16::smallint[], $17::smallint[],
                 $18::smallint[], $19::smallint[], $20::smallint[], $21::smallint[],
                 $22::smallint[])
             ON CONFLICT (game_id, player_id) DO UPDATE SET
                 team_id = EXCLUDED.team_id, started = EXCLUDED.started, dnp = EXCLUDED.dnp,
                 minutes = EXCLUDED.minutes, pts = EXCLUDED.pts, fgm = EXCLUDED.fgm,
                 fga = EXCLUDED.fga, tpm = EXCLUDED.tpm, tpa = EXCLUDED.tpa,
                 ftm = EXCLUDED.ftm, fta = EXCLUDED.fta, oreb = EXCLUDED.oreb,
                 dreb = EXCLUDED.dreb, reb = EXCLUDED.reb, ast = EXCLUDED.ast,
                 stl = EXCLUDED.stl, blk = EXCLUDED.blk, tov = EXCLUDED.tov,
                 pf = EXCLUDED.pf, plus_minus = EXCLUDED.plus_minus",
            &game_ids,
            &player_ids,
            &team_ids,
            &started,
            &dnp as &[Option<String>],
            minutes as &[Option<i16>],
            pts as &[Option<i16>],
            fgm as &[Option<i16>],
            fga as &[Option<i16>],
            tpm as &[Option<i16>],
            tpa as &[Option<i16>],
            ftm as &[Option<i16>],
            fta as &[Option<i16>],
            oreb as &[Option<i16>],
            dreb as &[Option<i16>],
            reb as &[Option<i16>],
            ast as &[Option<i16>],
            stl as &[Option<i16>],
            blk as &[Option<i16>],
            tov as &[Option<i16>],
            pf as &[Option<i16>],
            plus_minus as &[Option<i16>],
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Whether any box score line exists for the game.
    pub async fn has_box_lines(&self, game: GameId) -> Result<bool> {
        let exists = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM box_score_lines WHERE game_id = $1) AS "exists!""#,
            game.0
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(exists)
    }
}
