use crate::font::{Data, Layout, MAX_SIZE, Size};
use crate::spans::{Placed, Spans, draw};
use core::fmt;

/// Which part of the text sits on the x coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AlignH {
    /// The start of the text.
    #[default]
    Left,
    /// The middle of the text.
    Center,
    /// The end of the text.
    Right,
}

/// Which part of the text sits on the y coordinate.
///
/// `Top` and `Middle` follow the capital letters, which are as tall as the digits in most fonts, so
/// text looks centred whether or not it has a "g" in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AlignV {
    /// The top of the capitals.
    Top,
    /// Halfway up the capitals.
    Middle,
    /// The line the letters stand on.
    #[default]
    Baseline,
    /// The bottom of letters like "g".
    Bottom,
}

/// Coordinates stop here, so that no arithmetic can overflow.
const MAX_COORDINATE: i32 = 1 << 24;
const MAX_EM: u32 = MAX_SIZE as u32 * 64;

/// A line of text with a size and a position, made by [`Font::text`](crate::Font::text).
///
/// It is a small `Copy` value that borrows the text and draws nothing by itself: read it with
/// [`spans`](Label::spans) or [`mask`](Label::mask).
#[derive(Debug, Clone, Copy)]
#[must_use = "a label draws nothing until you read its spans or its mask"]
pub struct Label<'a> {
    pub(crate) data: &'a Data,
    text: &'a str,
    /// 1/64 of a pixel.
    em: u32,
    x: i32,
    y: i32,
    horizontal: AlignH,
    vertical: AlignV,
}

impl<'a> Label<'a> {
    pub(crate) const fn new(data: &'a Data, text: &'a str) -> Self {
        Self {
            data,
            text,
            em: data.sizes[0].em,
            x: 0,
            y: 0,
            horizontal: AlignH::Left,
            vertical: AlignV::Baseline,
        }
    }

    /// Sets the em size in pixels: the "font size" of CSS, Figma and most programs.
    ///
    /// A baked size is copied as it is. Any other size is scaled down from the closest bigger one,
    /// which is slower and a little softer. Above the biggest baked size, text is enlarged. Sizes
    /// stop at 1023 pixels.
    pub fn em(mut self, size: u16) -> Self {
        self.em = u32::from(size.min(MAX_SIZE)) * 64;
        self
    }

    /// Sets the height of the line in pixels, from the top of the tallest letters to the bottom of
    /// letters like "g".
    ///
    /// The same number gives smaller text than [`em`](Label::em): most fonts have lines 1.2 to 1.5
    /// em tall. Sizes that were not baked are scaled in the same way.
    pub fn px(mut self, height: u16) -> Self {
        self.em = self.data.em_for_height(height).min(MAX_EM);
        self
    }

    /// Sets which part of the text sits on the point given to [`at`](Label::at).
    pub const fn align(mut self, horizontal: AlignH, vertical: AlignV) -> Self {
        self.horizontal = horizontal;
        self.vertical = vertical;
        self
    }

    /// Moves the label. y grows downwards.
    pub fn at(mut self, x: i32, y: i32) -> Self {
        self.x = x.clamp(-MAX_COORDINATE, MAX_COORDINATE);
        self.y = y.clamp(-MAX_COORDINATE, MAX_COORDINATE);
        self
    }

    /// Width in pixels, from the start of the first character to where the next one would go.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.scale().px(self.units()).unsigned_abs()
    }

    /// Distance in pixels between the baselines of two lines of text, as the font suggests it.
    #[must_use]
    pub fn line_height(&self) -> u32 {
        let d = self.data;
        let line = i32::from(d.ascent) - i32::from(d.descent) + i32::from(d.line_gap);
        self.scale().px(line).unsigned_abs()
    }

    /// The smallest rectangle that holds every pixel of the label.
    #[must_use]
    pub fn bounds(&self) -> Bounds {
        self.measure().1
    }

    /// The label as horizontal lines of pixels, computed one at a time: no buffer needed.
    ///
    /// Spans can lie outside your screen. [`Span::clip`](crate::Span::clip) cuts them to it.
    #[must_use]
    pub fn spans(&self) -> Spans<'a> {
        let units = match self.horizontal {
            AlignH::Left => 0,
            _ => self.units(),
        };
        Spans::new(self.placed(units))
    }

    /// The whole label as one opacity map with a byte per pixel, written at the start of `buffer`.
    ///
    /// This is what a 2D accelerator wants, such as the A8 format of ST's DMA2D: one transfer
    /// draws the label in any colour.
    ///
    /// # Errors
    ///
    /// [`BufferTooSmall`] if the [`bounds`](Label::bounds) have more pixels than `buffer` has
    /// bytes. Nothing is written in that case.
    pub fn mask<'b>(&self, buffer: &'b mut [u8]) -> Result<Mask<'b>, BufferTooSmall> {
        let (glyphs, bounds) = self.measure();
        let needed = (bounds.width as usize).saturating_mul(bounds.height as usize);
        let alpha = buffer.get_mut(..needed).ok_or(BufferTooSmall { needed })?;
        alpha.fill(0);
        draw(glyphs, &bounds, alpha);
        Ok(Mask {
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height,
            alpha,
        })
    }

    fn units(&self) -> i32 {
        let mut layout = Layout::new(self.data, self.text);
        layout.by_ref().for_each(drop);
        layout.pen
    }

    fn scale(&self) -> Scale {
        Scale((self.em << 16) / u32::from(self.data.units_per_em.max(1)))
    }

    /// The glyphs of a label that is `units` wide, at whole-pixel pens.
    fn placed(&self, units: i32) -> Placed<'a> {
        let scale = self.scale();
        let x = match self.horizontal {
            AlignH::Left => self.x,
            AlignH::Center => self.x - scale.px(units) / 2,
            AlignH::Right => self.x - scale.px(units),
        };
        let y = match self.vertical {
            AlignV::Top => self.y + scale.px(self.data.cap_height.into()),
            AlignV::Middle => self.y + scale.px(self.data.cap_height.into()) / 2,
            AlignV::Baseline => self.y,
            AlignV::Bottom => self.y + scale.px(self.data.descent.into()),
        };
        let size = self.closest_size();
        Placed {
            layout: Layout::new(self.data, self.text),
            scale,
            size,
            ratio: (self.em << 16) / size.em.max(1),
            x,
            y,
        }
    }

    /// The glyphs and their bounds, reading the text only once.
    fn measure(&self) -> (Placed<'a>, Bounds) {
        // The width is known at the end, until then the text starts at x.
        let mut glyphs = self.placed(0);
        let mut all: Option<[i32; 4]> = None;
        for glyph in glyphs.by_ref().filter(|glyph| !glyph.is_empty()) {
            let [l, t, r, b] = glyph.edges();
            all = Some(match all {
                Some(a) => [a[0].min(l), a[1].min(t), a[2].max(r), a[3].max(b)],
                None => [l, t, r, b],
            });
        }
        let placed = self.placed(glyphs.layout.pen);
        let bounds = match all {
            Some([l, t, r, b]) => Bounds {
                x: l - self.x + placed.x,
                y: t,
                width: (r - l).unsigned_abs(),
                height: (b - t).unsigned_abs(),
            },
            None => Bounds {
                x: self.x,
                y: self.y,
                width: 0,
                height: 0,
            },
        };
        (placed, bounds)
    }

    /// The smallest baked size that is big enough, or the biggest one.
    fn closest_size(&self) -> &'a Size {
        let sizes = self.data.sizes;
        let i = sizes.partition_point(|size| size.em < self.em);
        &sizes[i.min(sizes.len() - 1)]
    }
}

/// Pixels per font unit, with 22 fractional bits.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Scale(u32);

impl Scale {
    /// Rounds to the closest whole pixel.
    pub(crate) fn px(self, units: i32) -> i32 {
        let px = (i64::from(units) * i64::from(self.0) + (1 << 21)) >> 22;
        px.clamp(-i64::from(MAX_COORDINATE), i64::from(MAX_COORDINATE)) as i32
    }
}

/// A rectangle in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Number of columns.
    pub width: u32,
    /// Number of rows.
    pub height: u32,
}

/// A label drawn by [`Label::mask`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mask<'b> {
    /// Left edge on the screen. It can be outside of it.
    pub x: i32,
    /// Top edge on the screen. It can be outside of it.
    pub y: i32,
    /// Number of columns.
    pub width: u32,
    /// Number of rows.
    pub height: u32,
    /// `width * height` bytes, row by row. 0 is transparent, 255 is opaque.
    pub alpha: &'b [u8],
}

/// The buffer given to [`Label::mask`] cannot hold the label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BufferTooSmall {
    /// How many bytes the label needs.
    pub needed: usize,
}

impl fmt::Display for BufferTooSmall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the label needs a buffer of {} bytes", self.needed)
    }
}

impl core::error::Error for BufferTooSmall {}
