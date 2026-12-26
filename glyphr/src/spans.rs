use crate::font::{Glyph, Layout, Size};
use crate::label::{Bounds, Scale};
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

/// Draws the pixels of [`Label::spans`](crate::Label::spans) in a zeroed mask that covers `bounds`.
/// Where letters share a pixel, the more opaque one wins.
pub(crate) fn draw(glyphs: Placed<'_>, bounds: &Bounds, alpha: &mut [u8]) {
    let width = bounds.width as usize;
    // From (x, y) to the end of the row.
    let line = |x: i32, y: i32| {
        let start = (y - bounds.y) as usize * width;
        start + (x - bounds.x) as usize..start + width
    };
    let mut scaled = Scaled::default();
    for glyph in glyphs.filter(|glyph| !glyph.is_empty()) {
        if glyph.ratio == EXACT {
            let mut rows = Exact::new(&glyph);
            while rows.start_row() {
                let line = alpha.get_mut(line(rows.x, rows.y)).unwrap_or_default();
                let mut line = line.get_mut(..rows.width as usize).unwrap_or_default();
                while !line.is_empty() {
                    let (len, level) = rows.runs.next();
                    let (run, rest) = line.split_at_mut(line.len().min(len as usize));
                    line = rest;
                    if level != 0 {
                        for alpha in run {
                            *alpha = (*alpha).max(level * 17);
                        }
                    }
                }
                rows.end_row();
            }
        } else {
            scaled.start(&glyph);
            while scaled.next_row() {
                let line = line(scaled.x + scaled.strip as i32, scaled.y - 1);
                let line = alpha.get_mut(line).unwrap_or_default();
                let mut coverage = 0;
                for (alpha, step) in line.iter_mut().zip(&mut scaled.steps[..scaled.columns]) {
                    coverage = add_step(coverage, step);
                    *alpha = (*alpha).max(opacity(coverage));
                }
            }
        }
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
            self.exact = exact;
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
struct Runs<'a>(&'a [u8]);

impl Runs<'_> {
    /// Bad data ends in zeros instead of a panic.
    #[inline(always)]
    fn byte(&mut self) -> u8 {
        let Some((first, rest)) = self.0.split_first() else {
            return 0;
        };
        self.0 = rest;
        *first
    }

    /// Length, at least 1, and opacity from 0 to 15.
    #[inline(always)]
    fn next(&mut self) -> (u32, u8) {
        let run = self.byte();
        let len = match run >> 4 {
            0 => self.byte().max(1),
            len => len,
        };
        (len.into(), run & 15)
    }
}

/// A bitmap drawn as it is.
#[derive(Debug, Clone, Copy, Default)]
struct Exact<'a> {
    /// The rest of the current row.
    runs: Runs<'a>,
    /// The whole current row.
    row: Runs<'a>,
    /// How many more times the row is there.
    repeats: u8,
    x: i32,
    y: i32,
    width: u32,
    column: u32,
    /// Rows left.
    rows: u16,
}

impl<'a> Exact<'a> {
    fn new(placed: &PlacedGlyph<'a>) -> Self {
        Self {
            runs: Runs(placed.bitmap),
            x: placed.x + i32::from(placed.glyph.left),
            y: placed.y - i32::from(placed.glyph.top),
            width: placed.glyph.width.into(),
            rows: placed.glyph.height,
            ..Self::default()
        }
    }

    /// Gets `runs` ready for a row, if there is one left.
    #[inline(always)]
    fn start_row(&mut self) -> bool {
        if self.rows == 0 {
            return false;
        }
        if self.repeats == 0 {
            self.repeats = self.runs.byte().max(1);
            self.row = self.runs;
        } else {
            self.runs = self.row;
        }
        true
    }

    #[inline(always)]
    fn end_row(&mut self) {
        self.repeats -= 1;
        self.rows -= 1;
        self.y += 1;
    }

    #[inline(always)]
    fn next(&mut self) -> Option<Span> {
        loop {
            if self.column == 0 && !self.start_row() {
                return None;
            }
            let (len, level) = self.runs.next();
            let len = len.min(self.width - self.column);
            let span = Span {
                x: self.x + self.column as i32,
                y: self.y,
                len,
                alpha: level * 17,
            };
            self.column += len;
            if self.column == self.width {
                self.column = 0;
                self.end_row();
            }
            if level != 0 {
                return Some(span);
            }
        }
    }
}

/// Columns resampled at a time. Wider glyphs are drawn in more than one strip.
const STRIP: usize = 128;

/// Coverage of a pixel in the low half, and of the one below it in the high half. In each, 61440
/// (15 * 64 * 64) is opaque.
type Coverage = u32;

#[inline(always)]
fn opacity(coverage: Coverage) -> u8 {
    (((coverage & 0xffff) * 17 + 2048) >> 12) as u8
}

/// Goes to the next column, and leaves in `step` what the row below needs.
#[inline(always)]
fn add_step(coverage: Coverage, step: &mut Coverage) -> Coverage {
    let next = coverage.wrapping_add(*step);
    *step = (next >> 16).wrapping_sub(coverage >> 16);
    next
}

/// A bitmap drawn at another size: each screen pixel is the average of the area it covers.
///
/// Positions have 16 fractional bits and start at the whole pixel left of and above the glyph.
#[derive(Debug, Clone)]
struct Scaled<'a> {
    bitmap: &'a [u8],
    /// The runs of bitmap row `source_row`.
    runs: Runs<'a>,
    source_row: u32,
    /// How many times it is there, 0 when not yet read.
    repeats: u32,
    source_width: u32,
    source_height: u32,
    ratio: u32,
    /// Fraction of a pixel before the first column and row, and half of 1/64.
    start: (u32, u32),
    /// Screen position of the first column and of the row after the current one.
    x: i32,
    y: i32,
    /// Screen pixels to draw.
    width: u32,
    height: u32,
    /// Rows started.
    row: u32,
    /// First column of the strip.
    strip: u32,
    column: usize,
    columns: usize,
    /// Coverage of the column before `column`.
    coverage: Coverage,
    /// Changes of the coverage from one column to the next. They wrap around, their sums do not.
    /// The last one is for edges at the end of the row, nothing reads it.
    steps: [Coverage; STRIP + 1],
}

impl Default for Scaled<'_> {
    fn default() -> Self {
        Self {
            bitmap: &[],
            runs: Runs::default(),
            source_row: 0,
            repeats: 0,
            source_width: 0,
            source_height: 0,
            ratio: 0,
            start: (0, 0),
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            row: 0,
            strip: 0,
            column: 0,
            columns: 0,
            coverage: 0,
            steps: [0; STRIP + 1],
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
        // Edges are cut to 1/64 of a pixel later: half of that more, and it is the closest one.
        let start = |edge: i32| (edge & 0xffff) as u32 + (1 << 9);
        self.start = (start(left), start(top));
        self.x = x0;
        self.y = y0;
        self.width = (x1 - x0).unsigned_abs();
        self.height = (y1 - y0).unsigned_abs();
        self.start_strip(0);
    }

    fn start_strip(&mut self, strip: u32) {
        self.y -= self.row as i32;
        self.strip = strip;
        self.runs = Runs(self.bitmap);
        self.source_row = 0;
        self.repeats = 0;
        self.row = 0;
        self.column = 0;
        self.columns = 0;
        self.steps = [0; STRIP + 1];
    }

    #[inline(always)]
    fn next(&mut self) -> Option<Span> {
        loop {
            let steps = &mut self.steps[..self.columns];
            let (mut start, mut end) = (self.column, self.column);
            let mut coverage = self.coverage;
            let mut alpha = 0;
            while let Some(step) = steps.get_mut(end) {
                if *step != 0 {
                    let next = opacity(coverage.wrapping_add(*step));
                    if next != alpha {
                        if alpha != 0 {
                            break;
                        }
                        start = end;
                        alpha = next;
                    }
                    coverage = add_step(coverage, step);
                }
                end += 1;
            }
            self.column = end;
            self.coverage = coverage;
            if alpha != 0 {
                return Some(Span {
                    x: self.x + self.strip as i32 + start as i32,
                    y: self.y - 1,
                    len: (end - start) as u32,
                    alpha,
                });
            }
            if !self.next_row() {
                return None;
            }
        }
    }

    /// Averages the bitmap rows under the next screen row, if there is one left.
    fn next_row(&mut self) -> bool {
        if self.row == self.height {
            let next = self.strip + STRIP as u32;
            if next >= self.width {
                self.height = 0;
                self.row = 0;
                self.width = 0;
                self.columns = 0;
                return false;
            }
            self.start_strip(next);
        }
        self.columns = STRIP.min((self.width - self.strip) as usize);
        self.column = 0;
        self.coverage = 0;
        let (top, bottom) = (self.row << 16, (self.row + 1) << 16);
        self.row += 1;
        self.y += 1;
        while self.source_row < self.source_height {
            if self.repeats == 0 {
                self.repeats = self.runs.byte().max(1).into();
            }
            let start = self.start.1 + self.source_row * self.ratio;
            let end = start + self.repeats * self.ratio;
            if start >= bottom {
                break;
            }
            // Rounding the edges, not the lengths, keeps the total of a pixel at exactly 64.
            let weight = (end.min(bottom) >> 10) - (start.max(top) >> 10);
            // What reaches into the screen row below is added there now, unless it goes on after it.
            let last = end <= bottom + (1 << 16);
            let below = if last {
                (end >> 10).saturating_sub(bottom >> 10)
            } else {
                0
            };
            let runs = self.add_row(weight | below << 16);
            if !last {
                break;
            }
            self.runs = runs;
            self.source_row += self.repeats;
            self.repeats = 0;
        }
        true
    }

    /// Adds the current bitmap row to the current screen row and to the one below, `weights` has the
    /// share of each out of 64. Returns what comes after the bitmap row.
    #[inline(always)]
    fn add_row(&mut self, weights: Coverage) -> Runs<'a> {
        let (mut runs, ratio) = (self.runs, self.ratio);
        // From the start of the strip.
        let mut edge = self.start.0.wrapping_sub(self.strip << 16) as i32;
        let end = edge.wrapping_add_unsigned(self.source_width * ratio);
        let steps = &mut self.steps;
        let mut previous = 0;
        let mut add = |edge: i32, level: u8| {
            let step = u32::from(level)
                .wrapping_sub(previous)
                .wrapping_mul(weights);
            previous = level.into();
            // In 1/64 of a pixel.
            let edge = edge.max(0).unsigned_abs() >> 10;
            let first = (edge >> 6) as usize;
            // The pixel with the edge gets a part of the step, the next one the rest.
            if let Some([pixel, next]) = steps.get_mut(first..first + 2) {
                let rest = step.wrapping_mul(edge & 63);
                *pixel = pixel.wrapping_add((step << 6).wrapping_sub(rest));
                *next = next.wrapping_add(rest);
            }
        };
        while edge < end {
            let (len, level) = runs.next();
            add(edge, level);
            edge = edge.wrapping_add_unsigned(len * ratio);
        }
        add(end, 0);
        runs
    }
}
