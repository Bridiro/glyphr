use skrifa::outline::{DrawError, DrawSettings, OutlineGlyph, OutlinePen};

/// Opacity of the pixels of a glyph, from 0 to 15, and where they go.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    pub width: usize,
    pub height: usize,
    /// From the pen to the left edge.
    pub left: i32,
    /// From the baseline up to the top edge.
    pub top: i32,
    pub levels: Vec<u8>,
}

/// Lines sampled in a row of pixels. Along a line, coverage is exact.
const LINES: usize = 32;
/// Straight pieces that replace a curve.
const PIECES: u8 = 16;

/// Draws a glyph moved `shift` pixels to the right.
pub fn rasterize<'a>(
    glyph: &OutlineGlyph<'a>,
    settings: impl Into<DrawSettings<'a>>,
    shift: f32,
) -> Result<Coverage, DrawError> {
    let mut pen = Edges {
        shift,
        ..Edges::default()
    };
    glyph.draw(settings, &mut pen)?;
    Ok(pen.fill())
}

/// Collects an outline as straight edges.
#[derive(Default)]
struct Edges {
    shift: f32,
    start: (f32, f32),
    pen: (f32, f32),
    edges: Vec<[(f32, f32); 2]>,
}

impl Edges {
    fn curve(&mut self, at: impl Fn(f32) -> (f32, f32)) {
        for i in 1..=PIECES {
            self.edge_to(at(f32::from(i) / f32::from(PIECES)));
        }
    }

    fn edge_to(&mut self, to: (f32, f32)) {
        self.edges.push([self.pen, to]);
        self.pen = to;
    }

    fn fill(&self) -> Coverage {
        let points = || self.edges.iter().flatten();
        let left = points().map(|p| p.0).fold(f32::MAX, f32::min).floor();
        let right = points().map(|p| p.0).fold(f32::MIN, f32::max).ceil();
        let bottom = points().map(|p| p.1).fold(f32::MAX, f32::min).floor();
        let top = points().map(|p| p.1).fold(f32::MIN, f32::max).ceil();
        if left >= right || bottom >= top {
            return Coverage::default();
        }
        let (width, height) = ((right - left) as usize, (top - bottom) as usize);

        // Where the outline crosses each line, and whether it goes up or down there.
        let mut crossings = vec![Vec::new(); height * LINES];
        let y_of = |line: usize| (line as f32 + 0.5) / LINES as f32;
        for [a, b] in &self.edges {
            let (a, b) = ((a.0 - left, top - a.1), (b.0 - left, top - b.1));
            let (from, to, direction) = if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) };
            let first = (from.1 * LINES as f32 - 0.5).ceil().max(0.0) as usize;
            for (line, crossings) in crossings.iter_mut().enumerate().skip(first) {
                let y = y_of(line);
                if y >= to.1 {
                    break;
                }
                let x = from.0 + (to.0 - from.0) * (y - from.1) / (to.1 - from.1);
                crossings.push((x, direction));
            }
        }

        let mut levels = Vec::with_capacity(width * height);
        for lines in crossings.chunks_mut(LINES) {
            let mut row = vec![0f32; width];
            for line in lines {
                line.sort_by(|a, b| a.0.total_cmp(&b.0));
                // Inside is where the crossings do not cancel out, so overlapping shapes merge.
                let (mut winding, mut enter) = (0, 0.0);
                for &(x, direction) in line.iter() {
                    if winding == 0 {
                        enter = x;
                    }
                    winding += direction;
                    if winding == 0 {
                        let columns = row.iter_mut().enumerate().skip(enter as usize);
                        for (column, sum) in columns.take_while(|(c, _)| (*c as f32) < x) {
                            let column = column as f32;
                            *sum += x.min(column + 1.0) - enter.max(column);
                        }
                    }
                }
            }
            levels.extend(
                row.iter()
                    .map(|sum| (sum / LINES as f32 * 15.0).round() as u8),
            );
        }
        Coverage {
            width,
            height,
            left: left as i32,
            top: top as i32,
            levels,
        }
    }
}

impl OutlinePen for Edges {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pen = (x + self.shift, y);
        self.start = self.pen;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.edge_to((x + self.shift, y));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (a, b, c) = (self.pen, (cx + self.shift, cy), (x + self.shift, y));
        self.curve(|t| {
            let u = 1.0 - t;
            let mix = |a: f32, b: f32, c: f32| a * u * u + 2.0 * b * u * t + c * t * t;
            (mix(a.0, b.0, c.0), mix(a.1, b.1, c.1))
        });
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let s = self.shift;
        let (a, b, c, d) = (self.pen, (cx0 + s, cy0), (cx1 + s, cy1), (x + s, y));
        self.curve(|t| {
            let u = 1.0 - t;
            let mix = |a: f32, b: f32, c: f32, d: f32| {
                a * u * u * u + 3.0 * b * u * u * t + 3.0 * c * u * t * t + d * t * t * t
            };
            (mix(a.0, b.0, c.0, d.0), mix(a.1, b.1, c.1, d.1))
        });
    }

    fn close(&mut self) {
        if self.pen != self.start {
            self.edge_to(self.start);
        }
    }
}

/// Run-length coding, as described in `glyphr::__private::Size`.
pub fn encode(levels: &[u8], width: usize, out: &mut Vec<u8>) {
    let rows: Vec<&[u8]> = levels.chunks(width.max(1)).collect();
    for same in rows
        .chunk_by(|a, b| a == b)
        .flat_map(|rows| rows.chunks(255))
    {
        out.push(same.len() as u8);
        for run in same[0].chunk_by(|a, b| a == b) {
            for part in run.chunks(255) {
                match part.len() {
                    len @ 1..=15 => out.push((len as u8) << 4 | run[0]),
                    len => out.extend([run[0], len as u8]),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rectangle(pen: &mut Edges, [l, b, r, t]: [f32; 4], clockwise: bool) {
        pen.move_to(l, b);
        let (second, last) = if clockwise {
            ((l, t), (r, b))
        } else {
            ((r, b), (l, t))
        };
        pen.line_to(second.0, second.1);
        pen.line_to(r, t);
        pen.line_to(last.0, last.1);
        pen.close();
    }

    #[test]
    fn partly_covered_pixels() {
        let mut pen = Edges::default();
        rectangle(&mut pen, [-0.5, 0.0, 1.0, 1.5], true);
        let c = pen.fill();
        assert_eq!((c.width, c.height, c.left, c.top), (2, 2, -1, 2));
        assert_eq!(c.levels, [4, 8, 8, 15]);
    }

    #[test]
    fn overlaps_merge_and_holes_stay() {
        let mut pen = Edges::default();
        rectangle(&mut pen, [0.0, 0.0, 3.0, 1.0], true);
        rectangle(&mut pen, [1.0, 0.0, 5.0, 1.0], true);
        assert_eq!(pen.fill().levels, [15; 5]);
        rectangle(&mut pen, [3.0, 0.0, 4.0, 1.0], false);
        assert_eq!(pen.fill().levels, [15, 15, 15, 0, 15]);
    }

    /// See the comment at the top of tests/freetype.txt.
    #[test]
    fn same_shapes_as_freetype() {
        use skrifa::{FontRef, MetadataProvider, instance::LocationRef, instance::Size};
        let file = std::fs::read("../glyphr/fonts/Inter-Bold.ttf").unwrap();
        let font = FontRef::new(&file).unwrap();
        let golden = include_str!("../tests/freetype.txt");
        for line in golden.lines().filter(|line| !line.starts_with('#')) {
            let field: Vec<&str> = line.split(' ').collect();
            let number = |i: usize| field[i].parse::<i32>().unwrap();
            let glyph = font
                .charmap()
                .map(field[0].chars().next().unwrap())
                .unwrap();
            let glyph = font.outline_glyphs().get(glyph).unwrap();
            let size = Size::new(number(1) as f32);
            let settings = DrawSettings::unhinted(size, LocationRef::default());
            let ours = rasterize(&glyph, settings, 0.0).unwrap();

            let levels = field[6]
                .chars()
                .map(|c| c.to_digit(16).unwrap() as u8)
                .collect();
            let theirs = Coverage {
                width: number(4) as usize,
                height: number(5) as usize,
                left: number(2),
                top: number(3),
                levels,
            };
            // A pixel around both boxes, where only one of them can have something.
            for y in (theirs.top - theirs.height as i32 - 2)..theirs.top + 2 {
                for x in theirs.left - 2..theirs.left + theirs.width as i32 + 2 {
                    let at = |c: &Coverage| {
                        let (column, row) = (x - c.left, c.top - 1 - y);
                        let inside = (0..c.width as i32).contains(&column)
                            && (0..c.height as i32).contains(&row);
                        let i = row * c.width as i32 + column;
                        if inside { c.levels[i as usize] } else { 0 }
                    };
                    let (a, b) = (at(&ours), at(&theirs));
                    assert!(a.abs_diff(b) <= 1, "{line} at {x}, {y}: {a} instead of {b}");
                }
            }
        }
    }

    #[test]
    fn runs() {
        let mut out = Vec::new();
        encode(
            &[&[0; 15][..], &[15; 16], &[3; 256], &[7]].concat(),
            288,
            &mut out,
        );
        assert_eq!(out, [1, 0xf0, 15, 16, 3, 255, 0x13, 0x17]);
        out.clear();
        encode(
            &[&[[1, 2]; 256][..], &[[2, 2]]].concat().concat(),
            2,
            &mut out,
        );
        assert_eq!(out, [255, 0x11, 0x12, 1, 0x11, 0x12, 1, 0x22]);
    }
}
