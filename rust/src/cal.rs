//! Calendar math: days since 1970-01-01, no time zones (the same algorithms as reference/calendar.h).

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

pub fn month_len(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 29 } else { 28 },
    }
}

/// Monday = 0 ... Sunday = 6 (1970-01-01 was a Thursday).
pub fn weekday_mon0(days: i64) -> i64 {
    ((days + 3) % 7 + 7) % 7
}

/// The moon as one of 8 faces, computed exactly as the Bash version does (including its
/// truncating division for times before the reference new moon).
pub fn moon_face(t: i64) -> &'static str {
    let (r, syn) = (947182440i64, 2551443i64);
    match (((t - r) % syn) * 8 + syn / 2) / syn % 8 {
        0 => "🌑", 1 => "🌒", 2 => "🌓", 3 => "🌔",
        4 => "🌕", 5 => "🌖", 6 => "🌗", _ => "🌘",
    }
}

/// Local time now: (days since epoch, hour, minute).
pub fn now_local() -> (i64, i32, i32) {
    unsafe {
        let t = libc::time(core::ptr::null_mut());
        let mut tm: libc::tm = core::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        let days = days_from_civil(tm.tm_year as i64 + 1900, tm.tm_mon as i64 + 1, tm.tm_mday as i64);
        (days, tm.tm_hour, tm.tm_min)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        for z in -800_000..800_000i64 {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
            assert!(d >= 1 && d <= month_len(y, m));
        }
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(weekday_mon0(days_from_civil(2026, 12, 7)), 0); // a Monday
    }
}
