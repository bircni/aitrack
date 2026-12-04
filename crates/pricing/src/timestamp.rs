//! Timestamps as the pricing files carry them, read the way JavaScript's `Date` reads them.

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

/// `new Date(text)` for ISO dates and date-times.
///
/// A date alone is UTC midnight, a date and time without an offset is in `local`, and a day
/// up to 31 rolls into the next month as V8 does (`2026-02-30` is March 2).
#[must_use]
pub fn parse_timestamp(text: &str, local: &TimeZone) -> Option<Timestamp> {
    let mut parser = Parser(text.as_bytes());
    let year = i16::try_from(parser.digits(4)?).ok()?;
    parser.expect(b'-')?;
    let month = i8::try_from(parser.digits(2)?).ok()?;
    parser.expect(b'-')?;
    let day = parser.digits(2)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let date = Date::new(year, month, 1).ok()?.checked_add(i64::from(day - 1).days()).ok()?;
    if parser.done() || matches!(parser.0, [b'Z']) {
        return date.to_zoned_datetime(TimeZone::UTC).ok().map(|zoned| zoned.timestamp());
    }
    parser.expect_any(b"T ")?;
    let hour = parser.digits(2)?;
    parser.expect(b':')?;
    let minute = parser.digits(2)?;
    let (mut second, mut millis) = (0, 0);
    if parser.peek() == Some(b':') {
        parser.expect(b':')?;
        second = parser.digits(2)?;
        if parser.peek() == Some(b'.') {
            parser.expect(b'.')?;
            millis = parser.fraction_millis()?;
        }
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let time =
        Time::new(i8::try_from(hour).ok()?, i8::try_from(minute).ok()?, i8::try_from(second).ok()?, millis * 1_000_000)
            .ok()?;
    let civil = DateTime::from_parts(date, time);
    let zone = match parser.peek() {
        None => local.clone(),
        Some(b'Z') => {
            parser.expect(b'Z')?;
            TimeZone::UTC
        }
        Some(sign @ (b'+' | b'-')) => {
            parser.expect(sign)?;
            let hours = parser.digits(2)?;
            if parser.peek() == Some(b':') {
                parser.expect(b':')?;
            }
            let minutes = parser.digits(2)?;
            let seconds = (hours * 3600 + minutes * 60) * if sign == b'-' { -1 } else { 1 };
            TimeZone::fixed(jiff::tz::Offset::from_seconds(seconds).ok()?)
        }
        Some(_) => return None,
    };
    if !parser.done() {
        return None;
    }
    // `to_zoned` resolves a skipped local time forward and a repeated one to the earlier offset, as JS does.
    civil.to_zoned_datetime(zone).ok().map(|zoned| zoned.timestamp())
}

/// Without an offset, UTC: a pack means the same on every machine.
pub(crate) fn parse(text: &str) -> Option<Timestamp> {
    parse_timestamp(text, &TimeZone::UTC)
}

/// `Date.prototype.toISOString`: always milliseconds and `Z`.
#[must_use]
pub fn iso_millis(instant: Timestamp) -> String {
    instant.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

struct Parser<'a>(&'a [u8]);

impl Parser<'_> {
    const fn peek(&self) -> Option<u8> {
        self.0.first().copied()
    }

    const fn done(&self) -> bool {
        self.0.is_empty()
    }

    fn expect(&mut self, byte: u8) -> Option<()> {
        self.expect_any(&[byte])
    }

    fn expect_any(&mut self, bytes: &[u8]) -> Option<()> {
        let (&first, rest) = self.0.split_first()?;
        bytes.contains(&first).then(|| self.0 = rest)
    }

    fn digits(&mut self, count: usize) -> Option<i32> {
        let (head, rest) = self.0.split_at_checked(count)?;
        if !head.iter().all(u8::is_ascii_digit) {
            return None;
        }
        self.0 = rest;
        head.iter().try_fold(0i32, |acc, digit| acc.checked_mul(10)?.checked_add(i32::from(digit - b'0')))
    }

    /// Any number of fraction digits, truncated to milliseconds.
    fn fraction_millis(&mut self) -> Option<i32> {
        let count = self.0.iter().take_while(|b| b.is_ascii_digit()).count();
        if count == 0 {
            return None;
        }
        let mut millis = 0;
        for i in 0..3 {
            millis = millis * 10 + self.0.get(i).filter(|_| i < count).map_or(0, |b| i32::from(b - b'0'));
        }
        self.0 = &self.0[count..];
        Some(millis)
    }
}
