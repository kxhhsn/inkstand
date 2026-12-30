//! Keys by their numbers in the standard for input devices (HID), for systems
//! where this program reads the reports of a remote itself.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The page of keyboards. Remotes for televisions mostly use it as well.
const KEYBOARD: u16 = 0x07;
/// The page of media keys.
const MEDIA: u16 = 0x0c;

/// Linux repeats a held key after this time, and then this often.
const FIRST: Duration = Duration::from_millis(250);
const NEXT: Duration = Duration::from_millis(33);
/// The release of a key gets lost if the connection breaks meanwhile.
const LONGEST: Duration = Duration::from_secs(20);

/// Name of a key as it appears in saved mappings, which use those of Linux.
fn key(page: u16, usage: u16) -> Option<&'static str> {
    Some(match (page, usage) {
        (KEYBOARD, 0x28) => "KEY_ENTER",
        (KEYBOARD, 0x29) => "KEY_ESC",
        (KEYBOARD, 0x2a) => "KEY_BACKSPACE",
        // The TV key of Xiaomi's remotes.
        (KEYBOARD, 0x35) => "KEY_GRAVE",
        (KEYBOARD, 0x3e) => "KEY_F5",
        (KEYBOARD, 0x4a) => "KEY_HOME",
        (KEYBOARD, 0x4b) => "KEY_PAGEUP",
        (KEYBOARD, 0x4e) => "KEY_PAGEDOWN",
        (KEYBOARD, 0x4f) => "KEY_RIGHT",
        (KEYBOARD, 0x50) => "KEY_LEFT",
        (KEYBOARD, 0x51) => "KEY_DOWN",
        (KEYBOARD, 0x52) => "KEY_UP",
        (KEYBOARD, 0x58) => "KEY_KPENTER",
        (KEYBOARD, 0x65) => "KEY_COMPOSE",
        // On Linux the power key has to become F24, so it has that name here.
        (KEYBOARD, 0x66 | 0x73) | (MEDIA, 0x30) => "KEY_F24",
        (KEYBOARD, 0x7f) | (MEDIA, 0xe2) => "KEY_MUTE",
        (KEYBOARD, 0x80) | (MEDIA, 0xe9) => "KEY_VOLUMEUP",
        (KEYBOARD, 0x81) | (MEDIA, 0xea) => "KEY_VOLUMEDOWN",
        (KEYBOARD, 0xf1) | (MEDIA, 0x224) => "KEY_BACK",
        (MEDIA, 0x40) => "KEY_MENU",
        (MEDIA, 0x41) => "KEY_SELECT",
        (MEDIA, 0x42) => "KEY_UP",
        (MEDIA, 0x43) => "KEY_DOWN",
        (MEDIA, 0x44) => "KEY_LEFT",
        (MEDIA, 0x45) => "KEY_RIGHT",
        (MEDIA, 0x46) => "KEY_ESC",
        (MEDIA, 0x89) => "KEY_TV",
        (MEDIA, 0xb0) => "KEY_PLAY",
        (MEDIA, 0xb1) => "KEY_PAUSE",
        (MEDIA, 0xb3) => "KEY_FASTFORWARD",
        (MEDIA, 0xb4) => "KEY_REWIND",
        (MEDIA, 0xb5) => "KEY_NEXTSONG",
        (MEDIA, 0xb6) => "KEY_PREVIOUSSONG",
        (MEDIA, 0xb7) => "KEY_STOPCD",
        (MEDIA, 0xcd) => "KEY_PLAYPAUSE",
        (MEDIA, 0xcf) => "KEY_VOICECOMMAND",
        (MEDIA, 0x221) => "KEY_SEARCH",
        (MEDIA, 0x223) => "KEY_HOMEPAGE",
        _ => return None,
    })
}

/// Every key a remote may have, also those that have no name here.
#[cfg(any(target_os = "macos", test))]
pub fn all() -> impl Iterator<Item = (u16, u16)> {
    // The first numbers are no keys but what a keyboard says about itself.
    let keyboard = (4..=0xff).map(|usage| (KEYBOARD, usage));
    keyboard.chain((1..0x300).map(|usage| (MEDIA, usage)).filter(|(page, usage)| key(*page, *usage).is_some()))
}

/// A report names all keys that are down. This tells what has changed: 1 for a
/// press, 0 for a release, and 2 again and again while a key is held.
#[derive(Default)]
pub struct Held {
    /// Reports with different numbers have different keys.
    down: BTreeMap<u8, Vec<&'static str>>,
    /// The key that was pressed last, since when, and when it repeats.
    last: Option<(&'static str, Instant, Instant)>,
}

impl Held {
    /// The usages, each with its page, in a report with this number.
    pub fn report(
        &mut self, number: u8, usages: impl Iterator<Item = (u16, u16)>, now: Instant,
    ) -> Vec<(&'static str, i32)> {
        let keys: Vec<&'static str> = usages.filter_map(|(page, usage)| key(page, usage)).collect();
        let before = self.down.insert(number, keys.clone()).unwrap_or_default();
        let mut events: Vec<_> = before.iter().filter(|k| !keys.contains(k)).map(|k| (*k, 0)).collect();
        if self.last.is_some_and(|(k, ..)| events.contains(&(k, 0))) {
            self.last = None;
        }
        for name in keys.into_iter().filter(|k| !before.contains(k)) {
            events.push((name, 1));
            self.last = Some((name, now, now + FIRST));
        }
        events
    }

    /// Nothing is held any more, because the remote is gone.
    pub fn release(&mut self) -> Vec<(&'static str, i32)> {
        self.last = None;
        std::mem::take(&mut self.down).into_values().flatten().map(|name| (name, 0)).collect()
    }

    /// When [`Held::tick`] has to be called next.
    pub fn deadline(&self) -> Option<Instant> {
        self.last.map(|(.., at)| at)
    }

    pub fn tick(&mut self, now: Instant) -> Option<(&'static str, i32)> {
        let (name, since, at) = self.last.as_mut()?;
        if now < *at {
            return None;
        }
        let event = (*name, 2);
        *at = now + NEXT;
        if now - *since > LONGEST {
            self.last = None;
        }
        Some(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_keys_can_be_kept_from_the_system() {
        let all: Vec<_> = all().collect();
        // Those of a real Xiaomi remote, and some of others.
        for usage in [0xf1, 0x80, 0x81, 0x52, 0x51, 0x50, 0x4f, 0x28, 0x4a, 0x65, 0x35, 0x66, 0x3e] {
            assert!(all.contains(&(KEYBOARD, usage)), "{usage:x}");
        }
        assert!(all.contains(&(MEDIA, 0xe9)) && all.contains(&(MEDIA, 0x223)));
        // The first ones are no keys.
        assert!(!all.contains(&(KEYBOARD, 1)) && all.len() < 400);
    }

    #[test]
    fn every_key_of_a_xiaomi_remote_has_its_name() {
        // As a real one sent them.
        let keys = [
            (0x50, "KEY_LEFT"),
            (0x4f, "KEY_RIGHT"),
            (0x51, "KEY_DOWN"),
            (0x52, "KEY_UP"),
            (0x28, "KEY_ENTER"),
            (0x66, "KEY_F24"),
            (0xf1, "KEY_BACK"),
            (0x80, "KEY_VOLUMEUP"),
            (0x81, "KEY_VOLUMEDOWN"),
            (0x4a, "KEY_HOME"),
            (0x65, "KEY_COMPOSE"),
            (0x35, "KEY_GRAVE"),
        ];
        for (usage, name) in keys {
            assert_eq!(key(KEYBOARD, usage), Some(name));
            assert!(crate::remote::profiles::keys_of("小米蓝牙语音遥控器").contains(&name), "{name}");
        }
        assert!(crate::remote::profiles::is_voice_key(key(KEYBOARD, 0x3e).unwrap()));
        assert_eq!((key(0xff00, 0x28), key(KEYBOARD, 0)), (None, None));
    }

    #[test]
    fn a_key_goes_down_repeats_and_comes_up() {
        let (mut held, begun) = (Held::default(), Instant::now());
        let at = |ms: u64| begun + Duration::from_millis(ms);
        let keys = |usages: &'static [u16]| usages.iter().map(|u| (KEYBOARD, *u));
        assert_eq!(held.report(1, keys(&[0x52]), at(0)), [("KEY_UP", 1)]);
        // A report of another kind says nothing about it.
        assert_eq!(held.report(6, [(0xff00, 1)].into_iter(), at(1)), []);
        assert_eq!((held.tick(at(249)), held.deadline()), (None, Some(at(250))));
        assert_eq!((held.tick(at(250)), held.tick(at(260))), (Some(("KEY_UP", 2)), None));
        assert_eq!(held.tick(at(283)), Some(("KEY_UP", 2)));
        // Another one takes over, and only that repeats.
        assert_eq!(held.report(1, keys(&[0x52, 0x4f]), at(300)), [("KEY_RIGHT", 1)]);
        assert_eq!(held.report(1, keys(&[0x4f]), at(310)), [("KEY_UP", 0)]);
        assert_eq!(held.tick(at(550)), Some(("KEY_RIGHT", 2)));
        assert_eq!(held.report(1, keys(&[]), at(560)), [("KEY_RIGHT", 0)]);
        assert_eq!((held.deadline(), held.tick(at(9000))), (None, None));
    }

    #[test]
    fn a_lost_release_does_not_repeat_for_ever() {
        let (mut held, begun) = (Held::default(), Instant::now());
        held.report(1, [(KEYBOARD, 0x80)].into_iter(), begun);
        assert!(held.tick(begun + LONGEST + FIRST).is_some());
        assert_eq!(held.deadline(), None);
        assert_eq!(held.release(), [("KEY_VOLUMEUP", 0)]);
        assert_eq!(held.release(), []);
    }
}
