//! Days that a model cannot count by itself: which weekday it is, how far
//! away, and when the festivals are, also those of the Chinese calendar.

use jiff::civil::{Date, Weekday};
use jiff::{SpanRound, ToSpan, Unit};

/// Years of the Chinese calendar after the tables of the Hong Kong
/// Observatory: the day it begins, which of its months repeats the one before
/// (0 for none), and which ones have 30 days instead of 29, the first month in
/// the lowest bit.
#[rustfmt::skip]
const YEARS: [(i16, i8, i8, u8, u16); 27] = [
    (2024, 2, 10, 0, 0x6d2), (2025, 1, 29, 6, 0xea5), (2026, 2, 17, 0, 0x725), (2027, 2, 6, 0, 0x64b),
    (2028, 1, 26, 5, 0xc97), (2029, 2, 13, 0, 0xcab), (2030, 2, 3, 0, 0x55a), (2031, 1, 23, 3, 0xad6),
    (2032, 2, 11, 0, 0xb69), (2033, 1, 31, 11, 0x1752), (2034, 2, 19, 0, 0xb52), (2035, 2, 8, 0, 0xb25),
    (2036, 1, 28, 6, 0x1a4b), (2037, 2, 15, 0, 0xa4b), (2038, 2, 4, 0, 0x4ab), (2039, 1, 24, 5, 0x55b),
    (2040, 2, 12, 0, 0x5ad), (2041, 2, 1, 0, 0xb6a), (2042, 1, 22, 2, 0x1b52), (2043, 2, 10, 0, 0xd92),
    (2044, 1, 30, 7, 0x1d25), (2045, 2, 17, 0, 0xd25), (2046, 2, 6, 0, 0xa55), (2047, 1, 26, 5, 0x14ad),
    (2048, 2, 14, 0, 0x4b6), (2049, 2, 2, 0, 0x5b5), (2050, 1, 23, 3, 0xdaa),
];

/// When a festival is.
enum Rule {
    /// Month and day of the usual calendar.
    Fixed(i8, i8),
    /// Month and day of the Chinese calendar.
    Lunar(i8, i8),
    /// The day before the Chinese year begins.
    Eve,
    /// So many of this weekday in a month.
    Weekday(i8, i8, Weekday),
    /// Two days that follow the sun: month, and the day in 2000 with parts.
    Sun(i8, f64),
}

const FESTIVALS: [(&str, Rule); 26] = [
    ("元旦", Rule::Fixed(1, 1)),
    ("腊八节", Rule::Lunar(12, 8)),
    ("小年", Rule::Lunar(12, 23)),
    ("除夕", Rule::Eve),
    ("春节", Rule::Lunar(1, 1)),
    ("元宵节", Rule::Lunar(1, 15)),
    ("情人节", Rule::Fixed(2, 14)),
    ("妇女节", Rule::Fixed(3, 8)),
    ("植树节", Rule::Fixed(3, 12)),
    ("清明节", Rule::Sun(4, 4.81)),
    ("劳动节", Rule::Fixed(5, 1)),
    ("青年节", Rule::Fixed(5, 4)),
    ("母亲节", Rule::Weekday(2, 5, Weekday::Sunday)),
    ("儿童节", Rule::Fixed(6, 1)),
    ("端午节", Rule::Lunar(5, 5)),
    ("父亲节", Rule::Weekday(3, 6, Weekday::Sunday)),
    ("七夕", Rule::Lunar(7, 7)),
    ("中元节", Rule::Lunar(7, 15)),
    ("教师节", Rule::Fixed(9, 10)),
    ("中秋节", Rule::Lunar(8, 15)),
    ("国庆节", Rule::Fixed(10, 1)),
    ("重阳节", Rule::Lunar(9, 9)),
    ("万圣节", Rule::Fixed(10, 31)),
    ("感恩节", Rule::Weekday(4, 11, Weekday::Thursday)),
    ("冬至", Rule::Sun(12, 21.94)),
    ("圣诞节", Rule::Fixed(12, 25)),
];

pub fn festivals() -> impl Iterator<Item = &'static str> {
    FESTIVALS.iter().map(|(name, _)| *name)
}

/// The months of a Chinese year: number, whether it is a repeated one, first
/// day and length.
fn months(year: i16) -> Option<Vec<(i8, bool, Date, i8)>> {
    let (_, month, day, leap, long) = *YEARS.iter().find(|(y, ..)| *y == year)?;
    let mut begin = Date::new(year, month, day).ok()?;
    let count = if leap > 0 { 13 } else { 12 };
    let mut number = 0;
    let mut all = Vec::with_capacity(count);
    for i in 0..count {
        let repeated = leap > 0 && i == leap as usize;
        number += !repeated as i8;
        let length = if long & 1 << i == 0 { 29 } else { 30 };
        all.push((number, repeated, begin, length));
        begin = begin.checked_add(i64::from(length).days()).ok()?;
    }
    Some(all)
}

/// The day of a date in the Chinese calendar. Not every month has a 30th.
fn lunar(year: i16, month: i8, day: i8) -> Option<Date> {
    let (_, _, begin, length) = *months(year)?.iter().find(|(number, repeated, ..)| *number == month && !repeated)?;
    if !(1..=length).contains(&day) { None } else { begin.checked_add(i64::from(day - 1).days()).ok() }
}

/// `腊月初八` for a day of the usual calendar.
pub fn lunar_name(date: Date) -> Option<String> {
    let all = [date.year(), date.year() - 1].into_iter().filter_map(months).flatten();
    let inside = |begin: Date, length: i8| begin <= date && (date - begin).get_days() < i32::from(length);
    let (number, repeated, begin, _) = all.into_iter().find(|(_, _, begin, length)| inside(*begin, *length))?;
    const MONTHS: [&str; 12] = ["正", "二", "三", "四", "五", "六", "七", "八", "九", "十", "冬", "腊"];
    const DIGITS: [&str; 10] = ["十", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
    let day = (date - begin).get_days() + 1;
    let tens = match day {
        1..=10 => "初",
        11..=19 => "十",
        20 => "二",
        21..=29 => "廿",
        _ => "三",
    };
    let leap = if repeated { "闰" } else { "" };
    Some(format!("{leap}{}月{tens}{}", MONTHS[number as usize - 1], DIGITS[day as usize % 10]))
}

fn in_year(rule: &Rule, year: i16) -> Option<Date> {
    match *rule {
        Rule::Fixed(month, day) => Date::new(year, month, day).ok(),
        Rule::Lunar(month, day) => lunar(year, month, day),
        Rule::Eve => lunar(year, 1, 1)?.yesterday().ok(),
        Rule::Weekday(nth, month, weekday) => Date::new(year, month, 1).ok()?.nth_weekday_of_month(nth, weekday).ok(),
        Rule::Sun(month, day) => {
            let years = year - 2000;
            let day = (f64::from(years) * 0.2422 + day) as i16 - years / 4;
            Date::new(year, month, day as i8).ok()
        }
    }
}

/// The next time from this day on. Those of the last Chinese month are in the
/// following year.
fn next(rule: &Rule, today: Date) -> Option<Date> {
    (today.year() - 1..=today.year() + 1).filter_map(|year| in_year(rule, year)).find(|date| *date >= today)
}

/// The next festival of this name, one of [`festivals`].
pub fn festival(name: &str, today: Date) -> Option<Date> {
    next(&FESTIVALS.iter().find(|(known, _)| *known == name)?.1, today)
}

/// The next time of a day in the Chinese calendar, given as `08-15`.
pub fn lunar_day(text: &str, today: Date) -> Option<Date> {
    let (month, day) = text.split_once('-')?;
    next(&Rule::Lunar(month.trim().parse().ok()?, day.trim().parse().ok()?), today)
}

/// Whole days between two dates, negative for the past.
pub fn days_until(today: Date, date: Date) -> i32 {
    let whole = SpanRound::new().largest(Unit::Day).days_are_24_hours();
    (date - today).round(whole).map_or(0, |span| span.get_days())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> Date {
        text.parse().unwrap()
    }

    #[test]
    fn festivals_come_again_every_year() {
        let today = day("2026-12-26");
        for (name, date) in [
            ("春节", "2027-02-06"),
            ("除夕", "2027-02-05"),
            ("元宵节", "2027-02-20"),
            ("腊八节", "2027-01-15"),
            ("元旦", "2027-01-01"),
            ("清明节", "2027-04-05"),
            ("端午节", "2027-06-09"),
            ("中秋节", "2027-09-15"),
            ("母亲节", "2027-05-09"),
            ("父亲节", "2027-06-20"),
            ("感恩节", "2027-11-25"),
            ("冬至", "2027-12-22"),
            ("圣诞节", "2027-12-25"),
        ] {
            assert_eq!(festival(name, today), Some(day(date)), "{name}");
        }
        assert_eq!(festival("圣诞节", day("2026-12-25")), Some(day("2026-12-25")), "today counts");
        assert_eq!(festival("腊八节", day("2027-01-16")), Some(day("2028-01-04")));
        assert_eq!(festival("没有", today), None);
        assert!(festivals().all(|name| festival(name, today).is_some()));
        assert_eq!((days_until(today, day("2027-02-06")), days_until(today, day("2026-12-01"))), (42, -25));
    }

    #[test]
    fn days_have_a_name_in_the_chinese_calendar() {
        for (date, name) in [
            ("2026-12-26", "冬月十八"),
            ("2027-02-05", "腊月廿九"),
            ("2027-02-06", "正月初一"),
            ("2025-07-25", "闰六月初一"),
            ("2025-08-22", "闰六月廿九"),
            ("2026-09-25", "八月十五"),
            ("2033-12-22", "闰冬月初一"),
            ("2024-02-29", "正月二十"),
        ] {
            assert_eq!(lunar_name(day(date)).as_deref(), Some(name), "{date}");
        }
        assert_eq!(lunar_name(day("2020-01-01")), None);
        assert_eq!(lunar_day("08-15", day("2026-12-26")), Some(day("2027-09-15")));
        assert_eq!(lunar_day("8-3", day("2026-01-01")), Some(day("2026-09-13")));
        assert!(lunar_day("13-01", day("2026-01-01")).is_none() && lunar_day("x", day("2026-01-01")).is_none());
    }
}
