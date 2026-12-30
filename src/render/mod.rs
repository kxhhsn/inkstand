//! Drawing for the panels.

pub mod apps;
pub mod canvas;
pub mod home;
pub mod note;
pub mod pages;
pub mod scene;
pub mod store;
pub mod text;

use canvas::Rect;
use serde::{Serialize, Serializer};

/// The kinds of screens. Every page and every application is laid out for each
/// of them on its own. What belongs to another one is listed in
/// `docs/architecture.md`; the control page and the tests go through [`ALL`].
///
/// [`ALL`]: Panel::ALL
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Panel {
    /// 960×540 with touch: PaperS3 and every browser.
    #[default]
    Wide,
    /// 400×300 with three keys: the Zectrix NOTE4.
    Note,
}

impl Panel {
    pub const ALL: [Self; 2] = [Self::Wide, Self::Note];

    /// What settings and applications call it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Wide => "papers3",
            Self::Note => "note4",
        }
    }

    /// What people call it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Wide => "PaperS3",
            Self::Note => "NOTE4",
        }
    }

    /// What else shows the same picture.
    pub const fn also(self) -> &'static str {
        match self {
            Self::Wide => "平板与手机",
            Self::Note => "",
        }
    }

    pub fn named(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|panel| panel.id() == id)
    }

    /// Whether somebody can touch it.
    pub const fn touch(self) -> bool {
        match self {
            Self::Wide => true,
            Self::Note => false,
        }
    }

    /// Whether it has keys of its own, of which two lead through everything.
    /// Something is always selected there.
    pub const fn keys(self) -> bool {
        match self {
            Self::Wide => false,
            Self::Note => true,
        }
    }

    /// Whether long names have no room.
    pub const fn small(self) -> bool {
        match self {
            Self::Wide => false,
            Self::Note => true,
        }
    }

    /// Whether a new picture takes about a second. Several lines of a song are
    /// shown at once then.
    pub const fn slow(self) -> bool {
        match self {
            Self::Wide => false,
            Self::Note => true,
        }
    }

    /// Whether photos keep their shades of gray.
    pub const fn shades(self) -> bool {
        match self {
            Self::Wide => true,
            Self::Note => false,
        }
    }

    /// Whether the first card of the start page is a large one.
    pub const fn enlarges(self) -> bool {
        match self {
            Self::Wide => true,
            Self::Note => false,
        }
    }

    /// Where the cards of the start page are.
    pub fn home_cards(self, count: usize) -> Vec<Rect> {
        match self {
            Self::Wide => home::home_cards(count),
            Self::Note => note::home_cards(count),
        }
    }

    pub fn size(self) -> (usize, usize) {
        match self {
            Self::Wide => (pages::W, pages::H_PX),
            Self::Note => (note::W, note::H_PX),
        }
    }

    /// The cover on the page of the song that is played.
    pub fn song_cover(self) -> Rect {
        match self {
            Self::Wide => pages::MUSIC_COVER,
            Self::Note => note::MUSIC_COVER,
        }
    }

    /// How many songs a page of the list has.
    pub const fn list_rows(self) -> usize {
        match self {
            Self::Wide => pages::LIST_ROWS,
            Self::Note => note::LIST_ROWS,
        }
    }

    /// The cover on a card of the start page. The large panel has a sign
    /// there, because shades of gray take a slow refresh.
    pub fn card_cover(self, count: usize, index: usize) -> Option<Rect> {
        match self {
            Self::Wide => None,
            // Half a line has no room for one.
            Self::Note if count > 3 && index >= 2 => None,
            Self::Note => note::home_cards(count).get(index).copied().map(note::card_cover),
        }
    }
}

impl Serialize for Panel {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(self.id())
    }
}
