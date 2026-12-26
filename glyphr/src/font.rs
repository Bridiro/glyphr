use crate::Label;

/// A font baked at compile time by [`font!`](crate::font!).
///
/// It holds ready-made bitmaps for the sizes and characters you listed, plus the letter widths and
/// kerning of the original font.
#[derive(Debug)]
pub struct Font(pub(crate) Data);

impl Font {
    /// Starts a label. Until told otherwise it uses the smallest baked size, at (0, 0).
    ///
    /// Characters that were not baked are skipped.
    pub const fn text<'a>(&'a self, text: &'a str) -> Label<'a> {
        Label::new(&self.0, text)
    }
}

/// Wraps generated data in a [`Font`].
#[must_use]
pub const fn font(data: Data) -> Font {
    Font(data)
}

/// Everything `font!` generates. Lengths are in font units, y grows upwards.
#[derive(Debug)]
pub struct Data {
    pub units_per_em: u16,
    pub ascent: i16,
    pub descent: i16,
    pub line_gap: i16,
    pub cap_height: i16,
    /// Sorted. The position of a character here is its index in every other table.
    pub chars: &'static [char],
    pub advances: &'static [u16],
    /// The pairs starting with character `i` are `kerning[kerning_rows[i]..kerning_rows[i + 1]]`.
    /// Empty when the font has no kerning.
    pub kerning_rows: &'static [u32],
    /// Index of the second character, sorted within a row, and the correction.
    pub kerning: &'static [(u16, i16)],
    /// Smallest first, never empty.
    pub sizes: &'static [Size],
}

/// The bitmaps of one baked size.
#[derive(Debug)]
pub struct Size {
    /// Em size in 1/64 of a pixel.
    pub em: u32,
    pub glyphs: &'static [Glyph],
    /// Run-length coded coverage. Each different row has a byte that says how many times it is
    /// there, and then its runs: the high nibble is the length of the run, the low one its opacity.
    /// A length of 0 means the length is in the next byte.
    pub bitmaps: &'static [u8],
}

/// Where a bitmap is and how it sits around the pen, in pixels.
#[derive(Debug, Clone, Copy)]
pub struct Glyph {
    pub start: u32,
    pub width: u16,
    pub height: u16,
    /// From the pen to the left edge.
    pub left: i16,
    /// From the baseline up to the top edge.
    pub top: i16,
}

/// Biggest size in pixels. In 1/64 of a pixel it fits in 16 bits, which keeps the arithmetic in 32.
pub(crate) const MAX_SIZE: u16 = 1023;

impl Data {
    /// Em size, in 1/64 of a pixel, at which ascent + descent measure `px` pixels.
    ///
    /// `font!` has the same formula, so a size baked as `px(40)` is an exact match for `.px(40)`.
    pub(crate) fn em_for_height(&self, px: u16) -> u32 {
        let line = i32::from(self.ascent) - i32::from(self.descent);
        let line = line.max(1).unsigned_abs();
        (u32::from(px.min(MAX_SIZE)) * 64 * u32::from(self.units_per_em) + line / 2) / line
    }

    fn kerning(&self, left: usize, right: usize) -> i32 {
        let row = |i: usize| self.kerning_rows.get(i).map(|start| *start as usize);
        let (Some(start), Some(end)) = (row(left), row(left + 1)) else {
            return 0;
        };
        let pairs = self.kerning.get(start..end).unwrap_or_default();
        match pairs.binary_search_by_key(&right, |pair| usize::from(pair.0)) {
            Ok(i) => i32::from(pairs[i].1),
            Err(_) => 0,
        }
    }
}

/// Walks a text, giving each character's index and pen position in font units.
#[derive(Debug, Clone)]
pub(crate) struct Layout<'a> {
    data: &'a Data,
    chars: core::str::Chars<'a>,
    previous: Option<usize>,
    /// The pen after the characters seen so far.
    pub(crate) pen: i32,
}

impl<'a> Layout<'a> {
    pub(crate) fn new(data: &'a Data, text: &'a str) -> Self {
        Self {
            data,
            chars: text.chars(),
            previous: None,
            pen: 0,
        }
    }
}

impl Iterator for Layout<'_> {
    type Item = (usize, i32);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let c = self.chars.next()?;
            let Ok(index) = self.data.chars.binary_search(&c) else {
                continue;
            };
            if let Some(previous) = self.previous.replace(index) {
                self.pen = self.pen.saturating_add(self.data.kerning(previous, index));
            }
            let pen = self.pen;
            let advance = self.data.advances.get(index).copied().unwrap_or_default();
            self.pen = pen.saturating_add(i32::from(advance));
            return Some((index, pen));
        }
    }
}
