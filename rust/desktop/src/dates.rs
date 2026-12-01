//! User-facing timestamps follow Windows regional settings. Commit details
//! retain Git's original wall time and offset; list rows show the local instant.
//! Hover cards use a friendly local form: "Today at 15:04" or the long date.
use chrono::{DateTime, Datelike, FixedOffset, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc};
use eframe::egui::{
    Context,
    cache::{ComputerMut, FrameCache},
};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::SYSTEMTIME,
    Globalization::{
        DATE_LONGDATE, DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, LOCALE_NOUSEROVERRIDE, TIME_NOSECONDS,
    },
};

#[derive(Clone, Copy, Hash)]
enum Stamp {
    Local(DateTime<Utc>),
    Original(NaiveDateTime, FixedOffset),
    /// The instant and the local day it is shown on, so "Today" turns stale at midnight.
    Friendly(DateTime<Utc>, NaiveDate),
    /// With seconds, for one moment in Activity's details.
    Seconds(DateTime<Utc>),
    /// Today's time, or the date of an earlier day, for a list.
    Clock(DateTime<Utc>),
    /// The local short date alone.
    Date(DateTime<Utc>),
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Both,
    Date,
    Time,
}

#[derive(Default)]
struct Formatter;
impl ComputerMut<Stamp, String> for Formatter {
    fn compute(&mut self, stamp: Stamp) -> String {
        match stamp {
            Stamp::Local(utc) => display(utc.with_timezone(&Local).naive_local(), false, None),
            Stamp::Seconds(utc) => display(utc.with_timezone(&Local).naive_local(), true, None),
            Stamp::Clock(utc) => {
                let wall = utc.with_timezone(&Local).naive_local();
                let today = wall.date() == Local::now().date_naive();
                display_part(wall, false, None, if today { Part::Time } else { Part::Date })
            }
            Stamp::Date(utc) => display_part(utc.with_timezone(&Local).naive_local(), false, None, Part::Date),
            Stamp::Original(wall, offset) => crate::strings::format(
                "RustDateWithOffset",
                &[&display(wall, true, None), &offset.to_string()],
            ),
            Stamp::Friendly(utc, today) => friendly_text(utc.with_timezone(&Local).naive_local(), today, None),
        }
    }
}

pub fn invalidate(ctx: &Context) {
    ctx.memory_mut(|m| *m.caches.cache::<FrameCache<String, Formatter>>() = Default::default());
}

fn cached(ctx: &Context, stamp: Stamp) -> String {
    ctx.memory_mut(|m| {
        m.caches
            .cache::<FrameCache<String, Formatter>>()
            .get(stamp)
            .clone()
    })
}

pub fn local<T: TimeZone>(ctx: &Context, timestamp: &DateTime<T>) -> String {
    cached(ctx, Stamp::Local(timestamp.to_utc()))
}

/// "Today at 15:04", "Yesterday at 09:12", or the long regional date with the time, local.
pub fn friendly<T: TimeZone>(ctx: &Context, timestamp: &DateTime<T>) -> String {
    cached(ctx, Stamp::Friendly(timestamp.to_utc(), Local::now().date_naive()))
}

/// The local date and time with seconds, in the user's format.
pub fn local_seconds<T: TimeZone>(ctx: &Context, timestamp: &DateTime<T>) -> String {
    cached(ctx, Stamp::Seconds(timestamp.to_utc()))
}

/// The local time for today, the date for an earlier day.
pub fn clock<T: TimeZone>(ctx: &Context, timestamp: &DateTime<T>) -> String {
    cached(ctx, Stamp::Clock(timestamp.to_utc()))
}

/// The local short date in the user's format.
pub fn date<T: TimeZone>(ctx: &Context, timestamp: &DateTime<T>) -> String {
    cached(ctx, Stamp::Date(timestamp.to_utc()))
}

pub fn original(ctx: &Context, timestamp: &DateTime<FixedOffset>) -> String {
    cached(
        ctx,
        Stamp::Original(timestamp.naive_local(), *timestamp.offset()),
    )
}

fn display(wall: NaiveDateTime, seconds: bool, locale: Option<&str>) -> String {
    display_part(wall, seconds, locale, Part::Both)
}

fn display_part(wall: NaiveDateTime, seconds: bool, locale: Option<&str>, part: Part) -> String {
    let formatted = || -> Option<String> {
        match part {
            Part::Both => {
                let date = native_date(wall, DATE_SHORTDATE, locale)?;
                let clock = native_time(wall, seconds, locale)?;
                Some(crate::strings::format("RustDateAndTime", &[&date, &clock]))
            }
            Part::Date => native_date(wall, DATE_SHORTDATE, locale),
            Part::Time => native_time(wall, seconds, locale),
        }
    };
    formatted().unwrap_or_else(|| {
        wall.format(match (part, seconds) {
            (Part::Date, _) => "%Y-%m-%d",
            (Part::Time, _) => "%H:%M",
            (Part::Both, true) => "%Y-%m-%d %H:%M:%S",
            (Part::Both, false) => "%Y-%m-%d %H:%M",
        })
        .to_string()
    })
}

fn friendly_text(wall: NaiveDateTime, today: NaiveDate, locale: Option<&str>) -> String {
    let clock = native_time(wall, false, locale).unwrap_or_else(|| wall.format("%H:%M").to_string());
    match (today - wall.date()).num_days() {
        0 => crate::strings::format("RustDateToday", &[&clock]),
        1 => crate::strings::format("RustDateYesterday", &[&clock]),
        _ => {
            let date = native_date(wall, DATE_LONGDATE, locale).unwrap_or_else(|| wall.format("%Y-%m-%d").to_string());
            crate::strings::format("RustDateLongAndTime", &[&date, &clock])
        }
    }
}

fn system_time(wall: NaiveDateTime) -> Option<SYSTEMTIME> {
    Some(SYSTEMTIME {
        wYear: wall.year().try_into().ok()?,
        wMonth: wall.month() as u16,
        wDayOfWeek: wall.weekday().num_days_from_sunday() as u16,
        wDay: wall.day() as u16,
        wHour: wall.hour() as u16,
        wMinute: wall.minute() as u16,
        wSecond: wall.second() as u16,
        wMilliseconds: 0,
    })
}

/// A null locale uses the user's current regional settings, including overrides.
fn locale_name(locale: Option<&str>) -> (Option<Vec<u16>>, u32) {
    let name = locale.map(|name| name.encode_utf16().chain(std::iter::once(0)).collect::<Vec<_>>());
    let overrides = if name.is_some() { LOCALE_NOUSEROVERRIDE } else { 0 };
    (name, overrides)
}

fn native_date(wall: NaiveDateTime, format: u32, locale: Option<&str>) -> Option<String> {
    let time = system_time(wall)?;
    let (name, overrides) = locale_name(locale);
    let locale = name.as_ref().map_or(null(), |name| name.as_ptr());
    native_part(|buf, cap| unsafe { GetDateFormatEx(locale, format | overrides, &time, null(), buf, cap, null()) })
}

fn native_time(wall: NaiveDateTime, seconds: bool, locale: Option<&str>) -> Option<String> {
    let time = system_time(wall)?;
    let (name, overrides) = locale_name(locale);
    let locale = name.as_ref().map_or(null(), |name| name.as_ptr());
    let flags = overrides | if seconds { 0 } else { TIME_NOSECONDS };
    native_part(|buf, cap| unsafe { GetTimeFormatEx(locale, flags, &time, null(), buf, cap) })
}

fn native_part(write: impl Fn(*mut u16, i32) -> i32) -> Option<String> {
    let required = write(null_mut(), 0);
    if required <= 1 {
        return None;
    }
    let mut buffer = vec![0u16; required as usize];
    let written = write(buffer.as_mut_ptr(), required);
    if !(2..=required).contains(&written) {
        return None;
    }
    String::from_utf16(&buffer[..written as usize - 1]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_formats_dates_and_times_for_the_requested_culture() {
        let wall = DateTime::parse_from_rfc3339("2026-11-18T15:04:27+02:00")
            .unwrap()
            .naive_local();
        let us = display(wall, false, Some("en-US"));
        let uk = display(wall, false, Some("en-GB"));
        assert!(us.contains("11/18/2026") && us.contains("3:04"), "{us}");
        assert!(uk.contains("18/11/2026") && uk.contains("15:04"), "{uk}");
        assert!(display(wall, true, Some("en-GB")).contains("15:04:27"));
        let early = chrono::NaiveDate::from_ymd_opt(-1, 12, 1)
            .unwrap()
            .and_hms_opt(1, 2, 3)
            .unwrap();
        assert_eq!(display(early, true, Some("en-GB")), "-0001-12-01 01:02:03");
        let today = wall.date();
        assert_eq!(friendly_text(wall, today, Some("en-GB")), "Today at 15:04");
        assert_eq!(friendly_text(wall, today.succ_opt().unwrap(), Some("en-GB")), "Yesterday at 15:04");
        assert_eq!(friendly_text(wall, today + chrono::Days::new(9), Some("en-GB")), "18 November 2026 at 15:04");
    }

    #[test]
    fn one_instant_shares_local_time_but_retains_each_original_calendar_date() {
        let ctx = Context::default();
        let east = DateTime::parse_from_rfc3339("2026-11-19T02:03:04+14:00").unwrap();
        let west = DateTime::parse_from_rfc3339("2026-11-18T02:03:04-10:00").unwrap();
        assert_eq!(east, west);
        assert_eq!(local(&ctx, &east), local(&ctx, &west));
        for timestamp in [east, west] {
            let observed = original(&ctx, &timestamp);
            assert!(observed.contains(&display(timestamp.naive_local(), true, None)));
            assert!(observed.contains(&timestamp.offset().to_string()));
        }
        assert_ne!(original(&ctx, &east), original(&ctx, &west));
        use eframe::egui::cache::CacheTrait;
        let cached_count =
            || ctx.memory_mut(|m| m.caches.cache::<FrameCache<String, Formatter>>().len());
        assert_eq!(cached_count(), 3);
        invalidate(&ctx);
        assert_eq!(cached_count(), 0);
        assert_eq!(local(&ctx, &east), local(&ctx, &west));
        assert_eq!(cached_count(), 1);
    }
}
