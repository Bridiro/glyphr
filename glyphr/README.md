# Glyphr

[![License](https://img.shields.io/badge/license-Apache-blue.svg)](https://github.com/Bridiro/glyphr#license)
[![Crates.io](https://img.shields.io/crates/v/glyphr.svg)](https://crates.io/crates/glyphr)
[![Downloads](https://img.shields.io/crates/d/glyphr.svg)](https://crates.io/crates/glyphr)
[![Docs](https://docs.rs/glyphr/badge.svg)](https://docs.rs/glyphr/latest/glyphr/)
[![CI](https://github.com/Bridiro/glyphr/actions/workflows/rust.yml/badge.svg)](https://github.com/Bridiro/glyphr/actions)

Beautiful, fast text for embedded displays.

Fonts are drawn at compile time, so the microcontroller only copies finished, anti-aliased letters.

- Any TrueType or OpenType font, any Unicode character
- Kerning, and hinting for sharp small text
- Several sizes in one font, and every size in between
- Works with any display: you get lines of pixels, or one opacity map per label for a 2D accelerator
- `no_std`, no heap, no floating point, no `unsafe`

## Quick start

```sh
cargo add glyphr
```

```rust
use glyphr::{Baseline, Center, Font, font};

/// Two sizes, 16 and 32 pixels. The path starts from the folder of your Cargo.toml.
static TEXT: Font = font!("fonts/Inter-Bold.ttf", em(16, 32), "A-Za-z0-9 .%");

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
let mut screen = vec![0u8; (WIDTH * HEIGHT) as usize];

let label = TEXT.text("Battery 87%").em(32).align(Center, Baseline).at(160, 120);

for span in label.spans() {
    // `clip` skips what is outside the screen.
    if let Some((row, columns)) = span.clip(WIDTH, HEIGHT) {
        screen[row * WIDTH as usize..][columns].fill(span.alpha);
    }
}
```

Glyphr has no colours: `span.alpha` goes from 1 to 255, and you blend it into your own pixel format.

To see it on your computer, run `cargo run --release --example dashboard` in this repository.

## With a 2D accelerator

`mask` draws the whole label into a buffer, one byte per pixel. This is the A8 format of ST's DMA2D,
which can then blend the label in any colour with a single transfer.

```rust
# use glyphr::{Font, font};
# static TEXT: Font = font!("fonts/Inter-Bold.ttf", em(16, 32), "A-Za-z0-9 .%");
# fn blend(x: i32, y: i32, width: u32, height: u32, alpha: &[u8]) {}
let mut buffer = [0; 8 * 1024];
let mask = TEXT.text("87%").em(32).at(40, 60).mask(&mut buffer)?;
blend(mask.x, mask.y, mask.width, mask.height, mask.alpha);
# Ok::<(), glyphr::BufferTooSmall>(())
```

## Sizes: `em` and `px`

Fonts are measured in two ways, and Glyphr has both. They work the same in `font!` and on a label.

| | What is as tall as the number |
|---|---|
| `em` | The em square: the "font size" of CSS, Figma and most programs |
| `px` | The line of text, from the top of the tallest letters to the bottom of the "g" |

With Inter, `px(40)` is the same size as `em(33)`.

## Which sizes to bake

A size listed in `font!` is copied as it is. Any other size is scaled from the closest bigger one:

- It takes about 2 to 5 times as long to draw.
- It is a little softer, most of all just below a baked size. At half a baked size or less it is
  close to perfect.
- Above the biggest baked size, text is enlarged and gets blurry.

So bake the sizes you use most, and let the others scale. Big sizes take the most flash: if you only
need large digits, give them their own font.

```rust
use glyphr::{Font, font};

static LABELS: Font = font!("fonts/Inter-Bold.ttf", em(16, 32), "A-Za-z0-9 .%");
static SPEED: Font = font!("fonts/Inter-Bold.ttf", em(150), "0-9", fixed_digits);
```

`fixed_digits` gives all digits the same width, so a number that changes does not wobble.

## Characters

`a-z` is everything from `a` to `z` in Unicode order, so `" -~"` is all of ASCII. Write a `-` at the
start or at the end to bake the character itself.

A character that the font file does not have is a compile error. A character that you did not bake is
skipped when drawing.

Glyphr draws one line, from left to right, one letter per character. Ligatures, right-to-left text,
colour fonts and line wrapping are not supported.

## Coming from 0.6

| 0.6 | 0.7 |
|---|---|
| `generate_font! { name: A, path: "a.ttf", size: 32, characters: "a-z", format: … }` | `static A: Font = font!("a.ttf", em(32), "a-z");` |
| `generate_fonts_from_toml!` | one `font!` per font |
| `SDF` and `Bitmap` | one format: list the sizes you need |
| `renderer.draw_text(&mut target, "Hi", A, x, y, align)` | `A.text("Hi").at(x, y).spans()` |
| `renderer.draw_text_bulk(…)` | `A.text("Hi").at(x, y).mask(&mut buffer)` |
| `RenderConfig::with_color` | your own blending |
| `SdfConfig::with_size(64)` | `.em(64)` |
| `AlignV::Center` | `AlignV::Middle` |

Paths now start from the folder of your crate, not from where you run cargo.
