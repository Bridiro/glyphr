use crate::input::{Input, Unit};
use crate::raster::{Coverage, encode, rasterize};
use harfrust::{Buffer, Feature, ShapeOptions, ShaperFont, Tag, shape};
use proc_macro2::{Literal, TokenStream};
use quote::quote;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, Engine, HintingInstance, HintingOptions, SmoothMode, Target};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use syn::{Error, Result};

/// A character of the font. Lengths are in font units.
struct Char {
    glyph: GlyphId,
    advance: i32,
    /// Moves a digit to the middle of its wider cell.
    shift: f32,
}

/// The initializer of a `glyphr::Font`, with `__glyphr` in scope.
pub fn bake(file: &[u8], input: &Input) -> Result<TokenStream> {
    let font_error = |message: &str| Error::new(input.path.span(), message);
    let font = FontRef::from_index(file, 0).map_err(|e| font_error(&format!("not a font: {e}")))?;
    let shaper = harfrust::Font::new(file.to_vec(), 0).ok_or_else(|| font_error("not a font"))?;
    let shaper = ShaperFont::new(&shaper);

    let metrics = font.metrics(Size::unscaled(), LocationRef::default());
    let units_per_em = metrics.units_per_em;
    let (ascent, descent) = (metrics.ascent as i16, metrics.descent as i16);
    let line_gap = metrics.leading as i16;
    let line = i32::from(ascent) - i32::from(descent);
    if units_per_em == 0 || line <= 0 {
        return Err(font_error("the font has no usable metrics"));
    }
    let cap_height = cap_height(&font).unwrap_or(metrics.ascent) as i16;

    let mut chars = read_chars(&font, &shaper, input)?;
    let kerning = read_kerning(&shaper, input, &chars);
    if input.fixed_digits {
        center_digits(&input.chars, &mut chars);
    }
    let (kerning_rows, kerning) = kerning_tables(&kerning);

    let mut sizes = Vec::new();
    for &size in &input.sizes {
        // In 1/64 of a pixel. `px` must match `Data::em_for_height` in glyphr.
        let em = match input.unit {
            Unit::Em => u32::from(size) * 64,
            Unit::Px => {
                let line = line.unsigned_abs();
                (u32::from(size) * 64 * u32::from(units_per_em) + line / 2) / line
            }
        };
        sizes.push(bake_size(&font, input, &chars, units_per_em, em)?);
    }

    let list = &input.chars;
    let advances = chars.iter().map(|c| c.advance as u16);
    Ok(quote! {
        __glyphr::font(__glyphr::Data {
            units_per_em: #units_per_em,
            ascent: #ascent,
            descent: #descent,
            line_gap: #line_gap,
            cap_height: #cap_height,
            chars: &[#(#list),*],
            advances: &[#(#advances),*],
            kerning_rows: &[#(#kerning_rows),*],
            kerning: &[#(#kerning),*],
            sizes: &[#(#sizes),*],
        })
    })
}

/// The top of the "H", or what the font declares if it has none.
fn cap_height(font: &FontRef) -> Option<f32> {
    let size = Size::unscaled();
    let bounds = font.charmap().map('H').and_then(|glyph| {
        let metrics = font.glyph_metrics(size, LocationRef::default());
        metrics.bounds(glyph)
    });
    let declared = font.metrics(size, LocationRef::default()).cap_height;
    bounds.map(|b| b.y_max).or(declared).filter(|h| *h > 0.0)
}

fn read_chars(font: &FontRef, shaper: &ShaperFont, input: &Input) -> Result<Vec<Char>> {
    let charmap = font.charmap();
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let mut missing = String::new();
    let mut chars = Vec::new();
    for &c in &input.chars {
        let Some(mut glyph) = charmap.map(c).filter(|g| g.to_u32() != 0) else {
            missing.push(c);
            continue;
        };
        if input.fixed_digits && c.is_ascii_digit() {
            // The font's own digits of equal width, if it has them.
            let tabular = [Feature::new(Tag::new(b"tnum"), 1, ..)];
            if let [(tabular, _)] = shape_text(shaper, &c.to_string(), &tabular)[..] {
                glyph = tabular;
            }
        }
        chars.push(Char {
            glyph,
            advance: metrics.advance_width(glyph).unwrap_or_default() as i32,
            shift: 0.0,
        });
    }
    if missing.is_empty() {
        Ok(chars)
    } else {
        let message = format!("the font does not have: {missing}");
        Err(Error::new(input.characters.span(), message))
    }
}

/// Glyph and advance of each character.
fn shape_text(font: &ShaperFont, text: &str, features: &[Feature]) -> Vec<(GlyphId, i32)> {
    let mut buffer = Buffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    if shape(font, &mut buffer, ShapeOptions::new().features(features)).is_err() {
        return Vec::new();
    }
    let glyphs = buffer.glyph_infos().iter();
    let glyphs = glyphs.map(|info| GlyphId::new(info.glyph_id));
    let advances = buffer.glyph_positions().iter().map(|p| p.x_advance);
    glyphs.zip(advances).collect()
}

/// For each first character, the second ones that move and by how much.
fn read_kerning(font: &ShaperFont, input: &Input, chars: &[Char]) -> Vec<Vec<(u16, i16)>> {
    let off = |tag| Feature::new(Tag::new(tag), 0, ..);
    let features = [off(b"liga"), off(b"clig"), off(b"calt")];
    // Numbers must not change width when a digit changes.
    let fixed = |c: char| input.fixed_digits && c.is_ascii_digit();
    let pair = |(i, first): (usize, char), (j, second): (usize, char)| {
        if fixed(first) || fixed(second) {
            return None;
        }
        let text = String::from_iter([first, second]);
        // Anything but the same two glyphs is not kerning, for example joined Arabic letters.
        let [(a, first), (b, second)] = shape_text(font, &text, &features)[..] else {
            return None;
        };
        if (a, b) != (chars[i].glyph, chars[j].glyph) {
            return None;
        }
        let kerning = first + second - chars[i].advance - chars[j].advance;
        (kerning != 0).then_some((j as u16, kerning as i16))
    };
    let list = || input.chars.iter().copied().enumerate();
    list()
        .map(|first| list().filter_map(|second| pair(first, second)).collect())
        .collect()
}

/// Gives every digit the width of the widest one, for fonts without digits of equal width.
fn center_digits(list: &[char], chars: &mut [Char]) {
    let digits = || list.iter().map(char::is_ascii_digit);
    let widths = digits().zip(chars.iter()).filter(|(digit, _)| *digit);
    let widest = widths.map(|(_, c)| c.advance).max().unwrap_or(0);
    for (_, c) in digits().zip(chars).filter(|(digit, _)| *digit) {
        c.shift = (widest - c.advance) as f32 / 2.0;
        c.advance = widest;
    }
}

/// Where each row starts, plus the end of the last one, and all the pairs. Both empty if no pair is
/// kerned.
fn kerning_tables(rows: &[Vec<(u16, i16)>]) -> (Vec<u32>, Vec<TokenStream>) {
    let pairs = rows.concat();
    if pairs.is_empty() {
        return Default::default();
    }
    let mut starts = vec![0];
    for row in rows {
        starts.push(starts[starts.len() - 1] + row.len() as u32);
    }
    let pairs = pairs.iter().map(|(second, by)| quote!((#second, #by)));
    (starts, pairs.collect())
}

/// Pulls horizontal strokes onto whole pixels and leaves widths alone.
const HINTING: HintingOptions = HintingOptions {
    engine: Engine::Auto(None),
    target: Target::Smooth {
        mode: SmoothMode::Light,
        symmetric_rendering: true,
        preserve_linear_metrics: true,
    },
};

fn draw_char(
    font: &FontRef,
    hinting: Option<&HintingInstance>,
    c: &Char,
    size: Size,
    pixels_per_unit: f32,
) -> std::result::Result<Coverage, String> {
    let Some(glyph) = font.outline_glyphs().get(c.glyph) else {
        return Err("the font has no outline for".into());
    };
    let shift = c.shift * pixels_per_unit;
    let plain = DrawSettings::unhinted(size, LocationRef::default());
    hinting
        .and_then(|h| rasterize(&glyph, DrawSettings::hinted(h, false), shift).ok())
        .map_or_else(|| rasterize(&glyph, plain, shift), Ok)
        .map_err(|error| format!("cannot draw ({error})"))
}

fn bake_size(
    font: &FontRef,
    input: &Input,
    chars: &[Char],
    units_per_em: u16,
    em: u32,
) -> Result<TokenStream> {
    let px = em as f32 / 64.0;
    let size = Size::new(px);
    let hinting = HintingInstance::new(
        &font.outline_glyphs(),
        size,
        LocationRef::default(),
        HINTING,
    )
    .ok();
    let mut bitmaps = Vec::new();
    let mut glyphs = Vec::new();
    for (name, c) in input.chars.iter().zip(chars) {
        let drawn = draw_char(
            font,
            hinting.as_ref(),
            c,
            size,
            px / f32::from(units_per_em),
        )
        .map_err(|e| Error::new(input.characters.span(), format!("{e}: {name}")))?;
        let start = bitmaps.len() as u32;
        let (width, height) = (drawn.width as u16, drawn.height as u16);
        let (left, top) = (drawn.left as i16, drawn.top as i16);
        encode(&drawn.levels, drawn.width, &mut bitmaps);
        glyphs.push(quote! {
            __glyphr::Glyph {
                start: #start,
                width: #width,
                height: #height,
                left: #left,
                top: #top,
            }
        });
    }
    let bitmaps = Literal::byte_string(&bitmaps);
    Ok(quote! {
        __glyphr::Size { em: #em, glyphs: &[#(#glyphs),*], bitmaps: #bitmaps }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_get_the_width_of_the_widest() {
        let char = |advance| Char {
            glyph: GlyphId::new(0),
            advance,
            shift: 0.0,
        };
        let mut chars = [char(100), char(60), char(300)];
        center_digits(&['0', '1', 'a'], &mut chars);
        let result = chars.map(|c| (c.advance, c.shift));
        assert_eq!(result, [(100, 0.0), (100, 20.0), (300, 0.0)]);
    }
}
