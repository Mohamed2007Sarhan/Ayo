//! Small, dependency-free calendar helpers (UTC civil dates) and natural-language reminder parsing.
use regex::Regex;
use std::sync::OnceLock;

pub const DAY: i64 = 86_400;

/// Days since 1970-01-01 -> (year, month, day).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m { 1 | 3 | 5 | 7 | 8 | 10 | 12 => 31, 4 | 6 | 9 | 11 => 30, _ => if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 29 } else { 28 } }
}

/// Same time of day, one calendar month later (day clamped, e.g. Jan 31 -> Feb 28/29).
pub fn add_month(ts: i64) -> i64 {
    let (y, m, d) = civil_from_days(ts.div_euclid(DAY));
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    days_from_civil(ny, nm, d.min(days_in_month(ny, nm))) * DAY + ts.rem_euclid(DAY)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedWhen { pub due_at: i64, pub recur: &'static str }

/// Parse phrases like "in 10 minutes", "tomorrow at 9", "at 14:30", "every day at 8am", "weekly".
/// `tz_offset_secs` is the user's UTC offset so "tomorrow 9am" means their 9am. Returns None if unparseable.
pub fn parse_when(text: &str, now: i64, tz_offset_secs: i64) -> Option<ParsedWhen> {
    static REL: OnceLock<Regex> = OnceLock::new();
    static CLOCK: OnceLock<Regex> = OnceLock::new();
    let rel = REL.get_or_init(|| Regex::new(r"\bin\s+(\d{1,4})\s*(min(?:ute)?s?|h(?:ou)?rs?|hours?|days?|weeks?)\b").unwrap());
    let clock = CLOCK.get_or_init(|| Regex::new(r"\b(?:at\s+)?(\d{1,2})(?::(\d{2}))?\s*(am|pm)?\b").unwrap());
    let t = text.to_lowercase();
    let recur = if t.contains("every day") || t.contains("daily") { "daily" } else if t.contains("every week") || t.contains("weekly") { "weekly" } else if t.contains("every month") || t.contains("monthly") { "monthly" } else { "none" };

    if let Some(c) = rel.captures(&t) {
        let n: i64 = c[1].parse().ok()?;
        let unit = &c[2];
        let secs = if unit.starts_with("min") { 60 } else if unit.starts_with('h') { 3600 } else if unit.starts_with("day") { DAY } else { 7 * DAY };
        return Some(ParsedWhen { due_at: now + n * secs, recur });
    }
    // Time of day (explicit "at ..", "HH:MM", or "9am"); a bare number is not a time.
    let mut hm: Option<(i64, i64)> = None;
    for c in clock.captures_iter(&t) {
        let has_at = c.get(0).unwrap().as_str().trim_start().starts_with("at");
        if c.get(2).is_none() && c.get(3).is_none() && !has_at { continue; }
        let mut h: i64 = c[1].parse().ok()?;
        let m: i64 = c.get(2).map(|x| x.as_str().parse().unwrap_or(0)).unwrap_or(0);
        match c.get(3).map(|x| x.as_str()) { Some("pm") if h < 12 => h += 12, Some("am") if h == 12 => h = 0, _ => {} }
        if h > 23 || m > 59 { return None; }
        hm = Some((h, m));
        break;
    }
    let local_now = now + tz_offset_secs;
    let today_midnight = local_now.div_euclid(DAY) * DAY;
    let (h, m) = hm.unwrap_or((9, 0));
    let tod = h * 3600 + m * 60;
    let day_offset = if t.contains("tomorrow") { Some(1) } else if t.contains("today") { Some(0) } else { None };
    if day_offset.is_none() && hm.is_none() && recur == "none" { return None; }
    let mut due_local = today_midnight + day_offset.unwrap_or(0) * DAY + tod;
    if day_offset.is_none() && due_local <= local_now { due_local += DAY; } // "at 14:30" / "daily at 8" = next occurrence
    if day_offset == Some(0) && due_local <= local_now { return None; } // "today at 8" already passed
    Some(ParsedWhen { due_at: due_local - tz_offset_secs, recur })
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1_767_268_800; // 2026-01-01T12:00:00Z

    #[test]
    fn civil_roundtrip() {
        for d in [-1000i64, 0, 365, 10_000, 20_454, 40_000] {
            let (y, m, dd) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, dd), d);
        }
        assert_eq!(civil_from_days(20_454), (2026, 1, 1));
    }
    #[test]
    fn month_arithmetic_clamps() {
        let jan31 = days_from_civil(2026, 1, 31) * DAY + 3600;
        assert_eq!(add_month(jan31), days_from_civil(2026, 2, 28) * DAY + 3600);
        let dec = days_from_civil(2026, 12, 15) * DAY;
        assert_eq!(add_month(dec), days_from_civil(2027, 1, 15) * DAY);
        assert_eq!(add_month(days_from_civil(2028, 1, 31) * DAY), days_from_civil(2028, 2, 29) * DAY);
    }
    #[test]
    fn relative_phrases() {
        assert_eq!(parse_when("remind me in 10 minutes", NOW, 0).unwrap().due_at, NOW + 600);
        assert_eq!(parse_when("in 2 hours", NOW, 0).unwrap().due_at, NOW + 7200);
        assert_eq!(parse_when("in 3 days", NOW, 0).unwrap().due_at, NOW + 3 * DAY);
    }
    #[test]
    fn clock_phrases_respect_timezone() {
        // 12:00Z is 14:00 at UTC+2. "tomorrow at 9" = 09:00 local = 07:00Z next day.
        let p = parse_when("tomorrow at 9", NOW, 7200).unwrap();
        assert_eq!(p.due_at, NOW - 12 * 3600 + DAY + 7 * 3600);
        // "at 15:30" is later today (local), "at 13:00" already passed so it means tomorrow.
        assert_eq!(parse_when("at 15:30", NOW, 7200).unwrap().due_at, NOW + 5400); // 15:30 local = 13:30Z
        assert_eq!(parse_when("at 13:00", NOW, 7200).unwrap().due_at, NOW + 23 * 3600); // 13:00 local passed -> tomorrow 11:00Z
        assert_eq!(parse_when("tomorrow 8pm", NOW, 0).unwrap().due_at, NOW - 12 * 3600 + DAY + 20 * 3600);
        assert_eq!(parse_when("tomorrow 12am", NOW, 0).unwrap().due_at, NOW - 12 * 3600 + DAY);
    }
    #[test]
    fn recurring_and_rejections() {
        let p = parse_when("every day at 8am", NOW, 0).unwrap();
        assert_eq!((p.recur, p.due_at), ("daily", NOW - 12 * 3600 + DAY + 8 * 3600));
        assert_eq!(parse_when("weekly", NOW, 0).unwrap().recur, "weekly");
        assert!(parse_when("buy milk", NOW, 0).is_none());
        assert!(parse_when("call at 25:00", NOW, 0).is_none());
        assert!(parse_when("today at 8am", NOW, 0).is_none(), "already passed");
        assert!(parse_when("take 5 apples", NOW, 0).is_none(), "bare numbers are not times");
    }
}
