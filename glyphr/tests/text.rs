use glyphr::*;

static EXACT: Font = font!("fonts/Inter-Bold.ttf", em(16, 32, 64), "A-Za-z0-9 .,:%\"°");
static ONE: Font = font!("fonts/Inter-Bold.ttf", em(64), "A-Za-z0-9 .,:%\"°");
static ONLY_32: Font = font!("fonts/Inter-Bold.ttf", em(32), "A-Z");
static LINE: Font = font!("fonts/Inter-Bold.ttf", px(40), "A-Za-z0-9 .,:%\"°");
static DIGITS: Font = font!("fonts/Inter-Bold.ttf", em(32), "0-9.:-", fixed_digits);

/// Every pixel of a label, drawn on a 400 x 100 screen.
fn draw(label: Label) -> Vec<u8> {
    let mut screen = vec![0; 400 * 100];
    for span in label.spans() {
        if let Some((row, columns)) = span.clip(400, 100) {
            for pixel in &mut screen[row * 400..][columns] {
                *pixel = span.alpha.max(*pixel);
            }
        }
    }
    screen
}

fn ink(pixels: &[u8]) -> f64 {
    pixels.iter().map(|p| f64::from(*p)).sum()
}

/// The centre of the ink.
fn center(pixels: &[u8]) -> (f64, f64) {
    let sum = |position: fn(usize) -> usize| -> f64 {
        let pixels = pixels.iter().enumerate();
        pixels
            .map(|(i, p)| position(i) as f64 * f64::from(*p))
            .sum()
    };
    let ink = ink(pixels);
    (sum(|i| i % 400) / ink, sum(|i| i / 400) / ink)
}

#[test]
fn widths_match_harfbuzz() {
    // hb-shape --features=kern,-liga,-clig,-calt, in font units. This font has 2048 per em.
    for (text, width) in [
        ("AVATAR To Yo LT 71", 18448),
        ("SHUTDOWN 87% Rag", 21072),
        ("LAP DELTA", 10613),
        ("Tyre P. 1.23", 10725),
        ("WAVE. \"Ya, To\"", 14286),
        ("0123456789", 12218),
        ("11:11", 3809),
    ] {
        let pixels = (width * 1000 + 1024) / 2048;
        assert_eq!(EXACT.text(text).em(1000).width(), pixels, "{text}");
    }
}

#[test]
fn mask_holds_the_same_pixels_as_the_spans() {
    let mut buffer = [0; 400 * 100];
    for em in [0, 1, 7, 16, 23, 32, 33, 64, 80] {
        let label = ONE.text("AVATAR g%").em(em).at(20, 70);
        let mask = label.mask(&mut buffer).unwrap();
        let mut screen = vec![0; 400 * 100];
        for (y, row) in mask.alpha.chunks(mask.width.max(1) as usize).enumerate() {
            for (x, alpha) in row.iter().enumerate() {
                let (x, y) = (x as i32 + mask.x, y as i32 + mask.y);
                if (0..400).contains(&x) {
                    screen[y as usize * 400 + x as usize] = *alpha;
                }
            }
        }
        assert!(screen == draw(label), "em {em}");
        let Bounds { width, height, .. } = label.bounds();
        assert_eq!((mask.width, mask.height), (width, height));
    }
}

/// See the comment at the top of the file with the FreeType glyphs.
#[test]
fn scaled_glyphs_match_freetype() {
    let golden = include_str!("../../glyphr-macros/tests/freetype.txt");
    for line in golden
        .lines()
        .filter(|line| !line.starts_with(['#', '&', '@']))
    {
        let field: Vec<&str> = line.split(' ').collect();
        let number = |i: usize| field[i].parse::<i32>().unwrap();
        let mut theirs = vec![0; 400 * 100];
        for (i, level) in (0..).zip(field[6].chars()) {
            let x = 10 + number(2) + i % number(4);
            let y = 60 - number(3) + i / number(4);
            theirs[(y * 400 + x) as usize] = level.to_digit(16).unwrap() as u8 * 17;
        }
        let mut fonts = vec![&ONE];
        if number(1) == 16 {
            fonts.push(&EXACT);
        }
        for font in fonts {
            let ours = draw(font.text(field[0]).em(number(1) as u16).at(10, 60));
            let (x, y) = center(&ours);
            let (their_x, their_y) = center(&theirs);
            assert!(
                (x - their_x).abs() < 0.1,
                "{line}: {x} instead of {their_x}"
            );
            // Hinting moves horizontal strokes, by less than half a pixel.
            assert!(
                (y - their_y).abs() < 0.5,
                "{line}: {y} instead of {their_y}"
            );
        }
        let ours = draw(ONE.text(field[0]).em(number(1) as u16).at(10, 60));
        let pairs = ours.iter().zip(&theirs);
        let difference: f64 = pairs.map(|(a, b)| f64::from(a.abs_diff(*b))).sum();
        assert!(difference / ink(&theirs) < 0.10, "{line}");
    }
}

/// `len` pixels from `start`, scaled: the screen pixels under each and how much they cover it.
fn shares(start: i32, len: u32, ratio: f64, screen: i32) -> Vec<Vec<(usize, f64)>> {
    let edge = |i: i32| f64::from(start + i) * ratio - f64::from(screen);
    let share = |i| {
        let (start, end) = (edge(i), edge(i + 1));
        let pixels = start as usize..end.ceil() as usize;
        let len = |p: usize| end.min(p as f64 + 1.0) - start.max(p as f64);
        pixels.map(|p| (p, len(p))).collect()
    };
    (0..len as i32).map(share).collect()
}

#[test]
fn scaling_averages_the_area() {
    static FONT: Font = font!("fonts/Inter-Bold.ttf", em(50), "Wg8%");
    let (mut baked, mut scaled) = ([0; 100 * 100], [0; 200 * 200]);
    for text in ["W", "g", "8", "%"] {
        let label = FONT.text(text);
        let full = label.mask(&mut baked).unwrap();
        for em in [7, 13, 16, 31, 40, 49, 51, 128] {
            // Cut to 16 fractional bits, as in the library.
            let ratio = f64::from((u32::from(em) << 16) / 50) / 65536.0;
            let mask = label.em(em).mask(&mut scaled).unwrap();
            let mut average = vec![0.0; mask.alpha.len()];
            let columns = shares(full.x, full.width, ratio, mask.x);
            let rows = shares(full.y, full.height, ratio, mask.y);
            for (row, line) in rows.iter().zip(full.alpha.chunks(full.width as usize)) {
                for (column, alpha) in columns.iter().zip(line) {
                    for ((y, height), (x, width)) in
                        row.iter().flat_map(|y| column.iter().map(move |x| (y, x)))
                    {
                        average[y * mask.width as usize + x] += f64::from(*alpha) * width * height;
                    }
                }
            }
            for (ours, exact) in mask.alpha.iter().zip(&average) {
                let error = (f64::from(*ours) - exact).abs();
                assert!(error < 4.0, "{text} {em}: {ours} instead of {exact}");
            }
        }
    }
}

#[test]
fn a_baked_size_is_not_scaled() {
    let label = EXACT.text("HELLO").at(5, 50);
    assert_eq!(draw(label.em(32)), draw(ONLY_32.text("HELLO").at(5, 50)));
}

#[test]
fn scaling_keeps_the_ink() {
    let full = ink(&draw(ONE.text("RS8").em(64).at(5, 80))) / f64::from(64 * 64);
    for em in [5, 10, 13, 21, 40, 63, 65, 90] {
        let ink = ink(&draw(ONE.text("RS8").em(em).at(5, 80))) / f64::from(em) / f64::from(em);
        assert!((ink / full - 1.0).abs() < 0.03, "em {em}: {}", ink / full);
    }
}

#[test]
fn glyphs_wider_than_a_strip_have_no_seam() {
    // The bar of "T" is a full row of opaque pixels, across columns 128, 256 and so on.
    let label = ONE.text("T").em(1000);
    let Bounds { x, y, width, .. } = label.bounds();
    assert!(width > 512);
    let mut opaque = vec![false; width as usize];
    for span in label
        .spans()
        .filter(|span| span.y == y + 60 && span.alpha == 255)
    {
        let start = (span.x - x) as usize;
        opaque[start..start + span.len as usize].fill(true);
    }
    assert!(opaque[20..opaque.len() - 20].iter().all(|o| *o));
}

#[test]
fn px_is_the_height_of_the_line() {
    let label = LINE.text("Ag");
    // The smallest baked size is the default, so this one is not scaled.
    assert_eq!(draw(label.at(9, 60)), draw(label.px(40).at(9, 60)));
    assert_eq!(label.px(40).line_height(), 40);
    // 1984 + 494 units of 2048: an em size of 40 / 1.21.
    assert_eq!(label.px(40).width(), label.em(33).width());
    assert!(label.em(40).width() > label.px(40).width());
}

#[test]
fn alignment() {
    // "H" is 23.3 pixels tall at em 32.
    let edges = |vertical| {
        let b = EXACT
            .text("H")
            .em(32)
            .align(Left, vertical)
            .at(0, 50)
            .bounds();
        (b.y, b.y + b.height as i32)
    };
    assert_eq!(edges(Top), (50, 73));
    assert_eq!(edges(Baseline), (27, 50));
    assert_eq!(edges(Bottom), (19, 42));
    assert_eq!(edges(Middle), (38, 61));

    let label = EXACT.text("HH").em(32).at(100, 50);
    let left = label.bounds().x;
    let width = label.width() as i32;
    assert_eq!(label.align(Right, Baseline).bounds().x, left - width);
    assert_eq!(label.align(Center, Baseline).bounds().x, left - width / 2);
}

#[test]
fn fixed_digits_do_not_move_the_text() {
    let width = |text| DIGITS.text(text).em(1000).width();
    assert_eq!(width("11:11"), width("08:47"));
    // The font's own digits of equal width: 1321 units of 2048.
    assert_eq!(width("1"), 645);
    assert_eq!(width("-1.1"), width("-7.4"));
    assert!(EXACT.text("1").em(1000).width() < EXACT.text("0").em(1000).width());
}

#[test]
fn unknown_characters_are_skipped() {
    let with = EXACT.text("A€V").at(3, 50);
    assert_eq!(draw(with), draw(EXACT.text("AV").at(3, 50)));
    assert!(ink(&draw(with)) > 0.0);
    let nothing = EXACT.text("€");
    assert_eq!((nothing.width(), nothing.spans().count()), (0, 0));
    assert_eq!(nothing.mask(&mut []).unwrap().alpha, []);
}

#[test]
fn text_without_ink_has_empty_bounds() {
    let label = EXACT.text("  ").align(Center, Top).at(50, 20);
    let empty = Bounds {
        x: 50,
        y: 20,
        width: 0,
        height: 0,
    };
    assert_eq!(label.bounds(), empty);
}

#[test]
fn a_small_buffer_is_an_error() {
    let label = EXACT.text("HELLO");
    let Err(BufferTooSmall { needed }) = label.mask(&mut [0; 10]) else {
        panic!("drew into 10 bytes");
    };
    assert!(label.mask(&mut vec![0; needed - 1]).is_err());
    assert!(label.mask(&mut vec![0; needed]).is_ok());
}

#[test]
fn clip() {
    let span = |x, y| Span {
        x,
        y,
        len: 10,
        alpha: 1,
    };
    assert_eq!(span(5, 2).clip(20, 3), Some((2, 5..15)));
    assert_eq!(span(-4, 0).clip(20, 3), Some((0, 0..6)));
    assert_eq!(span(15, 0).clip(20, 3), Some((0, 15..20)));
    for (x, y) in [
        (-10, 0),
        (20, 0),
        (0, -1),
        (0, 3),
        (i32::MIN, 0),
        (i32::MAX, 0),
    ] {
        assert_eq!(span(x, y).clip(20, 3), None);
    }
}

#[test]
fn extreme_values_do_not_panic() {
    for em in [0, 1, u16::MAX] {
        for at in [i32::MIN, 0, i32::MAX] {
            for h in [Left, Center, Right] {
                let label = ONE.text("Ag").align(h, Bottom).at(at, at);
                for label in [label.em(em), label.px(em)] {
                    let _ = (label.bounds(), label.width(), label.line_height());
                    assert!(label.spans().all(|s| s.len > 0 && s.alpha > 0));
                }
            }
        }
    }
}
