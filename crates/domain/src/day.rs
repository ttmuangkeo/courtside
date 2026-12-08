use chrono::{DateTime, Datelike, NaiveDate, Utc};

/// The NBA "game date": the America/New_York calendar date of tip-off.
///
/// Late West-coast tips cross midnight UTC, so the UTC date would put them on
/// the wrong day; ET is the league's scheduling convention and handles DST.
pub fn nba_game_date(tip_at: DateTime<Utc>) -> NaiveDate {
    tip_at
        .with_timezone(&chrono_tz::America::New_York)
        .date_naive()
}

/// October 1 opening the NBA season that `date` falls in (the latest October 1 on or before it).
pub fn season_start(date: NaiveDate) -> NaiveDate {
    let year = if date.month() >= 10 {
        date.year()
    } else {
        date.year() - 1
    };
    NaiveDate::from_ymd_opt(year, 10, 1).expect("October 1 is a valid date")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn season_start_is_previous_october_first() {
        assert_eq!(season_start(d(2026, 12, 8)), d(2026, 10, 1));
        assert_eq!(season_start(d(2027, 4, 2)), d(2026, 10, 1));
        assert_eq!(season_start(d(2026, 10, 1)), d(2026, 10, 1));
        assert_eq!(season_start(d(2026, 9, 30)), d(2025, 10, 1));
    }

    #[test]
    fn late_tip_belongs_to_previous_et_date() {
        let tip = "2026-12-07T02:00:00Z".parse().unwrap();
        assert_eq!(nba_game_date(tip), d(2026, 12, 6));
        let day = "2026-12-06T20:30:00Z".parse().unwrap();
        assert_eq!(nba_game_date(day), d(2026, 12, 6));
    }

    #[test]
    fn dst_is_not_a_fixed_offset() {
        // EDT (UTC-4)
        assert_eq!(
            nba_game_date("2026-07-01T03:30:00Z".parse().unwrap()),
            d(2026, 6, 30)
        );
        // EST (UTC-5) midnight boundary
        assert_eq!(
            nba_game_date("2026-12-07T04:59:00Z".parse().unwrap()),
            d(2026, 12, 6)
        );
        assert_eq!(
            nba_game_date("2026-12-07T05:00:00Z".parse().unwrap()),
            d(2026, 12, 7)
        );
    }
}
