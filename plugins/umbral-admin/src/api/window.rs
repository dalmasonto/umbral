//! One date window for the whole admin API.
//!
//! `GET audit` and a widget's `datetime_range` filter take a time window the
//! same way, as `?start=` and `?end=`, and read it through [`parse_window`]. A
//! widget's `date_range` filter takes whole days the same way, through
//! [`parse_day_window`]. The endpoints cannot disagree about what a window is
//! because there is one set of rules, not several that happen to match: both
//! functions are the same few lines over a different notion of "a bound".
//!
//! The rules, which hold wherever a window is read:
//!
//! - **A bound is an RFC 3339 instant WITH an offset**, such as
//!   `2026-12-23T09:00:00Z` or `2026-12-23T12:00:00+03:00`, and is normalised to
//!   UTC. A time with no offset (`2026-12-23T09:00:00`), a bare date, `09:00` or
//!   plain text names no instant, so it is refused rather than guessed at: a
//!   guess would show a window shifted by the reader's time zone.
//! - **The window is half-open.** A row stamped exactly `start` is inside it; a
//!   row stamped exactly `end` is not. Two adjacent windows therefore never count
//!   a row twice.
//! - **A bound is optional.** An absent or empty value is no bound, so
//!   `start=&end=` is the deliberate "no window" a client sends to clear one.
//! - **`end` must be later than `start`** (for instants). An `end` at or before the
//!   `start` (the same instant written in two offsets included) is a problem with
//!   `end`.
//! - **A day window follows the same rules with a day as the bound, except that
//!   both days are included.** A bound is a calendar day written `YYYY-MM-DD`
//!   (`2026-12-23`; `2026-02-30`, `2026-1-5`, a time of day and plain text are
//!   refused). A person who picks Dec 1 to Dec 19 means both of those days, and
//!   one day is a valid pick: `start=2026-01-31&end=2026-01-31` is the whole of
//!   Jan 31. Only an `end` BEFORE the `start` is a problem with `end`. (Instants
//!   stay half-open, as above.)
//! - **Every problem is reported at once**, keyed by parameter name, into the
//!   caller's map, so a client fixing a request is not walked through its
//!   mistakes one at a time, and a caller with problems of its own (audit's
//!   `no_actor` beside `actor`) reports them in the SAME `422`.
//!
//! The caller turns a non-empty map into [`ApiError::Validation`]; nothing here
//! decides what an endpoint does with a window it was given.
//!
//! [`ApiError::Validation`]: super::error::ApiError::Validation

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, NaiveDate, Utc};

/// The time window a request asks for: rows at or after `start` and strictly
/// before `end`, either bound optional.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Window {
    pub(crate) start: Option<DateTime<Utc>>,
    pub(crate) end: Option<DateTime<Utc>>,
}

/// What a client is told when a bound is refused. It names the `+` trap: a
/// `+03:00` that a URL turned into a space arrives as ` 03:00` and is not an
/// offset.
pub(crate) const WINDOW_HINT: &str = "Use an ISO-8601 date and time with an offset, such as \
     2026-12-23T09:00:00Z or 2026-12-23T12:00:00+03:00 (write the + as %2B in a URL).";

/// An RFC 3339 instant with an offset, as UTC; anything else is `None`.
pub(crate) fn parse_instant(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

/// One bound from the query string, read by `parse`. A value `parse` refuses is
/// recorded in `problems` under the parameter's name with `hint`, never guessed
/// at.
fn bound<T>(
    params: &HashMap<String, String>,
    name: &str,
    problems: &mut BTreeMap<String, Vec<String>>,
    parse: impl Fn(&str) -> Option<T>,
    hint: &str,
) -> Option<T> {
    let raw = params.get(name).filter(|v| !v.is_empty())?;
    let at = parse(raw);
    if at.is_none() {
        problems
            .entry(name.to_string())
            .or_default()
            .push(hint.to_string());
    }
    at
}

/// `start` and `end` by the rules in the module documentation: each bound read
/// by `parse`, then `end` checked against `start`. `inclusive_end` says whether
/// `end` is part of the window: when it is (whole days) `end == start` is one
/// valid day and only an `end` before the `start` is refused; when it is not
/// (instants) an `end` at or before the `start` is an empty window and refused.
fn bounds<T: PartialOrd + Copy>(
    params: &HashMap<String, String>,
    problems: &mut BTreeMap<String, Vec<String>>,
    parse: impl Fn(&str) -> Option<T> + Copy,
    hint: &str,
    inclusive_end: bool,
) -> (Option<T>, Option<T>) {
    let start = bound(params, "start", problems, parse, hint);
    let end = bound(params, "end", problems, parse, hint);
    if let (Some(start), Some(end)) = (start, end) {
        let message = if inclusive_end {
            (end < start).then_some("`end` must not be before `start`.")
        } else {
            (end <= start).then_some("`end` must be later than `start`.")
        };
        if let Some(message) = message {
            problems
                .entry("end".to_string())
                .or_default()
                .push(message.to_string());
        }
    }
    (start, end)
}

/// `start` and `end` from the query string, as instants. Problems go into
/// `problems` (keyed `start` or `end`); the returned [`Window`] holds whatever
/// bounds were valid, and is only to be used when `problems` is still empty.
pub(crate) fn parse_window(
    params: &HashMap<String, String>,
    problems: &mut BTreeMap<String, Vec<String>>,
) -> Window {
    let (start, end) = bounds(params, problems, parse_instant, WINDOW_HINT, false);
    Window { start, end }
}

/// A whole-day window: rows on or after the `start` day and on or before the `end`
/// day (both days are included), either bound optional.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct DayWindow {
    pub(crate) start: Option<NaiveDate>,
    pub(crate) end: Option<NaiveDate>,
}

/// What a client is told when a day is refused.
pub(crate) const DAY_HINT: &str = "Use a calendar day written YYYY-MM-DD, such as 2026-12-23.";

/// A calendar day written exactly `YYYY-MM-DD`; anything else is `None`. The
/// shape is checked before the calendar so `2026-1-5` (which chrono would read)
/// is refused: the same day must not have two spellings on the wire.
pub(crate) fn parse_day(raw: &str) -> Option<NaiveDate> {
    let shaped = raw.len() == 10
        && raw.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        });
    if !shaped {
        return None;
    }
    NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok()
}

/// `start` and `end` from the query string, as whole days, by the same rules as
/// [`parse_window`] except that both days are included: `start == end` is one day
/// (see the module documentation).
pub(crate) fn parse_day_window(
    params: &HashMap<String, String>,
    problems: &mut BTreeMap<String, Vec<String>>,
) -> DayWindow {
    let (start, end) = bounds(params, problems, parse_day, DAY_HINT, true);
    DayWindow { start, end }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn utc(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .expect("a valid instant in the test")
            .with_timezone(&Utc)
    }

    fn read(pairs: &[(&str, &str)]) -> (Window, BTreeMap<String, Vec<String>>) {
        let mut problems = BTreeMap::new();
        let window = parse_window(&params(pairs), &mut problems);
        (window, problems)
    }

    fn keys(problems: &BTreeMap<String, Vec<String>>) -> Vec<&str> {
        problems.keys().map(String::as_str).collect()
    }

    #[test]
    fn an_offset_is_honoured_and_the_bound_comes_back_as_utc() {
        let (window, problems) = read(&[
            ("start", "2026-01-10T15:00:00+03:00"),
            ("end", "2026-01-10T13:00:00Z"),
        ]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(
            window,
            Window {
                start: Some(utc("2026-01-10T12:00:00Z")),
                end: Some(utc("2026-01-10T13:00:00Z")),
            }
        );
    }

    #[test]
    fn an_absent_or_empty_bound_is_no_bound() {
        for pairs in [
            &[][..],
            &[("start", ""), ("end", "")][..],
            &[("start", "2026-01-10T12:00:00Z"), ("end", "")][..],
        ] {
            let (window, problems) = read(pairs);
            assert!(problems.is_empty(), "{pairs:?}: {problems:?}");
            assert_eq!(window.end, None, "{pairs:?}");
        }
        let (only_end, problems) = read(&[("end", "2026-01-10T12:00:00Z")]);
        assert!(problems.is_empty());
        assert_eq!(only_end.start, None);
        assert_eq!(only_end.end, Some(utc("2026-01-10T12:00:00Z")));
    }

    #[test]
    fn a_bound_with_no_offset_is_refused_not_guessed() {
        for bad in [
            "2026-01-10T12:00:00",
            "2026-01-10T12:00",
            "2026-01-10",
            "12:00",
            "yesterday",
        ] {
            let (window, problems) = read(&[("start", bad)]);
            assert_eq!(keys(&problems), vec!["start"], "{bad}");
            assert_eq!(window.start, None, "{bad}");
        }
    }

    #[test]
    fn the_hint_names_the_plus_trap() {
        // `+03:00` in a URL arrives as a space: ` 03:00`.
        let (_, problems) = read(&[("end", "2026-01-10T12:00:00 03:00")]);
        let message = &problems["end"][0];
        assert!(message.contains("%2B"), "{message}");
        assert!(message.contains("offset"), "{message}");
    }

    #[test]
    fn an_end_that_is_not_after_the_start_is_a_problem_with_end() {
        for (start, end) in [
            ("2026-01-10T12:00:00Z", "2026-01-10T11:00:00Z"),
            ("2026-01-10T12:00:00Z", "2026-01-10T12:00:00Z"),
            // The same instant, written in two offsets.
            ("2026-01-10T12:00:00Z", "2026-01-10T15:00:00+03:00"),
        ] {
            let (_, problems) = read(&[("start", start), ("end", end)]);
            assert_eq!(keys(&problems), vec!["end"], "{start} {end}");
            assert!(problems["end"][0].contains("later than"), "{problems:?}");
        }
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        let (_, problems) = read(&[("start", "nope"), ("end", "also nope")]);
        assert_eq!(keys(&problems), vec!["end", "start"]);
    }

    #[test]
    fn problems_join_the_callers_own() {
        let mut problems = BTreeMap::new();
        problems.insert(
            "actor".to_string(),
            vec!["Not with `no_actor`.".to_string()],
        );
        parse_window(&params(&[("start", "nope")]), &mut problems);
        assert_eq!(keys(&problems), vec!["actor", "start"]);
    }

    fn read_days(pairs: &[(&str, &str)]) -> (DayWindow, BTreeMap<String, Vec<String>>) {
        let mut problems = BTreeMap::new();
        let window = parse_day_window(&params(pairs), &mut problems);
        (window, problems)
    }

    fn day(text: &str) -> NaiveDate {
        NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("a valid day in the test")
    }

    #[test]
    fn a_day_is_written_yyyy_mm_dd_and_nothing_else() {
        let (window, problems) = read_days(&[("start", "2026-12-23"), ("end", "2026-12-24")]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(window.start, Some(day("2026-12-23")));
        assert_eq!(window.end, Some(day("2026-12-24")));

        for bad in [
            "2026-13-01",
            "2026-02-30",
            "2026-1-5",
            "23/12/2026",
            "2026-12-23T00:00:00Z",
            "yesterday",
            "２０２６-12-23",
        ] {
            let (window, problems) = read_days(&[("start", bad)]);
            assert_eq!(keys(&problems), vec!["start"], "{bad}");
            assert!(problems["start"][0].contains("YYYY-MM-DD"), "{bad}");
            assert_eq!(window.start, None, "{bad}");
        }
    }

    #[test]
    fn an_absent_or_empty_day_is_no_bound() {
        for pairs in [
            &[][..],
            &[("start", ""), ("end", "")][..],
            &[("start", "2026-12-23"), ("end", "")][..],
        ] {
            let (window, problems) = read_days(pairs);
            assert!(problems.is_empty(), "{pairs:?}: {problems:?}");
            assert_eq!(window.end, None, "{pairs:?}");
        }
    }

    #[test]
    fn a_day_range_includes_both_days_so_one_day_is_valid() {
        let (window, problems) = read_days(&[("start", "2026-12-23"), ("end", "2026-12-23")]);

        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(window.start, Some(day("2026-12-23")));
        assert_eq!(window.end, Some(day("2026-12-23")));
    }

    #[test]
    fn a_day_range_that_ends_before_it_starts_is_a_problem_with_end() {
        let (_, problems) = read_days(&[("start", "2026-12-24"), ("end", "2026-12-23")]);

        assert_eq!(keys(&problems), vec!["end"]);
        assert!(problems["end"][0].contains("not be before"), "{problems:?}");
    }

    #[test]
    fn an_instant_window_still_refuses_an_empty_one() {
        // The inclusive end belongs to whole days only.
        let (_, problems) = read(&[
            ("start", "2026-12-23T09:00:00Z"),
            ("end", "2026-12-23T09:00:00Z"),
        ]);

        assert_eq!(keys(&problems), vec!["end"]);
        assert!(problems["end"][0].contains("later than"), "{problems:?}");
    }

    #[test]
    fn day_problems_are_reported_at_once() {
        let (_, problems) = read_days(&[("start", "nope"), ("end", "2026-02-30")]);
        assert_eq!(keys(&problems), vec!["end", "start"]);
    }
}
