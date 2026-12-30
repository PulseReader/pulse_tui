use pulse_core::{Clock, DAY, HOUR, MINUTE, Millis, SECOND, Selection};
use regex::Regex;

use crate::app::tab::everything;

const HELP: &str =
    "Try 15m, 2h, 10:00 to 11:00, since 10:00, until 2026-12-25 11:00, a date, or all.";

pub fn parse_range(
    text: &str,
    clock: Clock,
    newest: Millis,
) -> Result<(Selection, String), String> {
    let text = text.trim();
    let lower = text.to_lowercase();
    if matches!(lower.as_str(), "" | "all" | "everything") {
        return Ok((everything(), String::new()));
    }
    let wrong = || format!("“{text}” isn’t a time. {HELP}");
    let lasting = lower.strip_prefix("last").map(str::trim).unwrap_or(&lower);
    if let Some(length) = length(lasting) {
        let from = newest.saturating_sub(length);
        return Ok((Selection { from, to: None }, format!("last {lasting}")));
    }
    let after = ["since ", "after ", "from ", ">"]
        .iter()
        .find_map(|word| lower.strip_prefix(word));
    if let Some(rest) = after {
        let (from, _) = moment(rest.trim(), clock, newest).ok_or_else(wrong)?;
        return Ok((
            Selection { from, to: None },
            format!("since {}", rest.trim()),
        ));
    }
    let before = ["until ", "before ", "<"]
        .iter()
        .find_map(|word| lower.strip_prefix(word));
    if let Some(rest) = before {
        let (_, to) = moment(rest.trim(), clock, newest).ok_or_else(wrong)?;
        return Ok((
            Selection {
                from: i64::MIN,
                to: Some(to),
            },
            format!("until {}", rest.trim()),
        ));
    }
    if let Some((first, second)) = halves(&lower) {
        let (mut from, _) = moment(first, clock, newest).ok_or_else(wrong)?;
        let dated = first.contains('-');
        let near = if dated { from } else { newest };
        let (_, to) = moment(second, clock, near).ok_or_else(wrong)?;
        if to < from && !dated && !second.contains('-') {
            from -= DAY;
        }
        if to < from {
            return Err(format!("{second} is before {first}."));
        }
        return Ok((
            Selection { from, to: Some(to) },
            format!("{first} to {second}"),
        ));
    }
    if is_date(&lower) {
        let (from, to) = moment(&lower, clock, newest).ok_or_else(wrong)?;
        return Ok((Selection { from, to: Some(to) }, lower));
    }
    let (from, _) = moment(&lower, clock, newest).ok_or_else(wrong)?;
    Ok((Selection { from, to: None }, format!("since {lower}")))
}

fn length(text: &str) -> Option<Millis> {
    let digits = text.find(|c: char| !c.is_ascii_digit())?;
    let count: i64 = text[..digits].parse().ok()?;
    let unit = match text[digits..].trim() {
        "s" | "sec" | "secs" | "second" | "seconds" => SECOND,
        "m" | "min" | "mins" | "minute" | "minutes" => MINUTE,
        "h" | "hr" | "hrs" | "hour" | "hours" => HOUR,
        "d" | "day" | "days" => DAY,
        _ => return None,
    };
    count.checked_mul(unit)
}

fn halves(text: &str) -> Option<(&str, &str)> {
    for separator in [" to ", "..", " - ", " – "] {
        if let Some((first, second)) = text.split_once(separator) {
            return Some((first.trim(), second.trim()));
        }
    }
    let times = Regex::new(r"^(\d{1,2}:\d{2}(?::\d{2})?)\s*-\s*(\d{1,2}:\d{2}(?::\d{2})?)$");
    let found = times.ok()?.captures(text)?;
    Some((found.get(1)?.as_str(), found.get(2)?.as_str()))
}

fn is_date(text: &str) -> bool {
    text.len() >= 8 && text.matches('-').count() == 2 && !text.contains([' ', ':', 't'])
}

fn moment(text: &str, clock: Clock, near: Millis) -> Option<(Millis, Millis)> {
    if is_date(text) {
        let from = clock.parse(&format!("{text} 00:00"), near)?;
        return Some((from, from + DAY - 1));
    }
    let text = text.replace('t', " ");
    let from = clock.parse(&text, near)?;
    let time = text.rsplit(' ').next().unwrap_or(&text);
    let width = if time.matches(':').count() >= 2 {
        SECOND
    } else {
        MINUTE
    };
    Some((from, from + width - 1))
}

pub fn stamp(clock: Clock, at: Millis, dated: bool) -> String {
    let millis = (at + clock.offset).rem_euclid(SECOND);
    if dated {
        let full = clock.date_time(at);
        format!("{}.{millis:03}", full.get(5..).unwrap_or(&full))
    } else {
        format!("{}.{millis:03}", clock.time(at))
    }
}

pub fn zone(clock: Clock) -> String {
    let minutes = clock.offset / MINUTE;
    if minutes == 0 {
        return "UTC".into();
    }
    let sign = if minutes < 0 { '-' } else { '+' };
    let minutes = minutes.abs();
    format!("UTC{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZONE: Clock = Clock::minutes(330);

    fn at(text: &str) -> Millis {
        ZONE.parse(text, 0).unwrap()
    }

    fn read(text: &str) -> (Millis, Option<Millis>) {
        let newest = at("2026-12-25 12:00");
        let (selection, _) = parse_range(text, ZONE, newest).unwrap();
        (selection.from, selection.to)
    }

    #[test]
    fn ranges_are_read_from_plain_words() {
        let ten = at("2026-12-25 10:00");
        let eleven_end = at("2026-12-25 11:00") + MINUTE - 1;
        for text in [
            "10:00 to 11:00",
            "10:00-11:00",
            "10:00..11:00",
            "10:00 - 11:00",
        ] {
            assert_eq!(read(text), (ten, Some(eleven_end)), "{text}");
        }
        assert_eq!(read("15m"), (at("2026-12-25 11:45"), None));
        assert_eq!(read("last 2 hours"), (at("2026-12-25 10:00"), None));
        assert_eq!(read("since 10:00"), (ten, None));
        assert_eq!(read("10:00"), (ten, None));
        assert_eq!(read("until 11:00"), (i64::MIN, Some(eleven_end)));
        assert_eq!(
            read("2026-12-24"),
            (at("2026-12-24 00:00"), Some(at("2026-12-25 00:00") - 1))
        );
        assert_eq!(
            read("23:00 to 01:00"),
            (
                at("2026-12-24 23:00"),
                Some(at("2026-12-25 01:00") + MINUTE - 1)
            )
        );
        assert_eq!(
            read("2026-12-24 22:00:05 to 23:00:10"),
            (
                at("2026-12-24 22:00:05"),
                Some(at("2026-12-24 23:00:10") + SECOND - 1)
            )
        );
        assert_eq!(
            read("2026-12-24T22:00 to 2026-12-24T23:00").0,
            at("2026-12-24 22:00")
        );
        assert_eq!(read("all"), (i64::MIN, None));
    }

    #[test]
    fn what_is_not_a_time_is_refused() {
        for text in [
            "soon",
            "25:00",
            "2026-13-01",
            "11:00 to 2026-12-24 10:00",
            "15x",
        ] {
            let newest = at("2026-12-25 12:00");
            assert!(parse_range(text, ZONE, newest).is_err(), "{text}");
        }
    }

    #[test]
    fn stamps_and_zones_follow_the_clock() {
        let at = at("2026-12-25 09:05:07") + 42;
        assert_eq!(stamp(ZONE, at, false), "09:05:07.042");
        assert_eq!(stamp(ZONE, at, true), "12-25 09:05:07.042");
        assert_eq!(zone(ZONE), "UTC+05:30");
        assert_eq!(zone(Clock::minutes(-480)), "UTC-08:00");
        assert_eq!(zone(Clock::UTC), "UTC");
    }
}
