//! A window with every feature: `cargo run --release --example dashboard`

use glyphr::*;
use minifb::{Key, Window, WindowOptions};

static TEXT: Font = font!("fonts/Inter-Bold.ttf", em(16, 32), "A-Za-z0-9 .%/");
static SPEED: Font = font!("fonts/Inter-Bold.ttf", em(150), "0-9", fixed_digits);

const WIDTH: usize = 800;
const HEIGHT: usize = 480;

/// Mixes `color` into a pixel. `alpha` goes from 0 to 255.
fn blend(pixel: &mut u32, color: u32, alpha: u8) {
    let alpha = u32::from(alpha);
    let channel = |shift: u32| {
        let (new, old) = ((color >> shift) & 0xff, (*pixel >> shift) & 0xff);
        ((new * alpha + old * (255 - alpha) + 127) / 255) << shift
    };
    *pixel = channel(16) | channel(8) | channel(0);
}

/// Straight to the screen, without a buffer.
fn draw_spans(screen: &mut [u32], label: Label, color: u32) {
    for span in label.spans() {
        if let Some((row, columns)) = span.clip(WIDTH as u32, HEIGHT as u32) {
            for pixel in &mut screen[row * WIDTH..][columns] {
                blend(pixel, color, span.alpha);
            }
        }
    }
}

/// What a 2D accelerator does. This label is fully inside the screen, so nothing is clipped.
fn draw_mask(screen: &mut [u32], label: Label, color: u32) {
    let mut buffer = [0; 64 * 1024];
    let mask = label.mask(&mut buffer).expect("the buffer is big enough");
    for (y, row) in mask.alpha.chunks(mask.width as usize).enumerate() {
        let start = (mask.y as usize + y) * WIDTH + mask.x as usize;
        for (pixel, alpha) in screen[start..].iter_mut().zip(row) {
            blend(pixel, color, *alpha);
        }
    }
}

fn main() {
    let mut window = Window::new("Glyphr", WIDTH, HEIGHT, WindowOptions::default())
        .expect("a window can be opened");
    window.set_target_fps(60);

    let mut frame = 0;
    while window.is_open() && !window.is_key_down(Key::Escape) {
        let mut screen = vec![0x0010_1418; WIDTH * HEIGHT];

        let speed = (frame / 6 % 300).to_string();
        let speed = SPEED.text(&speed).align(Center, Middle).at(400, 200);
        draw_mask(&mut screen, speed, 0x00ff_ffff);

        // Baked sizes.
        let title = TEXT.text("SPEED km/h").align(Center, Top).at(400, 40);
        draw_spans(&mut screen, title, 0x0088_9099);
        let battery = TEXT
            .text("Battery 87%")
            .em(32)
            .align(Left, Baseline)
            .at(20, 360);
        draw_spans(&mut screen, battery, 0x0040_d080);

        // Any other size, in both units.
        let size = 12 + (frame / 4 % 60) as u16;
        let em = TEXT.text("AVATAR").em(size).at(20, 450);
        draw_spans(&mut screen, em, 0x00ff_c040);
        let px = TEXT
            .text("AVATAR")
            .px(size)
            .align(Right, Baseline)
            .at(780, 450);
        draw_spans(&mut screen, px, 0x0040_c0ff);

        window
            .update_with_buffer(&screen, WIDTH, HEIGHT)
            .expect("the window accepts the frame");
        frame += 1;
    }
}
