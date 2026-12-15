// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! UTC dates without a time zone database: `%Y-%m-%dT%H:%M:%SZ` (Python's `time.strftime(..., time.gmtime())`), the
//! form the plugins keep in their records.
//!
//! ```
//! assert_eq!(dk::time::iso(0), "1970-01-01T00:00:00Z");
//! assert_eq!(dk::time::parse_iso("2000-02-29T00:00:00Z"), Some(951_782_400));
//! ```

/// Seconds since 1970-01-01 UTC now (0 when the clock is before it).
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// `%Y-%m-%dT%H:%M:%SZ` of seconds since 1970.
pub fn iso(secs: i64) -> String {
    let (y, m, d) = civil(secs.div_euclid(86400));
    let rest = secs.rem_euclid(86400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// [`iso`] of now.
pub fn now_iso() -> String {
    iso(now_secs())
}

/// Seconds since 1970 of `YYYY-MM-DDTHH:MM:SSZ` exactly; `None` for anything else or a date that does not exist.
pub fn parse_iso(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    let shape = b.len() == 20
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            19 => *c == b'Z',
            _ => c.is_ascii_digit(),
        });
    if !shape {
        return None;
    }
    let n = |from: usize, to: usize| text[from..to].parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (hh, mm, ss) = (n(11, 13)?, n(14, 16)?, n(17, 19)?);
    if !(1..=12).contains(&m)
        || d < 1
        || hh > 23
        || mm > 59
        || ss > 59
        || civil(days(y, m, d)) != (y, m, d)
    {
        return None;
    }
    Some(days(y, m, d) * 86400 + hh * 3600 + mm * 60 + ss)
}

/// (year, month, day) of days since 1970-01-01 (H. Hinnant's algorithm).
pub fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// Days since 1970-01-01 of a date (H. Hinnant's algorithm).
pub fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn known_dates() {
        assert_eq!(iso(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso(-1), "1969-12-31T23:59:59Z");
        assert_eq!(parse_iso("2000-02-29T00:00:00Z"), Some(951_782_400));
        for bad in [
            "2001-02-29T00:00:00Z",
            "2000-13-01T00:00:00Z",
            "2000-01-01T24:00:00Z",
            "2000-01-01 00:00:00Z",
            "2000-01-01T00:00:00",
            "２000-01-01T00:00:00Z",
            "",
        ] {
            assert_eq!(parse_iso(bad), None, "{bad}");
        }
    }

    proptest! {
        #[test]
        fn iso_round_trips(secs in -62_135_596_800i64..253_402_300_799) {
            prop_assert_eq!(parse_iso(&iso(secs)), Some(secs));
        }

        #[test]
        fn parse_never_panics(text in "\\PC{0,24}") {
            let _ = parse_iso(&text);
        }
    }
}
