//! ISO-8601 instants on the sim timeline.
//!
//! Filed documents carry their departure as an ISO string (Python's
//! `datetime.isoformat()`, e.g. `2026-12-01T00:00:00+00:00`). This module reads
//! and writes that form without a date library: the proleptic Gregorian calendar
//! is a few lines of integer arithmetic, and [`SimTime`] is microseconds since the
//! Unix epoch, so the round trip is exact.

use hv_core::time::SimTime;

const US_PER_S: i64 = 1_000_000;
const S_PER_DAY: i64 = 86_400;

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The date of a day count since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// Why an ISO string was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IsoError {
    /// The text is not shaped like an instant.
    Malformed(String),
    /// One field is not a number.
    Field { what: &'static str, text: String },
}

impl core::fmt::Display for IsoError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("not an ISO-8601 instant: ")?;
        match self {
            Self::Malformed(text) => write!(f, "{text:?}"),
            // The field, then its text, quoted as one string (the wording every
            // engine version has reported).
            Self::Field { what, text } => write!(f, "{:?}", format!("{what} {text:?}")),
        }
    }
}

impl std::error::Error for IsoError {}

fn num(s: &str, what: &'static str) -> Result<i64, IsoError> {
    let bad = || IsoError::Field {
        what,
        text: s.to_string(),
    };
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    s.parse().map_err(|_| bad())
}

/// Parse `YYYY-MM-DD[T ]HH:MM[:SS[.ffffff]][Z|+HH:MM|-HH:MM]`. An instant without
/// an offset is read as UTC (the engine has no other zone).
pub fn parse(text: &str) -> Result<SimTime, IsoError> {
    let bad = || IsoError::Malformed(text.to_string());
    let (date, rest) = text.split_at_checked(10).ok_or_else(bad)?;
    let mut dp = date.split('-');
    let (y, m, d) = (
        num(dp.next().ok_or_else(bad)?, "year")?,
        num(dp.next().ok_or_else(bad)?, "month")?,
        num(dp.next().ok_or_else(bad)?, "day")?,
    );
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return Err(bad());
    }
    let mut micros = days_from_civil(y, m, d) * S_PER_DAY * US_PER_S;
    if rest.is_empty() {
        return Ok(SimTime(micros));
    }
    let rest = rest
        .strip_prefix('T')
        .or_else(|| rest.strip_prefix(' '))
        .ok_or_else(bad)?;
    // Split the offset off the end.
    let (clock, offset_s) = if let Some(c) = rest.strip_suffix('Z') {
        (c, 0)
    } else if let Some(i) = rest.rfind(['+', '-']) {
        let (c, off) = rest.split_at(i);
        let sign = if off.starts_with('-') { -1 } else { 1 };
        let mut op = off[1..].split(':');
        let oh = num(op.next().ok_or_else(bad)?, "offset hours")?;
        let om = op.next().map_or(Ok(0), |s| num(s, "offset minutes"))?;
        (c, sign * (oh * 3600 + om * 60))
    } else {
        (rest, 0)
    };
    let mut cp = clock.split(':');
    let h = num(cp.next().ok_or_else(bad)?, "hour")?;
    let mi = num(cp.next().ok_or_else(bad)?, "minute")?;
    let (s, frac_us) = match cp.next() {
        None => (0, 0),
        Some(sec) => match sec.split_once('.') {
            None => (num(sec, "second")?, 0),
            Some((whole, frac)) => {
                if frac.len() > 6 {
                    return Err(bad());
                }
                let f = num(frac, "fraction")? * 10_i64.pow(6 - frac.len() as u32);
                (num(whole, "second")?, f)
            }
        },
    };
    if cp.next().is_some() || h > 23 || mi > 59 || s > 59 {
        return Err(bad());
    }
    micros += ((h * 3600 + mi * 60 + s) - offset_s) * US_PER_S + frac_us;
    Ok(SimTime(micros))
}

/// Python's `datetime.isoformat()` for an aware UTC instant: `+00:00`, and a
/// microsecond field only when it is non-zero.
pub fn format(t: SimTime) -> String {
    let us = t.0.rem_euclid(US_PER_S);
    let secs = t.0.div_euclid(US_PER_S);
    let (days, sod) = (secs.div_euclid(S_PER_DAY), secs.rem_euclid(S_PER_DAY));
    let (y, m, d) = civil_from_days(days);
    let (h, mi, s) = (sod / 3600, sod % 3600 / 60, sod % 60);
    if us == 0 {
        format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}+00:00")
    } else {
        format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{us:06}+00:00")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_isoformat_round_trips() {
        let t = parse("2026-12-01T00:00:00+00:00").unwrap();
        assert_eq!(t, SimTime(1_796_083_200_000_000));
        assert_eq!(format(t), "2026-12-01T00:00:00+00:00");
        let t2 = SimTime(1_796_083_200_000_001);
        assert_eq!(format(t2), "2026-12-01T00:00:00.000001+00:00");
        assert_eq!(parse(&format(t2)).unwrap(), t2);
    }

    #[test]
    fn offsets_and_variants() {
        let utc = parse("2026-12-01T05:17:00Z").unwrap();
        assert_eq!(parse("2026-12-01T00:17:00-05:00").unwrap(), utc);
        assert_eq!(parse("2026-12-01 05:17:00").unwrap(), utc);
        assert_eq!(parse("2026-12-01T05:17").unwrap(), utc);
        assert_eq!(
            parse("1969-12-31T23:59:59.5+00:00").unwrap(),
            SimTime(-500_000)
        );
        assert_eq!(
            format(SimTime(-500_000)),
            "1969-12-31T23:59:59.500000+00:00"
        );
        assert!(parse("2026-13-01T00:00:00").is_err());
        assert!(parse("yesterday").is_err());
    }
}
