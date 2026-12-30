//! The page with all applications, and what surrounds one of them. Positions
//! are shared with touch handling in `core`.

use super::canvas::{Gray, Rect};
use super::pages::{BAR, HEAD, LEFT, RIGHT, Renderer, WIDTH};
use super::scene::{AppPage, Clock, Cover, Launcher, SIGN};
use super::text::{H, V, bold, regular};
use super::{Panel, note};

const BLACK: u8 = 0;
const WHITE: u8 = 255;
/// Below the header of the large panel.
const TOP: i32 = 84;

/// The sign in the header of the start page that leads to all applications.
/// Whoever touches the corner means it.
pub const CORNER: Rect = Rect::new(840, 0, 960, 84);

impl Panel {
    /// How many applications are side by side, and how many a page has.
    pub const fn grid(self) -> (usize, usize) {
        match self {
            Self::Wide => (5, 10),
            Self::Note => (4, 8),
        }
    }

    /// Sides of an icon on the page with all of them, and on a card.
    pub const fn icons(self) -> (u32, u32) {
        match self {
            Self::Wide => (112, 112),
            Self::Note => (60, 40),
        }
    }
}

/// The places of the applications. If there is more than one page, the large
/// panel has buttons below them.
pub fn places(panel: Panel, pages: usize) -> Vec<Rect> {
    let (columns, count) = panel.grid();
    let (left, width, top, height) = match panel {
        Panel::Wide => (LEFT, WIDTH, TOP, if pages > 1 { 186 } else { 220 }),
        Panel::Note => (note::LEFT, note::WIDTH, note::TOP, (note::BOTTOM - note::TOP) / 2),
    };
    let edge = |i: usize| left + width * i as i32 / columns as i32;
    let place = |i: usize| {
        let (column, y) = (i % columns, top + (i / columns) as i32 * height);
        Rect::new(edge(column), y, edge(column + 1), y + height)
    };
    (0..count).map(place).collect()
}

/// A picture that is black on white. It stands on black the other way round.
pub(super) fn stamp(im: &mut Gray, picture: &Gray, (x, y): (i32, i32), inverted: bool) {
    if inverted {
        let px = picture.px.iter().map(|p| 255 - p).collect();
        im.paste(&Gray { w: picture.w, h: picture.h, px }, x, y);
    } else {
        im.paste(picture, x, y);
    }
}

/// Four squares, as wherever something leads to all applications.
pub(super) fn squares(im: &mut Gray, (x, y): (i32, i32), side: i32, chosen: bool) {
    let part = (side * 2 / 5).max(3);
    if chosen {
        let room = side / 3;
        im.round_rect((x - room, y - room, x + side + room - 1, y + side + room - 1), room, 0, BLACK);
    }
    let ink = if chosen { WHITE } else { BLACK };
    for (dx, dy) in [(0, 0), (side - part, 0), (0, side - part), (side - part, side - part)] {
        let (x, y) = (x + dx, y + dy);
        im.round_rect((x, y, x + part - 1, y + part - 1), part / 5, 0, ink);
    }
}

impl Renderer {
    /// The sign at the right end of the header, and where it begins.
    pub(super) fn corner(&mut self, im: &mut Gray, focus: Option<usize>) -> i32 {
        const SIDE: i32 = 32;
        squares(im, (RIGHT - 2 - SIDE, HEAD - SIDE / 2), SIDE, focus == Some(SIGN));
        RIGHT - 2 - SIDE
    }

    pub(super) fn launcher(&mut self, im: &mut Gray, clock: Clock, s: &Launcher) {
        self.header(im, clock, "应用", true, "");
        let (page, pages) = s.place;
        for (i, (area, (name, icon))) in places(Panel::Wide, pages).into_iter().zip(&s.apps).enumerate() {
            if s.focus == Some(i) {
                im.round_rect((area.x0 + 6, area.y0 + 6, area.x1 - 7, area.y1 - 7), 18, 6, BLACK);
            }
            let (middle, top) = ((area.x0 + area.x1) / 2, area.y0 + if pages > 1 { 18 } else { 34 });
            self.icon_or_letter(im, icon, name, (middle - 56, top), 112);
            let (name, style) = self.fonts.fitted(name, bold(30), area.width() - 28, 20);
            self.fonts.text(im, middle, top + 136, &name, style, BLACK, H::Middle, V::Middle);
        }
        if pages > 1 {
            self.button(im, BAR[0], "", "上一页", -1);
            let place = format!("{} / {pages}", page + 1);
            let y = (BAR[1].y0 + BAR[1].y1) / 2;
            self.fonts.text(im, 480, y, &place, regular(28), BLACK, H::Middle, V::Middle);
            self.button(im, BAR[2], "", "下一页", 1);
        }
    }

    pub(super) fn note_launcher(&mut self, im: &mut Gray, clock: Clock, s: &Launcher) {
        let (page, pages) = s.place;
        let side = if pages > 1 { format!("{} / {pages}", page + 1) } else { String::new() };
        self.note_header(im, clock, "应用", true, &side);
        for (i, (area, (name, icon))) in places(Panel::Note, pages).into_iter().zip(&s.apps).enumerate() {
            if s.focus == Some(i) {
                im.round_rect((area.x0 + 2, area.y0 + 2, area.x1 - 3, area.y1 - 3), 10, 3, BLACK);
            }
            let middle = (area.x0 + area.x1) / 2;
            self.icon_or_letter(im, icon, name, (middle - 30, area.y0 + 12), 60);
            let (name, style) = self.fonts.fitted(name, bold(18), area.width() - 12, 13);
            self.fonts.text(im, middle, area.y0 + 92, &name, style, BLACK, H::Middle, V::Middle);
        }
        self.note_keys(im, &[("上下", "选择"), ("确认", "打开"), ("长按上", "返回")]);
    }

    /// The icon of an application. One that cannot be read becomes the first
    /// letter of the name.
    pub(super) fn icon_or_letter(&mut self, im: &mut Gray, icon: &Cover, name: &str, (x, y): (i32, i32), side: i32) {
        if let Some(icon) = &icon.0 {
            return im.paste(icon, x, y);
        }
        im.round_rect((x, y, x + side - 1, y + side - 1), side / 5, (side / 20).max(2), BLACK);
        let letter: String = name.chars().take(1).collect();
        let size = (side * 11 / 20) as u16;
        self.fonts.text(im, x + side / 2, y + side / 2, &letter, bold(size), BLACK, H::Middle, V::Middle);
    }

    /// Returns where shades have to stay.
    pub(super) fn app(&mut self, im: &mut Gray, clock: Clock, s: &AppPage) -> Option<Rect> {
        if !s.is_alone() {
            self.header(im, clock, &s.name, true, "");
        }
        self.app_picture(im, s, TOP, (44, 30));
        let down = if s.is_alone() { 0 } else { TOP };
        s.shades.map(|area| Rect::new(area.x0, area.y0 + down, area.x1, area.y1 + down))
    }

    pub(super) fn note_app(&mut self, im: &mut Gray, clock: Clock, s: &AppPage) {
        if !s.is_alone() {
            self.note_header(im, clock, &s.name, true, "");
        }
        self.app_picture(im, s, note::TOP, (24, 17));
        if !s.is_alone() {
            let mut keys: Vec<(&str, &str)> = s.keys.iter().map(|(key, use_)| (key.as_str(), use_.as_str())).collect();
            keys.push(("长按上", "返回"));
            self.note_keys(im, &keys);
        }
    }

    fn app_picture(&mut self, im: &mut Gray, s: &AppPage, top: i32, (large, small): (u16, u16)) {
        if let Some(picture) = &s.picture.0 {
            return im.paste(picture, 0, if s.is_alone() { 0 } else { top });
        }
        let (middle, room) = (im.w as i32 / 2, im.w as i32 - 2 * large as i32);
        let (title, below) = &s.message;
        let lines = self.fonts.lines(below, regular(small), room, 4);
        let step = small as i32 * 3 / 2;
        let mut y = (top + im.h as i32 - lines.len() as i32 * step) / 2 - large as i32 / 2;
        let (title, style) = self.fonts.fitted(title, bold(large), room, small);
        self.fonts.text(im, middle, y, &title, style, BLACK, H::Middle, V::Middle);
        y += large as i32 + small as i32 / 3;
        for line in lines {
            self.fonts.text(im, middle, y, &line, regular(small), BLACK, H::Middle, V::Middle);
            y += step;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applications_fill_a_page_without_overlapping() {
        for (panel, pages) in [(Panel::Wide, 1), (Panel::Wide, 2), (Panel::Note, 1), (Panel::Note, 3)] {
            let cells = places(panel, pages);
            assert_eq!(cells.len(), panel.grid().1);
            let (w, h) = panel.size();
            let bottom = if pages > 1 && panel == Panel::Wide { BAR[0].y0 } else { h as i32 };
            for (i, a) in cells.iter().enumerate() {
                assert!(a.x0 >= 0 && a.x1 <= w as i32 && a.y1 <= bottom, "{a:?}");
                assert!(cells[..i].iter().all(|b| b.x1 <= a.x0 || b.y1 <= a.y0), "{a:?}");
            }
        }
    }
}
