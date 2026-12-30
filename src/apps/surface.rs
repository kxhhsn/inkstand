//! What an application draws on. The panels show black and white many times
//! faster than anything between, so a shade becomes a pattern of dots.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use image::imageops::FilterType;
use parking_lot::Mutex;

use crate::render::canvas::{Gray, Path, Rect, rasterize};
use crate::render::text::{Fonts, H, V, bold, regular};

const BLACK: u8 = 0;
const WHITE: u8 = 255;

/// All applications write with the same letters.
static FONTS: LazyLock<Mutex<Fonts>> = LazyLock::new(|| Mutex::new(Fonts::load()));

/// The order in which the dots of a pattern become white.
const DOTS: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

fn dot(shade: f32, x: usize, y: usize) -> u8 {
    if shade * 64.0 > DOTS[y % 8][x % 8] as f32 + 0.5 { WHITE } else { BLACK }
}

/// Where a text stands and what it looks like.
#[derive(Clone, Copy, Debug)]
pub struct Lettering {
    pub size: u16,
    pub bold: bool,
    pub across: H,
    pub down: V,
    pub shade: f32,
    /// The text is cut to this width; 0 for as much as it needs.
    pub width: i32,
}

/// A picture, mostly in black and white, and which of its pixels count.
struct Picture {
    dots: Gray,
    there: Vec<bool>,
}

/// The size and how it is drawn belong to the name.
type Kept = HashMap<(String, i32, i32, As), Option<Arc<Picture>>>;

/// How a picture is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct As {
    pub inverted: bool,
    /// With the shades of the large panel. It takes that much longer.
    pub shaded: bool,
}

pub struct Surface {
    pub picture: Gray,
    kept: Kept,
    /// Whether this panel shows shades at all, and where some were drawn.
    shades: bool,
    shaded: Option<Rect>,
}

fn style(size: u16, heavy: bool) -> crate::render::text::Style {
    let size = size.clamp(8, 400);
    if heavy { bold(size) } else { regular(size) }
}

/// The width of a text.
pub fn measure(text: &str, size: u16, heavy: bool) -> i32 {
    FONTS.lock().width(text, style(size, heavy))
}

/// The lines a text needs at this width.
pub fn wrap(text: &str, size: u16, heavy: bool, width: i32, limit: usize) -> Vec<String> {
    FONTS.lock().lines(text, style(size, heavy), width.max(1), limit.clamp(1, 200))
}

impl Default for Surface {
    fn default() -> Self {
        Self { picture: Gray::new(1, 1, WHITE), kept: HashMap::new(), shades: false, shaded: None }
    }
}

impl Surface {
    pub fn begin(&mut self, w: usize, h: usize, shades: bool) {
        self.picture = Gray::new(w, h, WHITE);
        (self.shades, self.shaded) = (shades, None);
    }

    /// What has been drawn, in pure black and white except for an area.
    pub fn finish(&mut self) -> (Gray, Option<Rect>) {
        let mut done = std::mem::replace(&mut self.picture, Gray::new(1, 1, WHITE));
        done.threshold(self.shaded);
        (done, self.shaded)
    }

    /// The files of the application have changed.
    pub fn forget(&mut self) {
        self.kept.clear();
    }

    pub fn clear(&mut self, shade: f32) {
        let (w, h) = (self.picture.w as i32, self.picture.h as i32);
        self.rect(0, 0, w, h, 0, 0, shade);
    }

    fn fill(&mut self, path: &Path, shade: f32) {
        let mask = rasterize(path);
        if shade <= 0.0 || shade >= 1.0 {
            return self.picture.blend(&mask, 0, 0, if shade <= 0.0 { BLACK } else { WHITE });
        }
        let (w, h) = (self.picture.w as i32, self.picture.h as i32);
        for (row, line) in mask.cover.chunks_exact(mask.w.max(1)).enumerate() {
            let y = mask.y + row as i32;
            for (x, _) in (mask.x..).zip(line).filter(|(x, cover)| **cover >= 128 && (0..w).contains(x)) {
                if (0..h).contains(&y) {
                    self.picture.px[y as usize * w as usize + x as usize] = dot(shade, x as usize, y as usize);
                }
            }
        }
    }

    /// `line` 0 fills it.
    #[allow(clippy::too_many_arguments)]
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, line: i32, shade: f32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let edge = |i: i32| i as f32;
        let (x0, y0, x1, y1) = (edge(x), edge(y), edge(x) + edge(w), edge(y) + edge(h));
        let r = edge(radius.clamp(0, w.min(h) / 2));
        let mut path = Path::default();
        path.round_rect(x0, y0, x1, y1, r, false);
        if line > 0 && 2 * line < w.min(h) {
            let l = edge(line);
            path.round_rect(x0 + l, y0 + l, x1 - l, y1 - l, (r - l).max(0.0), true);
        }
        self.fill(&path, shade);
    }

    pub fn circle(&mut self, x: f32, y: f32, r: f32, line: f32, shade: f32) {
        if r <= 0.0 {
            return;
        }
        let mut path = Path::default();
        path.ellipse(x, y, r, r, false);
        if line > 0.0 && line < r {
            path.ellipse(x, y, r - line, r - line, true);
        }
        self.fill(&path, shade);
    }

    /// A line through these points, with round corners.
    pub fn line(&mut self, points: &[(f32, f32)], width: f32, shade: f32) {
        let half = width.max(1.0) / 2.0;
        for (i, &(x, y)) in points.iter().enumerate() {
            if width > 2.0 && i > 0 && i + 1 < points.len() {
                self.circle(x, y, half, 0.0, shade);
            }
        }
        for pair in points.windows(2) {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            let length = (bx - ax).hypot(by - ay);
            if length > 0.0 {
                let (nx, ny) = ((ay - by) / length * half, (bx - ax) / length * half);
                let mut path = Path::default();
                path.polygon(&[(ax + nx, ay + ny), (bx + nx, by + ny), (bx - nx, by - ny), (ax - nx, ay - ny)]);
                self.fill(&path, shade);
            }
        }
    }

    pub fn polygon(&mut self, points: &[(f32, f32)], shade: f32) {
        if points.len() > 2 {
            let mut path = Path::default();
            path.polygon(points);
            self.fill(&path, shade);
        }
    }

    /// A filled shape, written like the `d` of a path in an SVG file.
    pub fn shape(&mut self, text: &str, (x, y): (f32, f32), scale: f32, shade: f32) -> bool {
        let path = outline(text, |px, py| (x + px * scale, y + py * scale));
        path.is_some_and(|path| {
            self.fill(&path, shade);
            true
        })
    }

    /// Returns how wide the text became.
    pub fn text(&mut self, text: &str, (x, y): (i32, i32), as_: Lettering) -> i32 {
        let style = style(as_.size, as_.bold);
        let fonts = &mut *FONTS.lock();
        let cut = (as_.width > 0).then(|| fonts.fit(text, style, as_.width));
        let text = cut.as_deref().unwrap_or(text);
        // There is no use for grey letters: their dots would not be legible.
        let ink = if as_.shade < 0.5 { BLACK } else { WHITE };
        fonts.text(&mut self.picture, x, y, text, style, ink, as_.across, as_.down);
        fonts.width(text, style)
    }

    /// A picture of the application, at this size. `read` gets its file.
    pub fn image(
        &mut self, name: &str, (x, y): (i32, i32), (w, h): (i32, i32), how: As, read: impl FnOnce() -> Option<Vec<u8>>,
    ) -> bool {
        let (w, h) = (w.clamp(0, 2000), h.clamp(0, 2000));
        let how = As { shaded: how.shaded && self.shades, ..how };
        let key = (name.to_string(), w, h, how);
        if self.kept.len() > 200 {
            self.kept.clear();
        }
        let found = self.kept.entry(key).or_insert_with(|| read().and_then(|data| picture(&data, w, h, how)));
        let Some(found) = found.clone() else { return false };
        if how.shaded {
            let (right, bottom) = (self.picture.w as i32, self.picture.h as i32);
            let old = self.shaded.unwrap_or(Rect::new(right, bottom, 0, 0));
            let (x1, y1) = (x + found.dots.w as i32, y + found.dots.h as i32);
            let area = Rect::new(
                old.x0.min(x).max(0),
                old.y0.min(y).max(0),
                old.x1.max(x1).min(right),
                old.y1.max(y1).min(bottom),
            );
            self.shaded = Some(area).filter(|area| area.width() > 0 && area.height() > 0);
        }
        for (row, line) in found.dots.px.chunks_exact(found.dots.w.max(1)).enumerate() {
            let ty = y + row as i32;
            if ty < 0 || ty >= self.picture.h as i32 {
                continue;
            }
            for (col, value) in line.iter().enumerate() {
                let tx = x + col as i32;
                if tx >= 0 && tx < self.picture.w as i32 && found.there[row * found.dots.w + col] {
                    self.picture.px[ty as usize * self.picture.w + tx as usize] = *value;
                }
            }
        }
        true
    }

    /// Pixels that the application computes or has stored: one bit each, the
    /// left one first, every row begins with a new byte, 1 is black. White
    /// ones leave what was there if `clear` is set.
    pub fn bitmap(&mut self, bits: &[u8], (x, y): (i32, i32), (w, h): (i32, i32), scale: i32, clear: bool) {
        let (w, h, scale) = (w.clamp(0, 2000) as usize, h.clamp(0, 2000) as usize, scale.clamp(1, 200));
        let row_bytes = w.div_ceil(8);
        for (row, line) in bits.chunks_exact(row_bytes.max(1)).take(h).enumerate() {
            for col in 0..w {
                let black = line[col / 8] >> (7 - col % 8) & 1 == 1;
                if black || !clear {
                    let (left, top) = (x + col as i32 * scale, y + row as i32 * scale);
                    let area = Rect::new(left, top, left + scale, top + scale);
                    self.picture.fill_rect(area, if black { BLACK } else { WHITE });
                }
            }
        }
    }
}

/// The size of a picture without reading all of it.
pub fn picture_size(data: &[u8]) -> Option<(u32, u32)> {
    let reader = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok()?;
    reader.into_dimensions().ok().filter(|(w, h)| *w <= 8000 && *h <= 8000)
}

fn picture(data: &[u8], w: i32, h: i32, how: As) -> Option<Arc<Picture>> {
    let (full_w, full_h) = picture_size(data)?;
    let whole = image::load_from_memory(data).ok()?;
    let part = |side: i32, full: u32| if side > 0 { side as u32 } else { full };
    // Only one side given: the other follows.
    let (w, h) = match (w, h) {
        (w, 0) if w > 0 => (w as u32, (full_h * w as u32 / full_w.max(1)).max(1)),
        (0, h) if h > 0 => ((full_w * h as u32 / full_h.max(1)).max(1), h as u32),
        _ => (part(w, full_w), part(h, full_h)),
    };
    let sized = if (w, h) == (full_w, full_h) { whole } else { whole.resize_exact(w, h, FilterType::Triangle) };
    let there = sized.to_rgba8().pixels().map(|p| p.0[3] >= 128).collect();
    let mut px = sized.to_luma8().into_raw();
    if how.inverted {
        px.iter_mut().for_each(|p| *p = 255 - *p);
    }
    let mut dots = Gray { w: w as usize, h: h as usize, px };
    // One that is black and white already stays as it is.
    if how.shaded {
        // All of them can be shown.
    } else if dots.px.iter().any(|p| (40..215).contains(p)) {
        dots.dither(Rect::new(0, 0, w as i32, h as i32));
    } else {
        dots.threshold(None);
    }
    Some(Arc::new(Picture { dots, there }))
}

/// Read the `d` of an SVG path. `None` if it is not one.
fn outline(text: &str, place: impl Fn(f32, f32) -> (f32, f32)) -> Option<Path> {
    let mut path = Path::default();
    let mut rest = Numbers(text.as_bytes());
    let (mut x, mut y, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    // The last control point, for the commands that continue a curve.
    let mut last: Option<(char, f32, f32)> = None;
    let mut command = ' ';
    while let Some(next) = rest.command(command) {
        command = next;
        let relative = next.is_ascii_lowercase();
        let (ox, oy) = if relative { (x, y) } else { (0.0, 0.0) };
        let kind = next.to_ascii_uppercase();
        let mut n = || rest.number();
        let mut control = None;
        match kind {
            'M' => {
                (x, y) = (ox + n()?, oy + n()?);
                (sx, sy) = (x, y);
                let (px, py) = place(x, y);
                path.move_to(px, py);
                // More points after the first are lines.
                command = if relative { 'l' } else { 'L' };
            }
            'L' | 'H' | 'V' => {
                (x, y) = match kind {
                    'H' => (ox + n()?, y),
                    'V' => (x, oy + n()?),
                    _ => (ox + n()?, oy + n()?),
                };
                let (px, py) = place(x, y);
                path.line_to(px, py);
            }
            'C' | 'S' => {
                let (ax, ay) = match (kind, last) {
                    ('C', _) => (ox + n()?, oy + n()?),
                    (_, Some(('C', cx, cy))) => (2.0 * x - cx, 2.0 * y - cy),
                    _ => (x, y),
                };
                let (bx, by) = (ox + n()?, oy + n()?);
                (x, y) = (ox + n()?, oy + n()?);
                control = Some(('C', bx, by));
                let ((ax, ay), (bx, by), (px, py)) = (place(ax, ay), place(bx, by), place(x, y));
                path.curve_to(ax, ay, bx, by, px, py);
            }
            'Q' | 'T' => {
                let (cx, cy) = match (kind, last) {
                    ('Q', _) => (ox + n()?, oy + n()?),
                    (_, Some(('Q', cx, cy))) => (2.0 * x - cx, 2.0 * y - cy),
                    _ => (x, y),
                };
                (x, y) = (ox + n()?, oy + n()?);
                control = Some(('Q', cx, cy));
                let ((cx, cy), (px, py)) = (place(cx, cy), place(x, y));
                path.quad_to(cx, cy, px, py);
            }
            'A' => {
                let (rx, ry, turned) = (n()?, n()?, n()?);
                let (large, sweep) = (rest.flag()?, rest.flag()?);
                let to = (ox + rest.number()?, oy + rest.number()?);
                for (a, b, p) in arc((x, y), to, (rx, ry), turned, large, sweep) {
                    let (a, b, p) = (place(a.0, a.1), place(b.0, b.1), place(p.0, p.1));
                    path.curve_to(a.0, a.1, b.0, b.1, p.0, p.1);
                }
                (x, y) = to;
            }
            'Z' => {
                (x, y) = (sx, sy);
                let (px, py) = place(x, y);
                path.line_to(px, py);
                command = 'M';
                if relative {
                    command = 'm';
                }
            }
            _ => return None,
        }
        last = control;
    }
    rest.0.is_empty().then_some(path)
}

/// An arc of an ellipse as curves: two control points and the end of each.
type Curve = ((f32, f32), (f32, f32), (f32, f32));
fn arc(from: (f32, f32), to: (f32, f32), (rx, ry): (f32, f32), turned: f32, large: bool, sweep: bool) -> Vec<Curve> {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || from == to {
        return vec![(from, to, to)];
    }
    let (sin, cos) = turned.to_radians().sin_cos();
    let (dx, dy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let (x, y) = (cos * dx + sin * dy, cos * dy - sin * dx);
    // Radii that are too small to reach the end grow.
    let need = (x / rx).powi(2) + (y / ry).powi(2);
    if need > 1.0 {
        (rx, ry) = (rx * need.sqrt(), ry * need.sqrt());
    }
    let (a, b) = ((rx * y).powi(2), (ry * x).powi(2));
    let far = (((rx * ry).powi(2) - a - b) / (a + b)).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (mx, my) = (far * rx * y / ry, -far * ry * x / rx);
    let centre = (cos * mx - sin * my + (from.0 + to.0) / 2.0, sin * mx + cos * my + (from.1 + to.1) / 2.0);
    let begin = ((y - my) / ry).atan2((x - mx) / rx);
    let mut round = ((-y - my) / ry).atan2((-x - mx) / rx) - begin;
    if sweep && round < 0.0 {
        round += TAU;
    } else if !sweep && round > 0.0 {
        round -= TAU;
    }
    let parts = (round.abs() / FRAC_PI_2).ceil().max(1.0);
    let step = round / parts;
    let reach = 4.0 / 3.0 * (step / 4.0).tan();
    let at = |x: f32, y: f32| (centre.0 + cos * x * rx - sin * y * ry, centre.1 + sin * x * rx + cos * y * ry);
    (0..parts as usize)
        .map(|i| {
            let (s0, c0) = (begin + step * i as f32).sin_cos();
            let (s1, c1) = (begin + step * (i + 1) as f32).sin_cos();
            (at(c0 - reach * s0, s0 + reach * c0), at(c1 + reach * s1, s1 - reach * c1), at(c1, s1))
        })
        .collect()
}

struct Numbers<'a>(&'a [u8]);

impl Numbers<'_> {
    fn skip(&mut self) {
        while let Some((b' ' | b',' | b'\n' | b'\t' | b'\r', rest)) = self.0.split_first() {
            self.0 = rest;
        }
    }

    /// The next command, or the present one again if numbers follow.
    fn command(&mut self, present: char) -> Option<char> {
        self.skip();
        let first = *self.0.first()?;
        if first.is_ascii_alphabetic() {
            self.0 = &self.0[1..];
            return Some(first as char);
        }
        // Nothing can follow the end of a shape but another one.
        (present != ' ').then_some(present)
    }

    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        matches!(first, b'0' | b'1').then_some(*first == b'1')
    }

    fn number(&mut self) -> Option<f32> {
        self.skip();
        let (mut end, mut point, mut power) = (0, false, false);
        for &c in self.0 {
            let sign_fits = end == 0 || matches!(self.0[end - 1], b'e' | b'E');
            match c {
                b'0'..=b'9' => {}
                b'-' | b'+' if sign_fits => {}
                b'.' if !point && !power => point = true,
                b'e' | b'E' if !power && end > 0 => power = true,
                _ => break,
            }
            end += 1;
        }
        let (number, rest) = self.0.split_at(end);
        self.0 = rest;
        std::str::from_utf8(number).ok()?.parse().ok().filter(|n: &f32| n.is_finite())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dark(s: &Surface, area: Rect) -> usize {
        (area.y0..area.y1)
            .flat_map(|y| (area.x0..area.x1).map(move |x| (x, y)))
            .filter(|(x, y)| s.picture.px[*y as usize * s.picture.w + *x as usize] < 128)
            .count()
    }

    fn surface() -> Surface {
        let mut s = Surface::default();
        s.begin(100, 100, true);
        s
    }

    #[test]
    fn a_shade_is_a_pattern_of_dots() {
        for (shade, wanted) in [(0.0, 100), (0.25, 75), (0.5, 50), (0.75, 25), (1.0, 0)] {
            let mut s = surface();
            s.rect(0, 0, 80, 80, 0, 0, shade);
            let share = dark(&s, Rect::new(0, 0, 80, 80)) * 100 / 6400;
            assert!((wanted - 2..=wanted + 2).contains(&(share as i32)), "{shade}: {share}");
            assert!(s.finish().0.px.iter().all(|p| matches!(p, 0 | 255)));
        }
    }

    #[test]
    fn shapes_are_where_they_belong() {
        let mut s = surface();
        s.rect(10, 10, 20, 20, 0, 2, 0.0);
        assert_eq!((dark(&s, Rect::new(10, 10, 30, 30)), dark(&s, Rect::new(12, 12, 28, 28))), (144, 0));
        s.begin(100, 100, true);
        s.line(&[(10.0, 50.0), (90.0, 50.0)], 4.0, 0.0);
        assert_eq!((dark(&s, Rect::new(0, 0, 100, 100)), dark(&s, Rect::new(10, 48, 90, 52))), (320, 320));
        // Nothing outside is an error.
        s.rect(-50, -50, 500, 500, 9, 0, 0.5);
        s.circle(500.0, -20.0, 60.0, 3.0, 0.0);
        s.bitmap(&[0xff; 40], (-3, 95), (8, 8), 5, false);
    }

    #[test]
    fn paths_are_read_like_in_a_browser() {
        // A square, once with lines and once relative, joined and without spaces.
        for d in ["M10 10 L50 10 L50 50 L10 50 Z", "m10,10h40v40h-40z", "M10 10H50V50H10Z", "M10,10 50,10 50,50 10,50z"]
        {
            let mut s = surface();
            assert!(s.shape(d, (0.0, 0.0), 1.0, 0.0), "{d}");
            assert_eq!((dark(&s, Rect::new(10, 10, 50, 50)), dark(&s, Rect::new(0, 0, 100, 100))), (1600, 1600), "{d}");
        }
        // A circle of two arcs, and moved and larger.
        let mut s = surface();
        assert!(s.shape("M-10 0A10 10 0 0 1 10 0A10 10 0 0 1-10 0", (50.0, 50.0), 2.0, 0.0));
        let round = dark(&s, Rect::new(30, 30, 70, 70)) as f32;
        assert!((round - 1256.6).abs() < 30.0, "{round}");
        for bad in ["M10", "X 1 2", "10 10", "M 1 1 L a b"] {
            assert!(!surface().shape(bad, (0.0, 0.0), 1.0, 0.0), "{bad}");
        }
    }

    #[test]
    fn pictures_become_dots_and_keep_what_is_clear() {
        let mut png = Vec::new();
        let grey = image::RgbaImage::from_fn(40, 20, |x, _| {
            image::Rgba(if x < 20 { [128, 128, 128, 255] } else { [0, 0, 0, 0] })
        });
        grey.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        assert_eq!(picture_size(&png), Some((40, 20)));
        let mut s = surface();
        s.rect(0, 0, 100, 100, 0, 0, 0.0);
        let plain = As::default();
        assert!(s.image("a.png", (0, 0), (80, 0), plain, || Some(png.clone())));
        let half = dark(&s, Rect::new(0, 0, 40, 40));
        assert!((400..1200).contains(&half), "{half}");
        assert_eq!(dark(&s, Rect::new(42, 0, 80, 40)), 38 * 40, "nothing is drawn where it is clear");
        assert!(!s.image("b.png", (0, 0), (0, 0), plain, || None));
        // It is read only once.
        assert!(s.image("a.png", (0, 0), (80, 0), plain, || unreachable!()));
        // The large panel can show it as it is, but only that part takes long.
        let shaded = As { shaded: true, ..plain };
        s.begin(100, 100, true);
        assert!(s.image("a.png", (90, 50), (40, 0), shaded, || Some(png.clone())));
        let (picture, area) = s.finish();
        assert_eq!((area, picture.px[55 * 100 + 95]), (Some(Rect::new(90, 50, 100, 70)), 128));
        s.begin(100, 100, false);
        assert!(s.image("a.png", (90, 50), (40, 0), shaded, || Some(png)));
        assert_eq!(s.finish().1, None);
    }

    #[test]
    fn pixels_are_drawn_as_large_as_wanted() {
        let mut s = surface();
        s.bitmap(&[0b1000_0001, 0b0100_0000], (10, 10), (8, 2), 4, false);
        assert_eq!(dark(&s, Rect::new(0, 0, 100, 100)), 3 * 16);
        assert_eq!(dark(&s, Rect::new(38, 10, 42, 14)), 16);
    }
}
