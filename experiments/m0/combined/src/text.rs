//! Our own text drawing: shapes one line and paints it into an image row.
use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Wrap};
use slint::{Image, Rgb8Pixel, SharedPixelBuffer};

pub const LINE: u32 = 20;
pub const LEFT: i32 = 70;
const BG: [u8; 3] = [0x1e, 0x21, 0x27];
const FG: [u8; 3] = [0xd7, 0xda, 0xe0];
const DIM: [u8; 3] = [0x6b, 0x72, 0x80];
const ACCENT: [u8; 3] = [0xff, 0xb4, 0x54];

pub struct Painter { fonts: FontSystem, cache: SwashCache }

impl Painter {
    pub fn new() -> Self { Self { fonts: FontSystem::new(), cache: SwashCache::new() } }

    fn shape(&mut self, text: &str) -> Buffer {
        let mut b = Buffer::new_empty(Metrics::new(14.0, LINE as f32));
        b.set_wrap(Wrap::None);
        b.set_size(None, Some(LINE as f32));
        b.set_text(text, &Attrs::new().family(Family::Name("DejaVu Sans Mono")), Shaping::Advanced, None);
        b.shape_until_scroll(&mut self.fonts, false);
        b
    }

    /// Where the cursor sits before byte `at`. Works for mixed-width and right-to-left text.
    pub fn cursor_x(&mut self, text: &str, at: usize) -> f32 {
        let b = self.shape(text);
        let Some(run) = b.layout_runs().next() else { return LEFT as f32 };
        for g in run.glyphs {
            if g.start <= at && at < g.end {
                // Several letters can share one glyph (ligatures); step through them evenly.
                let cluster = &text[g.start..g.end];
                let total = cluster.chars().count().max(1) as f32;
                let part = cluster[..at - g.start].chars().count() as f32 / total;
                let x = if g.level.is_rtl() { g.x + g.w * (1.0 - part) } else { g.x + g.w * part };
                return LEFT as f32 + x;
            }
        }
        // End of line: after the last letter in reading order.
        let end = run.glyphs.iter().max_by_key(|g| g.end)
            .map_or(0.0, |g| if g.level.is_rtl() { g.x } else { g.x + g.w });
        LEFT as f32 + end
    }

    /// Paint one line. `compose` is unfinished input-method text, shown underlined.
    pub fn row(&mut self, width: u32, number: usize, text: &str, compose: Option<(usize, &str)>) -> Image {
        let mut buf = SharedPixelBuffer::<Rgb8Pixel>::new(width, LINE);
        let px = buf.make_mut_bytes();
        px.chunks_exact_mut(3).for_each(|p| p.copy_from_slice(&BG));
        let num = self.shape(&format!("{number:>6}"));
        self.paint(px, width as i32, &num, 4, DIM);
        let full = match compose {
            Some((at, s)) => format!("{}{s}{}", &text[..at], &text[at..]),
            None => text.to_owned(),
        };
        let line = self.shape(&full);
        self.paint(px, width as i32, &line, LEFT, FG);
        if let Some((at, s)) = compose {
            let (a, b) = (self.cursor_x(&full, at), self.cursor_x(&full, at + s.len()));
            for x in a.min(b) as usize..(a.max(b) as usize).min(width as usize) {
                let i = ((LINE as usize - 2) * width as usize + x) * 3;
                px[i..i + 3].copy_from_slice(&ACCENT);
            }
        }
        Image::from_rgb8(buf)
    }

    fn paint(&mut self, px: &mut [u8], w: i32, b: &Buffer, x0: i32, color: [u8; 3]) {
        for run in b.layout_runs() {
            for g in run.glyphs {
                let p = g.physical((x0 as f32, run.line_y), 1.0);
                if p.x > w { continue; }
                let Some(img) = self.cache.get_image(&mut self.fonts, p.cache_key).as_ref() else { continue };
                let (iw, ih) = (img.placement.width as i32, img.placement.height as i32);
                for row in 0..ih {
                    let y = p.y - img.placement.top + row;
                    if y < 0 || y >= LINE as i32 { continue; }
                    for col in 0..iw {
                        let x = p.x + img.placement.left + col;
                        if x < 0 || x >= w { continue; }
                        let i = (row * iw + col) as usize;
                        let (c, a) = match img.content {
                            SwashContent::Color => {
                                let d = &img.data[i * 4..i * 4 + 4];
                                ([d[0], d[1], d[2]], d[3])
                            }
                            _ => (color, img.data[i]),
                        };
                        let o = ((y * w + x) * 3) as usize;
                        for k in 0..3 {
                            px[o + k] = ((c[k] as u32 * a as u32 + px[o + k] as u32 * (255 - a as u32)) / 255) as u8;
                        }
                    }
                }
            }
        }
    }
}
