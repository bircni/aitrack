pub use aitrack_pricing::timestamp::iso_millis;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

use crate::day::Day;

/// Written on machine files whose zone has no name or is unrecoverable; deliberately not an IANA name.
pub const UNKNOWN_TIMEZONE: &str = "unknown";

/// The current instant and the zone local calendar days are counted in.
///
/// Passed in rather than read from the process, so tests pin both instead of mutating `TZ`.
#[derive(Clone, Debug)]
pub struct Clock {
    now: Option<Timestamp>,
    zone: TimeZone,
}

impl Clock {
    #[must_use]
    pub fn system() -> Self {
        Self { now: None, zone: TimeZone::system() }
    }

    /// The real time, with days counted in `zone`.
    ///
    /// # Errors
    ///
    /// When the zone is not in the time zone database.
    pub fn in_zone(zone: &str) -> Result<Self, jiff::Error> {
        Ok(Self { now: None, zone: TimeZone::get(zone)? })
    }

    /// # Errors
    ///
    /// When the zone is not in the time zone database.
    pub fn fixed(now: Timestamp, zone: &str) -> Result<Self, jiff::Error> {
        Ok(Self { now: Some(now), zone: TimeZone::get(zone)? })
    }

    /// A zone resolved elsewhere, such as from a database other than the system's.
    #[must_use]
    pub const fn with_zone(now: Option<Timestamp>, zone: TimeZone) -> Self {
        Self { now, zone }
    }

    #[must_use]
    pub fn now(&self) -> Timestamp {
        self.now.unwrap_or_else(Timestamp::now)
    }

    #[must_use]
    pub const fn zone(&self) -> &TimeZone {
        &self.zone
    }

    /// The IANA name recorded on machine files and in cache keys, [`UNKNOWN_TIMEZONE`] when the zone has
    /// none (`TZ=AEST-10`): `UTC` there would have other machines count this one's days on the wrong calendar.
    #[must_use]
    pub fn zone_name(&self) -> &str {
        self.zone.iana_name().unwrap_or(UNKNOWN_TIMEZONE)
    }

    #[must_use]
    pub fn today(&self) -> Day {
        self.local_day(self.now())
    }

    #[must_use]
    pub fn local_day(&self, instant: Timestamp) -> Day {
        instant.to_zoned_datetime(self.zone.clone()).date().into()
    }

    /// The local day of a log timestamp, or `None` when it is not a time.
    #[must_use]
    pub fn parse_local_day(&self, text: &str) -> Option<Day> {
        self.parse_timestamp(text).map(|instant| self.local_day(instant))
    }

    /// The ISO forms the logs use.
    ///
    /// A date alone is UTC midnight, a date and time without an offset is local time, and a day
    /// up to 31 rolls into the next month (`2026-02-30` is March 2).
    #[must_use]
    pub fn parse_timestamp(&self, text: &str) -> Option<Timestamp> {
        aitrack_pricing::timestamp::parse_timestamp(text, &self.zone)
    }
}

/// `now`, or just after `previous` when a clock ran ahead, so a change wins over the one it replaces.
#[must_use]
pub fn dated_after(previous: Timestamp, now: Timestamp) -> Timestamp {
    previous.checked_add(1.millisecond()).map_or(now, |after| after.max(now))
}

/// The instant `ms` milliseconds after the epoch, `None` when jiff cannot hold it.
#[must_use]
pub fn from_millis(ms: f64) -> Option<Timestamp> {
    if !ms.is_finite() {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "drops the fraction; anything out of range saturates and is rejected below"
    )]
    let ms = ms as i64;
    Timestamp::from_millisecond(ms).ok()
}

/// The calendar date in a recorded zone, or `None` when it was never recorded or is not a real IANA name.
#[must_use]
pub fn calendar_date_in_zone(zone: &str, now: Timestamp) -> Option<Day> {
    if zone.is_empty() || zone == UNKNOWN_TIMEZONE {
        return None;
    }
    let zone = TimeZone::get(zone).ok()?;
    Some(now.to_zoned_datetime(zone).date().into())
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::{Clock, calendar_date_in_zone, iso_millis};

    #[test]
    fn parses_timestamps_as_recorded_in_every_fixture_zone() {
        let rows: Vec<(String, String, Option<i64>, Option<String>)> =
            serde_json::from_str(include_str!("../tests/fixtures/parsing/timestamps.json")).unwrap();
        for (text, zone, millis, day) in rows {
            let clock = Clock::in_zone(&zone).unwrap();
            let parsed = clock.parse_timestamp(&text);
            assert_eq!(parsed.map(Timestamp::as_millisecond), millis, "{text:?} in {zone}");
            assert_eq!(clock.parse_local_day(&text).map(|d| d.to_string()), day, "{text:?} in {zone}");
        }
    }

    #[test]
    fn writes_iso_milliseconds_and_names_recorded_zones() {
        let instant: Timestamp = "2026-03-08T10:00:00.5Z".parse().unwrap();
        assert_eq!(iso_millis(instant), "2026-03-08T10:00:00.500Z");
        assert_eq!(calendar_date_in_zone("Pacific/Kiritimati", instant).unwrap().to_string(), "2026-03-09");
        for zone in ["", "unknown", "Mars/Olympus"] {
            assert_eq!(calendar_date_in_zone(zone, instant), None);
        }
        let clock = Clock::fixed(instant, "Pacific/Midway").unwrap();
        assert_eq!((clock.zone_name(), clock.today().to_string()), ("Pacific/Midway", "2026-03-07".to_owned()));
    }
}
