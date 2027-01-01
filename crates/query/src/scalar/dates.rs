use super::*;
use chrono::{Datelike, Days, Months, NaiveDate, Weekday};
use regex::Regex;
use std::sync::LazyLock;

pub(super) fn naive(d: Date) -> NaiveDate {
    let (y, m, d) = d.ymd();
    NaiveDate::from_ymd_opt(y.into(), m.into(), d.into()).expect("valid ledger date")
}

fn date(y: i64, m: i64, d: i64) -> Option<Date> {
    Date::new(y.try_into().ok()?, m.try_into().ok()?, d.try_into().ok()?).ok()
}

fn ledger_date(d: NaiveDate) -> Option<Date> {
    date(d.year().into(), d.month().into(), d.day().into())
}

pub(super) fn as_date(v: &V) -> Option<Date> {
    match v {
        V::Date(date) => Some(*date),
        V::Str(s) => {
            let mut fields = s.split('-');
            let (y, m, d) = (fields.next()?, fields.next()?, fields.next()?);
            if y.chars().count() != 4
                || m.chars().count() > 2
                || d.chars().count() > 2
                || fields.next().is_some()
            {
                return None;
            }
            let number = |s: &str| -> Option<i64> {
                s.chars()
                    .map(numbers::digit)
                    .collect::<Option<String>>()?
                    .parse()
                    .ok()
            };
            date(number(y)?, number(m)?, number(d)?)
        }
        _ => None,
    }
}

pub(super) fn interval(s: &str) -> Option<(i64, i64)> {
    let split = s.find(|c: char| c.is_ascii_whitespace())?;
    let amount: i64 = s[..split].parse().ok()?;
    let unit = s[split..].trim_start_matches(|c: char| c.is_ascii_whitespace());
    match unit {
        "day" | "days" => Some((0, amount)),
        "month" | "months" => Some((amount, 0)),
        "year" | "years" => Some((amount.checked_mul(12)?, 0)),
        _ => None,
    }
}

fn shift(date: NaiveDate, months: i64, days: i64) -> Option<NaiveDate> {
    let m = Months::new(months.unsigned_abs().try_into().ok()?);
    let d = Days::new(days.unsigned_abs());
    let date = if months >= 0 {
        date.checked_add_months(m)
    } else {
        date.checked_sub_months(m)
    }?;
    if days >= 0 {
        date.checked_add_days(d)
    } else {
        date.checked_sub_days(d)
    }
}

pub(super) fn shift_date(date: Date, months: i64, days: i64, pos: usize) -> Result<V> {
    if months == 0 && i32::try_from(days).is_err() {
        return Err(days_overflow(pos));
    }
    shift(naive(date), months, days)
        .and_then(ledger_date)
        .map(V::Date)
        .ok_or_else(|| Error::new("OverflowError", pos, "date value out of range"))
}

pub(super) fn days_overflow(pos: usize) -> Error {
    Error::new(
        "OverflowError",
        pos,
        "Python int too large to convert to C int",
    )
}

fn bin(period: (i64, i64), source: Date, origin: Date, pos: usize) -> Result<V> {
    let (months, days) = period;
    if months < 0 || months == 0 && days < 0 {
        return Ok(V::Null);
    }
    let (source, origin) = (naive(source), naive(origin));
    let overflows = || Error::new("OverflowError", pos, "date value out of range");
    if months == 0 {
        if days == 0 {
            return Err(Error::new("ZeroDivisionError", pos, "float modulo by zero"));
        }
        let delta = source.signed_duration_since(origin).num_days();
        return shift(source, 0, -delta.rem_euclid(days))
            .and_then(ledger_date)
            .map(V::Date)
            .ok_or_else(overflows);
    }
    if source == origin {
        return Ok(V::Date(ledger_date(origin).expect("valid origin")));
    }
    let forward = source > origin;
    let direction = if forward { 1 } else { -1 };
    let mut boundary = origin;
    loop {
        // A stable day does not require visiting intervening months.
        if days == 0 && boundary.day() <= 28 {
            let offset = i64::from(
                (source.year() - boundary.year()) * 12 + source.month() as i32
                    - boundary.month() as i32,
            );
            let before_boundary =
                source.day() < boundary.day() || forward && source.day() == boundary.day();
            let steps = (offset - i64::from(before_boundary)).div_euclid(months);
            boundary = shift(
                boundary,
                steps.checked_mul(months).ok_or_else(overflows)?,
                0,
            )
            .ok_or_else(overflows)?;
            break;
        }
        let next = shift(
            boundary,
            months * direction,
            days.checked_mul(direction).ok_or_else(overflows)?,
        )
        .ok_or_else(overflows)?;
        if forward && next >= source {
            break;
        }
        if (forward && next <= boundary) || (!forward && next >= boundary) {
            return Ok(V::Null);
        }
        boundary = next;
        if !forward && boundary <= source {
            break;
        }
    }
    ledger_date(boundary).map(V::Date).ok_or_else(overflows)
}

fn strptime(s: &str, format: &str, pos: usize) -> Result<V> {
    use chrono::format::{Parsed, StrftimeItems, parse};
    let bad = || {
        Error::new(
            "ValueError",
            pos,
            format!("time data '{s}' does not match format '{format}'"),
        )
    };
    let mut parsed = Parsed::new();
    parse(&mut parsed, s, StrftimeItems::new(format)).map_err(|_| bad())?;
    if parsed.year.is_none() && parsed.year_div_100.is_none() {
        if let Some(year) = parsed.year_mod_100 {
            parsed.year = Some(if year >= 69 { 1900 + year } else { 2000 + year });
        } else if parsed.isoyear.is_none() {
            parsed.year = Some(1900);
        }
    }
    if parsed.ordinal.is_none()
        && parsed.isoweek.is_none()
        && parsed.week_from_mon.is_none()
        && parsed.week_from_sun.is_none()
    {
        parsed.month.get_or_insert(1);
        parsed.day.get_or_insert(1);
        parsed.weekday = None;
    }
    parsed
        .to_naive_date()
        .ok()
        .and_then(ledger_date)
        .map(V::Date)
        .ok_or_else(bad)
}

fn clock(s: &str) -> Option<(std::ops::Range<usize>, Option<&'static str>)> {
    static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?ix)
            (?:\b|T)
            (?:
                (?<h>[0-9]{1,2}):(?<m>[0-9]{1,2})(?::(?<s>[0-9]{1,2})(?:[.,][0-9]+)?)?
                (?:\s*(?<ampm>AM|PM)\b)?
                | (?<hour12>[0-9]{1,2})\s+(?:AM|PM)\b
            )
            (?:\s*(?:[+-][0-9]{2}(?::?[0-9]{2})?|Z|UTC|GMT)\b)?
        ",
        )
        .expect("valid clock")
    });
    static COMPACT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)T(?<h>[0-9]{2})(?<m>[0-9]{2})?(?<s>[0-9]{2})?(?:Z|[+-][0-9]{2}(?::?[0-9]{2})?)?$",
        )
        .expect("valid compact clock")
    });
    let captures = CLOCK.captures(s).or_else(|| COMPACT.captures(s))?;
    let number = |key| {
        captures.name(key).map_or(0, |m| {
            m.as_str().parse::<u32>().expect("captured ASCII digits")
        })
    };
    let bad = if number("h") > 23
        || number("hour12") > 12
        || captures.name("ampm").is_some() && number("h") > 12
    {
        Some("hour must be in 0..23")
    } else if number("m") > 59 {
        Some("minute must be in 0..59")
    } else if number("s") > 59 {
        Some("second must be in 0..59")
    } else {
        None
    };
    Some((captures.get(0).expect("matched clock").range(), bad))
}

fn parse_flexible(s: &str, today: Date, pos: usize) -> Result<V> {
    static PARTS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[0-9]+|[a-zA-Z]+|[^a-zA-Z0-9 \t\r\n,./-]+").expect("valid date token")
    });
    let (ty, tm, td) = today.ymd();
    let original = s;
    let s = s.trim();
    let parsed_clock = clock(s);
    let without_clock;
    let s = match &parsed_clock {
        Some((_, Some(why))) => {
            return Err(Error::new("ParserError", pos, format!("{why}: {original}")));
        }
        Some((range, None)) => {
            without_clock = format!("{} {}", &s[..range.start], &s[range.end..]);
            &without_clock
        }
        None => s,
    };
    let (mut ys, mut ms, mut ds) = (None, None, None);
    let mut weekday = None;
    let mut nums = Vec::with_capacity(3);
    let bad = || {
        Error::new(
            "ParserError",
            pos,
            format!("Unknown string format: {original}"),
        )
    };
    let month_names = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let weekdays = [
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ];
    for field in PARTS.find_iter(s).map(|m| m.as_str()) {
        if field.bytes().all(|b| b.is_ascii_digit()) {
            nums.push((field.parse::<i64>().map_err(|_| bad())?, field.len()));
        } else {
            let field = field.to_ascii_lowercase();
            if let Some(idx) = month_names.iter().position(|m| {
                *m == field || m[..3] == field || *m == "september" && field == "sept"
            }) {
                ms = Some(idx as i64 + 1);
            } else if let Some(idx) = weekdays
                .iter()
                .position(|day| *day == field || day[..3] == field)
            {
                weekday = Some(idx as i64);
            } else if !matches!(
                field.as_str(),
                "at" | "on" | "of" | "ad" | "st" | "nd" | "rd" | "th" | "t"
            ) {
                return Err(bad());
            }
        }
    }
    let expand_year = |year: i64, digits| {
        if digits >= 3 {
            return year;
        }
        let current = i64::from(ty);
        let year = current.div_euclid(100) * 100 + year;
        if year >= current + 50 {
            year - 100
        } else if year < current - 50 {
            year + 100
        } else {
            year
        }
    };
    match nums.as_slice() {
        [] if ms.is_some() || parsed_clock.is_some() || weekday.is_some() => {}
        [] => return Err(bad()),
        &[(a, 8)] if ms.is_none() => {
            (ys, ms, ds) = (Some(a / 10_000), Some(a / 100 % 100), Some(a % 100));
        }
        &[(a, 6)] if ms.is_none() => {
            (ys, ms, ds) = (
                Some(expand_year(a / 10_000, 2)),
                Some(a / 100 % 100),
                Some(a % 100),
            );
        }
        &[(a, n)] => {
            if n >= 3 || a > 31 {
                ys = Some(expand_year(a, n));
            } else {
                ds = Some(a);
            }
        }
        &[(a, na), (b, nb)] if ms.is_some() => {
            let (year, n, day) = if na >= 3 || a > 31 {
                (a, na, b)
            } else {
                (b, nb, a)
            };
            (ys, ds) = (Some(expand_year(year, n)), Some(day));
        }
        &[(a, na), (b, _)] if na >= 3 || a > 31 => {
            (ys, ms) = (Some(expand_year(a, na)), Some(b));
        }
        &[(a, _), (b, nb)] if nb >= 3 || b > 31 => {
            (ys, ms) = (Some(expand_year(b, nb)), Some(a));
        }
        &[(a, _), (b, _)] => {
            (ms, ds) = (Some(a), Some(b));
        }
        &[(a, na), (b, _), (c, _)] if ms.is_none() && (na >= 3 || a > 31) => {
            (ys, ms, ds) = (Some(expand_year(a, na)), Some(b), Some(c));
        }
        &[(a, _), (b, _), (c, nc)] if ms.is_none() => {
            let (month, day) = if a > 12 { (b, a) } else { (a, b) };
            (ys, ms, ds) = (Some(expand_year(c, nc)), Some(month), Some(day));
        }
        _ => return Err(bad()),
    }
    let (y, m) = (ys.unwrap_or(ty.into()), ms.unwrap_or(tm.into()));
    let d = ds.unwrap_or_else(|| {
        (1..=i64::from(td))
            .rev()
            .find(|&d| date(y, m, d).is_some())
            .unwrap_or(1)
    });
    let result = date(y, m, d).ok_or_else(|| {
        let why = if !(1..=12).contains(&m) {
            "month must be in 1..12"
        } else if !(1..=9999).contains(&y) {
            "year out of range"
        } else {
            "day is out of range for month"
        };
        Error::new("ParserError", pos, format!("{why}: {original}"))
    })?;
    if let (None, Some(weekday)) = (ds, weekday) {
        let current = i64::from(naive(result).weekday().num_days_from_monday());
        return shift_date(result, 0, (weekday - current).rem_euclid(7), pos);
    }
    Ok(V::Date(result))
}

fn part(p: &str, d: Date) -> V {
    let d = naive(d);
    let y = d.year();
    let n = match p {
        "dow" => d.weekday().num_days_from_monday().into(),
        "isodow" => d.weekday().number_from_monday().into(),
        "week" => d.iso_week().week().into(),
        "isoyear" => d.iso_week().year().into(),
        "month" => d.month().into(),
        "quarter" => d.quarter().into(),
        "year" => y.into(),
        "decade" => (y / 10).into(),
        "century" => ((y - 1) / 100 + 1).into(),
        "millennium" => ((y - 1) / 1000 + 1).into(),
        "epoch" => d
            .signed_duration_since(naive(Date::new(1970, 1, 1).expect("valid epoch")))
            .num_seconds(),
        _ => return V::Null,
    };
    V::Int(n)
}

fn truncate(p: &str, d: Date, pos: usize) -> Result<V> {
    let (y, m, _) = d.ymd();
    let (y, m) = match p {
        "week" => {
            return shift_date(
                d,
                0,
                -i64::from(naive(d).weekday().num_days_from_monday()),
                pos,
            );
        }
        "month" => (y, m),
        "quarter" => (y, (m - 1) / 3 * 3 + 1),
        "year" => (y, 1),
        "decade" => (y / 10 * 10, 1),
        "century" => ((y - 1) / 100 * 100 + 1, 1),
        "millennium" => ((y - 1) / 1000 * 1000 + 1, 1),
        _ => return Ok(V::Null),
    };
    Date::new(y, m, 1)
        .map(V::Date)
        .map_err(|_| Error::new("ValueError", pos, format!("year {y} is out of range")))
}

pub(super) fn missing_attribute(pos: usize) -> Error {
    Error::new(
        "AttributeError",
        pos,
        "missing attribute on date arithmetic result",
    )
}
pub(super) fn diff_days(d: i64, e: i64, pos: usize) -> Result<V> {
    d.checked_sub(e)
        .map(V::Int)
        .ok_or_else(|| days_overflow(pos))
}
pub(super) fn add_days(m: i64, d: i64, w: bool, n: i64, pos: usize) -> Result<V> {
    d.checked_add(n)
        .map(|days| V::Interval(m, days, w))
        .ok_or_else(|| days_overflow(pos))
}

pub(super) fn call(name: &str, args: &[V], today: Date, pos: usize) -> Result<V> {
    Ok(match (name, args) {
        ("today", []) => V::Date(today),
        ("date", [v]) => as_date(v).map_or(V::Null, V::Date),
        ("date", [V::Int(y), V::Int(m), V::Int(d)]) => {
            for &component in [y, m, d] {
                if i32::try_from(component).is_err() {
                    let message = if component < 0 {
                        "signed integer is less than minimum"
                    } else {
                        "signed integer is greater than maximum"
                    };
                    return Err(Error::new("OverflowError", pos, message));
                }
            }
            date(*y, *m, *d).map_or(V::Null, V::Date)
        }
        ("date", [_, _, _]) => {
            return Err(Error::new(
                "OverflowError",
                pos,
                "Python int too large to convert to C long",
            ));
        }
        ("parse_date", [V::Str(s)]) => return parse_flexible(s, today, pos),
        ("parse_date", [V::Str(s), V::Str(format)]) => return strptime(s, format, pos),
        // Interval subtraction is declared as date but returns a relative delta.
        ("day" | "month" | "year", [V::Interval(..)]) => V::Null,
        ("weekday", [V::Interval(..)]) => return Err(missing_attribute(pos)),
        ("date_part", [V::Str(p), V::Interval(..)])
            if matches!(p.as_str(), "week" | "isodow" | "isoyear") =>
        {
            return Err(missing_attribute(pos));
        }
        ("date_part", [V::Str(p), V::Interval(..)])
            if !matches!(
                p.as_str(),
                "dow" | "quarter" | "decade" | "century" | "millennium" | "epoch"
            ) =>
        {
            V::Null
        }
        ("date_trunc", [V::Str(p), V::Interval(m, d, _)]) if p == "week" => {
            V::Interval(*m, *d, true)
        }
        ("date_trunc", [V::Str(p), V::Interval(..)])
            if !matches!(
                p.as_str(),
                "month" | "quarter" | "year" | "decade" | "century" | "millennium"
            ) =>
        {
            V::Null
        }
        ("date_diff", [V::Date(_), V::Interval(..)]) => return Err(missing_attribute(pos)),
        ("date_diff", [V::Interval(_, d, _), V::Interval(_, e, _)]) => {
            return diff_days(*d, *e, pos);
        }
        ("date_add", [V::Interval(m, d, w), V::Int(n)]) => return add_days(*m, *d, *w, *n, pos),
        ("date_bin", [V::Str(s), _, V::Interval(..)])
            if interval(s).is_none_or(|(m, _)| m == 0) =>
        {
            return Err(missing_attribute(pos));
        }
        ("date_bin", [V::Interval(0, ..), _, V::Interval(..)]) => {
            return Err(missing_attribute(pos));
        }
        ("date_add", [V::Date(d), V::Int(days)]) => return shift_date(*d, 0, *days, pos),
        ("date_add", [V::Date(_), V::BigInt(_)]) => return Err(days_overflow(pos)),
        ("date_diff", [V::Date(a), V::Date(b)]) => {
            V::Int(naive(*a).signed_duration_since(naive(*b)).num_days())
        }
        ("date_part", [V::Str(p), V::Date(d)]) => part(p, *d),
        ("date_trunc", [V::Str(p), V::Date(d)]) => return truncate(p, *d, pos),
        ("date_bin", [V::Str(s), V::Date(d), V::Date(o)]) => {
            let p = interval(s).ok_or_else(|| {
                Error::new(
                    "AttributeError",
                    pos,
                    "'NoneType' object has no attribute 'months'",
                )
            })?;
            return bin(p, *d, *o, pos);
        }
        ("date_bin", [V::Interval(m, day, _), V::Date(d), V::Date(o)]) => {
            return bin((*m, *day), *d, *o, pos);
        }
        ("day", [V::Date(d)]) => V::Int(d.ymd().2.into()),
        ("month", [V::Date(d)]) => V::Int(d.ymd().1.into()),
        ("year", [V::Date(d)]) => V::Int(d.ymd().0.into()),
        ("yearmonth", [V::Date(d)]) => return truncate("month", *d, pos),
        ("quarter", [V::Date(d)]) => {
            let (y, m, _) = d.ymd();
            V::Str(format!("{y:04}-Q{}", (m - 1) / 3 + 1))
        }
        ("weekday", [V::Date(d)]) => {
            let weekday = match naive(*d).weekday() {
                Weekday::Mon => "Mon",
                Weekday::Tue => "Tue",
                Weekday::Wed => "Wed",
                Weekday::Thu => "Thu",
                Weekday::Fri => "Fri",
                Weekday::Sat => "Sat",
                Weekday::Sun => "Sun",
            };
            V::Str(weekday.to_owned())
        }
        ("interval", [V::Str(s)]) => interval(s).map_or(V::Null, |(m, d)| V::Interval(m, d, false)),
        _ => {
            return Err(Error::new(
                "TypeError",
                pos,
                format!("invalid arguments to {name}()"),
            ));
        }
    })
}
