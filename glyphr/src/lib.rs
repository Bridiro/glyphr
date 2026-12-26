#![doc = include_str!("../README.md")]
#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[allow(missing_docs)] // Its public fields are only for the code `font!` writes.
mod font;
mod label;
mod spans;

pub use font::Font;
pub use label::{AlignH, AlignV, Bounds, BufferTooSmall, Label, Mask};
pub use spans::{Span, Spans};

#[doc(no_inline)]
pub use AlignH::{Center, Left, Right};
#[doc(no_inline)]
pub use AlignV::{Baseline, Bottom, Middle, Top};

/// Bakes a font file into a [`Font`] at compile time.
///
/// ```
/// use glyphr::{Font, font};
///
/// /// Labels, at em sizes of 16 and 32 pixels.
/// static LABELS: Font = font!("fonts/Inter-Bold.ttf", em(16, 32), "A-Za-z0-9 %");
/// /// The speed, 150 pixels tall. Its digits are all as wide, so the number does not wobble.
/// static SPEED: Font = font!("fonts/Inter-Bold.ttf", px(150), "0-9", fixed_digits);
/// ```
///
/// 1. **The font file**, `.ttf` or `.otf`. The path starts from the folder of your `Cargo.toml`.
///    Editing the file rebuilds your crate.
/// 2. **The sizes** to bake, in the unit of [`Label::em`] or of [`Label::px`]. These are the sharpest
///    and fastest to draw. The others are scaled from them.
/// 3. **The characters** to bake. `a-z` is everything from `a` to `z` in Unicode order. A `-` at the
///    start or at the end is just a `-`. A character the font does not have is a compile error.
/// 4. Optionally **`fixed_digits`**, which gives all digits the same width.
#[macro_export]
macro_rules! font {
    ($($input:tt)*) => {
        $crate::__private::font_from!($crate; $($input)*)
    };
}

#[doc(hidden)]
pub mod __private {
    pub use crate::font::{Data, Glyph, Size, font};
    pub use glyphr_macros::font_from;
}
