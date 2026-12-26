use crate::font::{Glyph, Layout, Size};
use crate::label::Scale;
use core::ops::Range;

/// A horizontal line of pixels with the same opacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// The first pixel from the left.
    pub x: i32,
    /// The row.
    pub y: i32,
    /// Number of pixels, never 0.
    pub len: u32,
    /// From 1, almost transparent, to 255, opaque.
    pub alpha: u8,
}

impl Span {
    /// Cuts the span to a `width` x `height` screen and gives the row and the columns to fill, or
    /// `None` if nothing is left.
    #[must_use]
    pub fn clip(&self, width: u32, height: u32) -> Option<(usize, Range<usize>)> {
        let row = u32::try_from(self.y).ok().filter(|y| *y < height)?;
        let start = self.x.max(0).unsigned_abs();
        let end = u32::try_from(self.x.saturating_add_unsigned(self.len)).ok()?;
        let end = end.min(width);
        (start < end).then_some((row as usize, start as usize..end as usize))
    }
}

/// A bitmap and the pen it is drawn at.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlacedGlyph<'a> {
    glyph: Glyph,
    bitmap: &'a [u8],
    /// Screen pixels per bitmap pixel, with 16 fractional bits.
    ratio: u32,
    x: i32,
    y: i32,
}

/// `ratio` of a baked size.
const EXACT: u32 = 1 << 16;

impl PlacedGlyph<'_> {
    pub(crate) fn is_empty(&self) -> bool {
        self.glyph.width == 0 || self.glyph.height == 0 || self.ratio == 0
    }

    /// Left and top edge from the pen, with 16 fractional bits.
    fn corner(&self) -> (i32, i32) {
        let ratio = i64::from(self.ratio);
        (
            (i64::from(self.glyph.left) * ratio) as i32,
            (-i64::from(self.glyph.top) * ratio) as i32,
        )
    }

    /// Left, top, right and bottom edge on the screen.
    pub(crate) fn edges(&self) -> [i32; 4] {
        let (left, top) = self.corner();
        let end = |start: i32, len: u16| {
            ((i64::from(start) + i64::from(len) * i64::from(self.ratio) + 0xffff) >> 16) as i32
        };
        [
            self.x + (left >> 16),
            self.y + (top >> 16),
            self.x + end(left, self.glyph.width),
            self.y + end(top, self.glyph.height),
        ]
    }
}

/// The glyphs of a label, one after the other.
#[derive(Debug, Clone)]
pub(crate) struct Placed<'a> {
    pub(crate) layout: Layout<'a>,
    pub(crate) scale: Scale,
    pub(crate) size: &'a Size,
    pub(crate) ratio: u32,
    pub(crate) x: i32,
    pub(crate) y: i32,
}

impl<'a> Iterator for Placed<'a> {
    type Item = PlacedGlyph<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let (index, pen) = self.layout.next()?;
        let glyph = *self.size.glyphs.get(index)?;
        Some(PlacedGlyph {
            glyph,
            bitmap: self.size.bitmaps.get(glyph.start as usize..)?,
            ratio: self.ratio,
            x: self.x + self.scale.px(pen),
            y: self.y,
        })
    }
}

/// Iterator over the lines of pixels of a label, made by [`Label::spans`](crate::Label::spans).
#[derive(Debug, Clone)]
pub struct Spans<'a> {
    glyphs: Placed<'a>,
    exact: Exact<'a>,
    scaled: Scaled<'a>,
}

impl<'a> Spans<'a> {
    pub(crate) fn new(glyphs: Placed<'a>) -> Self {
        Self {
            glyphs,
            exact: Exact::default(),
            scaled: Scaled::default(),
        }
    }

    fn start(&mut self, glyph: &PlacedGlyph<'a>) {
        if glyph.is_empty() {
            return;
        }
        if glyph.ratio == EXACT {
            self.exact = Exact::new(glyph);
        } else {
            self.scaled.start(glyph);
        }
    }
}

impl Iterator for Spans<'_> {
    type Item = Span;

    #[inline]
    fn next(&mut self) -> Option<Span> {
        loop {
            if let Some(span) = self.exact.next().or_else(|| self.scaled.next()) {
                return Some(span);
            }
            let glyph = self.glyphs.next()?;
            self.start(&glyph);
        }
    }

    /// The same as calling `next` until the end, but faster: `for_each` uses it.
    #[inline]
    fn fold<B, F: FnMut(B, Span) -> B>(mut self, init: B, mut f: F) -> B {
        let mut result = init;
        loop {
            let mut exact = self.exact;
            while let Some(span) = exact.next() {
                result = f(result, span);
            }
            self.exact.rows = 0;
            while let Some(span) = self.scaled.next() {
                result = f(result, span);
            }
            let Some(glyph) = self.glyphs.next() else {
                return result;
            };
            self.start(&glyph);
        }
    }
}

/// Reads the runs of a bitmap.
#[derive(Debug, Clone, Copy, Default)]
struct Runs<'a> {
    data: &'a [u8],
    left: u32,
    /// Opacity from 0 to 15.
    level: u8,
}

impl Runs<'_> {
    /// Takes at most `max` pixels of the current run.
    #[inline(always)]
    fn take(&mut self, max: u32) -> (u32, u8) {
        if self.left == 0 {
            let mut byte = || {
                let (first, rest) = self.data.split_first()?;
                self.data = rest;
                Some(*first)
            };
            // Bad data ends in transparent pixels instead of a panic.
            let run = byte().unwrap_or(0);
            self.level = run & 15;
            self.left = match run >> 4 {
                0 => byte().map_or(max, u32::from).max(1),
                len => len.into(),
            };
        }
        let len = self.left.min(max);
        self.left -= len;
        (len, self.level)
    }
}

/// A bitmap drawn as it is.
#[derive(Debug, Clone, Copy, Default)]
struct Exact<'a> {
    runs: Runs<'a>,
    left: i32,
    y: i32,
    width: u32,
    column: u32,
    rows: u16,
}

impl<'a> Exact<'a> {
    fn new(placed: &PlacedGlyph<'a>) -> Self {
        Self {
            runs: Runs {
                data: placed.bitmap,
                ..Runs::default()
            },
            left: placed.x + i32::from(placed.glyph.left),
            y: placed.y - i32::from(placed.glyph.top),
            width: placed.glyph.width.into(),
            column: 0,
            rows: placed.glyph.height,
        }
    }

    #[inline(always)]
    fn next(&mut self) -> Option<Span> {
        while self.rows != 0 {
            let (len, level) = self.runs.take(self.width - self.column);
            let span = Span {
                x: self.left + self.column as i32,
                y: self.y,
                len,
                alpha: level * 17,
            };
            self.column += len;
            if self.column == self.width {
                self.column = 0;
                self.y += 1;
                self.rows -= 1;
            }
            if level != 0 {
                return Some(span);
            }
        }
        None
    }
}

/// Columns resampled at a time. Wider glyphs are drawn in more than one strip.
const STRIP: usize = 256;

/// A bitmap drawn at another size: each screen pixel is the average of the area it covers.
///
/// Positions have 16 fractional bits and start at the whole pixel left of and above the glyph.
#[derive(Debug, Clone)]
struct Scaled<'a> {
    bitmap: &'a [u8],
    /// The runs from bitmap row `source_row` on.
    runs: Runs<'a>,
    source_row: u32,
    source_width: u32,
    source_height: u32,
    ratio: u32,
    /// Fraction of a pixel before the first column and row.
    start: (u32, u32),
    /// Screen position of the whole pixel above.
    origin: (i32, i32),
    /// Screen pixels to draw.
    width: u32,
    height: u32,
    row: u32,
    /// First column of the strip.
    strip: u32,
    column: usize,
    columns: usize,
    /// Coverage of the current row, 61440 (15 * 2^12) is opaque.
    coverage: [u16; STRIP],
}

impl Default for Scaled<'_> {
    fn default() -> Self {
        Self {
            bitmap: &[],
            runs: Runs::default(),
            source_row: 0,
            source_width: 0,
            source_height: 0,
            ratio: 0,
            start: (0, 0),
            origin: (0, 0),
            width: 0,
            height: 0,
            row: 0,
            strip: 0,
            column: 0,
            columns: 0,
            coverage: [0; STRIP],
        }
    }
}

impl<'a> Scaled<'a> {
    fn start(&mut self, placed: &PlacedGlyph<'a>) {
        let (left, top) = placed.corner();
        let [x0, y0, x1, y1] = placed.edges();
        self.bitmap = placed.bitmap;
        self.source_width = placed.glyph.width.into();
        self.source_height = placed.glyph.height.into();
        self.ratio = placed.ratio;
        self.start = ((left & 0xffff) as u32, (top & 0xffff) as u32);
        self.origin = (x0, y0);
        self.width = (x1 - x0).unsigned_abs();
        self.height = (y1 - y0).unsigned_abs();
        self.start_strip(0);
    }

    fn start_strip(&mut self, strip: u32) {
        self.strip = strip;
        self.runs = Runs {
            data: self.bitmap,
            ..Runs::default()
        };
        self.source_row = 0;
        self.row = 0;
        self.column = 0;
        self.columns = 0;
    }

    #[inline(always)]
    fn next(&mut self) -> Option<Span> {
        loop {
            let row = &self.coverage[..self.columns];
            while let Some(&coverage) = row.get(self.column) {
                let start = self.column;
                self.column += 1;
                while row.get(self.column) == Some(&coverage) {
                    self.column += 1;
                }
                let alpha = ((u32::from(coverage) * 17 + 2048) >> 12).min(255) as u8;
                if alpha != 0 {
                    return Some(Span {
                        x: self.origin.0 + self.strip as i32 + start as i32,
                        y: self.origin.1 + self.row as i32 - 1,
                        len: (self.column - start) as u32,
                        alpha,
                    });
                }
            }
            if self.row == self.height {
                let next = self.strip + STRIP as u32;
                if next >= self.width {
                    self.height = 0;
                    self.row = 0;
                    self.width = 0;
                    self.columns = 0;
                    return None;
                }
                self.start_strip(next);
            }
            self.average_row();
        }
    }

    /// Averages the bitmap rows under the next screen row.
    fn average_row(&mut self) {
        self.columns = STRIP.min((self.width - self.strip) as usize);
        self.column = 0;
        self.coverage[..self.columns].fill(0);
        let (top, bottom) = (self.row << 16, (self.row + 1) << 16);
        self.row += 1;
        while self.source_row < self.source_height {
            let start = self.start.1 + self.source_row * self.ratio;
            let end = start + self.ratio;
            if start >= bottom {
                break;
            }
            // Rounding the edges, not the lengths, keeps the total of a pixel at exactly 256.
            let weight = (end.min(bottom) >> 8) - (start.max(top) >> 8);
            let mut runs = self.runs;
            self.add_row(&mut runs, weight);
            if end > bottom {
                break; // The next screen row needs this one too.
            }
            self.runs = runs;
            self.source_row += 1;
        }
    }

    /// Adds one bitmap row to `coverage`. `weight` is its share of the screen row, out of 256.
    #[inline(always)]
    fn add_row(&mut self, runs: &mut Runs<'_>, weight: u32) {
        let coverage = &mut self.coverage[..self.columns];
        let (width, ratio) = (self.source_width, self.ratio);
        let (strip, strip_end) = (self.strip << 8, (self.columns as u32) << 8);
        let mut column = 0;
        // Edges in 1/256 of a pixel.
        let mut end = self.start.0 >> 8;
        while column < width {
            let (len, level) = runs.take(width - column);
            column += len;
            let start = end.max(strip) - strip;
            end = (self.start.0 + column * ratio) >> 8;
            let stop = end.saturating_sub(strip).min(strip_end);
            let amount = u32::from(level) * weight;
            if amount == 0 || start >= stop {
                continue;
            }
            let (first, last) = ((start >> 8) as usize, (stop >> 8) as usize);
            let mut add = |column: usize, share: u32| {
                if let Some(c) = coverage.get_mut(column) {
                    *c += ((amount * share) >> 4) as u16;
                }
            };
            if first == last {
                add(first, stop - start);
            } else {
                add(first, 256 - (start & 255));
                add(last, stop & 255);
                for c in &mut coverage[first + 1..last] {
                    *c += (amount << 4) as u16;
                }
            }
        }
    }
}
