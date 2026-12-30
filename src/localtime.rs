//! The time where the user is.
//!
//! That is the time of this computer, except for servers: many of them run on
//! UTC, wherever they stand.

use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
use parking_lot::RwLock;

static CHOSEN: RwLock<Option<TimeZone>> = RwLock::new(None);

pub fn zone() -> TimeZone {
    CHOSEN.read().clone().unwrap_or_else(TimeZone::system)
}

pub fn now() -> ZonedDateTime {
    Timestamp::now().to_zoned_datetime(zone())
}

/// A zone by its name, for example `Asia/Shanghai`.
pub fn known(name: &str) -> Option<TimeZone> {
    (name.len() <= 64).then(|| TimeZone::get(name).ok()).flatten()
}

/// Use this zone from now on, or that of the computer if the name is empty.
pub fn choose(name: &str) {
    *CHOSEN.write() = known(name);
}

/// How far the clocks of a zone are from UTC now, such as `UTC+8`.
fn offset_of(zone: &TimeZone) -> String {
    let minutes = zone.to_offset(Timestamp::now()).seconds() / 60;
    let (sign, hours, rest) = (if minutes < 0 { '-' } else { '+' }, minutes.abs() / 60, minutes.abs() % 60);
    if rest == 0 { format!("UTC{sign}{hours}") } else { format!("UTC{sign}{hours}:{rest:02}") }
}

/// The same for the user, and for the computer itself.
pub fn offsets() -> [String; 2] {
    [offset_of(&zone()), offset_of(&TimeZone::system())]
}

/// The zone of the computer itself, empty if it has no name.
pub fn system() -> String {
    TimeZone::system().iana_name().unwrap_or_default().to_string()
}

/// Whether nobody has told this computer where it stands.
pub fn is_unset() -> bool {
    let names = ["", "UTC", "Etc/UTC", "Etc/UCT", "Etc/GMT", "GMT", "Etc/Unknown"];
    names.contains(&system().as_str()) && TimeZone::system().to_offset(Timestamp::now()).is_zero()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_are_known_by_name() {
        let noon = "2026-12-25T04:00:00Z".parse::<Timestamp>().unwrap();
        let there = noon.to_zoned_datetime(known("Asia/Shanghai").unwrap());
        assert_eq!((there.hour(), there.day()), (12, 25));
        assert!(known("Asia/Nowhere").is_none() && known("").is_none() && known(&"x".repeat(80)).is_none());
    }

    #[test]
    fn a_zone_tells_how_far_it_is_from_utc() {
        // These have the same time all year.
        let zones = [
            ("Asia/Shanghai", "UTC+8"),
            ("Pacific/Honolulu", "UTC-10"),
            ("Asia/Kolkata", "UTC+5:30"),
            ("UTC", "UTC+0"),
        ];
        for (name, offset) in zones {
            assert_eq!(offset_of(&known(name).unwrap()), offset, "{name}");
        }
    }
}
