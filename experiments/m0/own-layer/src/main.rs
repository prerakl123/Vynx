//! M0 experiment: minimal editor surface drawn on the CPU with our own thin layer.
#[path = "../../common/doc.rs"] mod doc;
#[path = "../../common/script.rs"] mod script;

use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Wrap};
use script::{soft_blink, Meter, Phase};
use std::{collections::HashMap, num::NonZeroU32, rc::Rc, time::Instant};
use winit::{application::ApplicationHandler, dpi::PhysicalSize, event::{StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop}, window::{Window, WindowId}};

const LINE: i32 = 20;
const GUTTER: i32 = 90;
const BG: u32 = 0x1e2127;
const FG: u32 = 0xd7dae0;
const DIM: u32 = 0x6b7280;
const CURSOR: u32 = 0xffb454;

type Surface = softbuffer::Surface<Rc<Window>, Rc<Window>>;
#[derive(Clone, Copy)]
enum Damage { All, Line(usize), Cursor }

struct App {
    began: Instant, doc: doc::Doc, fonts: FontSystem, swash: SwashCache,
    shaped: HashMap<usize, Buffer>, win: Option<Rc<Window>>, surf: Option<Surface>,
    scroll: i64, cur: (usize, usize), char_w: f32, alpha: f32,
    phase: Phase, step: u32, due: Instant, meter: Meter,
    shown: bool,
}

fn blend(dst: &mut u32, c: u32, a: u32) {
    let mix = |s: u32| ((c >> s & 255) * a + (*dst >> s & 255) * (255 - a)) / 255;
    *dst = mix(16) << 16 | mix(8) << 8 | mix(0);
}

fn shape(fonts: &mut FontSystem, text: &str) -> Buffer {
    let mut b = Buffer::new_empty(Metrics::new(14.0, LINE as f32));
    b.set_wrap(Wrap::None);
    b.set_size(None, Some(LINE as f32));
    b.set_text(text, &Attrs::new().family(Family::Name("DejaVu Sans Mono")), Shaping::Advanced, None);
    b.shape_until_scroll(fonts, false);
    b
}

/// Draw shaped text, clipped to rows `clip.0..clip.1`.
fn text(px: &mut [u32], w: i32, clip: (i32, i32), fonts: &mut FontSystem, swash: &mut SwashCache,
        b: &Buffer, x0: i32, y0: i32, color: u32) {
    for run in b.layout_runs() {
        for g in run.glyphs {
            let p = g.physical((x0 as f32, y0 as f32 + run.line_y), 1.0);
            if p.x > w { break; }
            let Some(img) = swash.get_image(fonts, p.cache_key).as_ref() else { continue };
            if img.content != SwashContent::Mask { continue; }
            let (iw, ih) = (img.placement.width as i32, img.placement.height as i32);
            for row in 0..ih {
                let y = p.y - img.placement.top + row;
                if y < clip.0 || y >= clip.1 { continue; }
                for col in 0..iw {
                    let x = p.x + img.placement.left + col;
                    let a = img.data[(row * iw + col) as usize] as u32;
                    if a > 0 && x >= 0 && x < w { blend(&mut px[(y * w + x) as usize], color, a); }
                }
            }
        }
    }
}

impl App {
    fn draw(&mut self, what: Damage) {
        let (Some(win), Some(surf)) = (&self.win, &mut self.surf) else { return };
        let t = Instant::now();
        let s = win.inner_size();
        let (w, h) = (s.width as i32, s.height as i32);
        let (Some(nw), Some(nh)) = (NonZeroU32::new(s.width), NonZeroU32::new(s.height)) else { return };
        surf.resize(nw, nh).unwrap();
        let mut px = surf.buffer_mut().unwrap();
        // Contents older than one frame cannot be patched, so repaint everything.
        let what = if px.age() == 1 { what } else { Damage::All };
        let y_of = |n: usize| (n as i64 * LINE as i64 - self.scroll) as i32;
        let cy = y_of(self.cur.0);
        let cx = GUTTER + (self.cur.1 as f32 * self.char_w) as i32;
        let (mut rx, mut rw, top, bottom) = match what {
            Damage::All => (0, w, 0, h),
            Damage::Line(n) => (0, w, y_of(n), y_of(n) + LINE),
            Damage::Cursor => (cx, 2, cy, cy + LINE),
        };
        let (top, bottom) = (top.clamp(0, h), bottom.clamp(0, h));
        if top == bottom { return; }
        if matches!(what, Damage::Cursor) { rx -= 10; rw += 20; }
        for y in top..bottom {
            px[(y * w + rx) as usize..(y * w + rx + rw) as usize].fill(BG);
        }
        let first = ((self.scroll + top as i64) / LINE as i64) as usize;
        let last = (((self.scroll + bottom as i64 - 1) / LINE as i64) as usize).min(self.doc.lines - 1);
        for n in first..=last {
            let doc = &self.doc;
            let fonts = &mut self.fonts;
            let b = self.shaped.entry(n).or_insert_with(|| shape(fonts, &doc.line(n)));
            // A cursor-only repaint redraws glyphs over a small strip; copy it out to clip in x.
            if matches!(what, Damage::Cursor) {
                let mut strip = vec![BG; (w * LINE) as usize];
                text(&mut strip, w, (0, LINE), &mut self.fonts, &mut self.swash, b, GUTTER, 0, FG);
                for y in top..bottom {
                    let (d, s) = ((y * w + rx) as usize, ((y - cy) * w + rx) as usize);
                    px[d..d + rw as usize].copy_from_slice(&strip[s..s + rw as usize]);
                }
            } else {
                text(&mut px, w, (top, bottom), &mut self.fonts, &mut self.swash, b, GUTTER, y_of(n), FG);
                let num = shape(&mut self.fonts, &format!("{:>8}", n + 1));
                text(&mut px, w, (top, bottom), &mut self.fonts, &mut self.swash, &num, 4, y_of(n), DIM);
            }
        }
        for y in cy.max(top)..(cy + LINE).min(bottom) {
            for x in cx..cx + 2 { blend(&mut px[(y * w + x) as usize], CURSOR, (self.alpha * 255.0) as u32); }
        }
        let rect = softbuffer::Rect { x: rx as u32, y: top as u32,
            width: NonZeroU32::new(rw as u32).unwrap(), height: NonZeroU32::new((bottom - top) as u32).unwrap() };
        px.present_with_damage(&[rect]).unwrap();
        self.shaped.retain(|n, _| *n + 8 >= first.min(self.cur.0) && *n <= last.max(self.cur.0) + 60);
        self.meter.frames.push(t.elapsed().as_secs_f64() * 1e3);
    }

    fn tick(&mut self) {
        self.step += 1;
        let i = self.step;
        match self.phase {
            Phase::HardBlink => { self.alpha = (i % 2) as f32; self.draw(Damage::Cursor); }
            Phase::SmoothBlink => { self.alpha = soft_blink(i as f32 * 33.0 / 1100.0 % 1.0); self.draw(Damage::Cursor); }
            Phase::Type => {
                self.alpha = 1.0;
                let (l, c) = self.cur;
                self.doc.insert(l, c, (b'a' + (i % 26) as u8) as char);
                self.shaped.remove(&l);
                self.cur.1 = (c + 1) % 100;
                self.draw(Damage::Line(l));
            }
            Phase::Scroll => { self.scroll += 57; self.draw(Damage::All); }
            _ => {}
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let win = Rc::new(el.create_window(Window::default_attributes().with_title("M0 own layer")
            .with_inner_size(PhysicalSize::new(1366, 768))).unwrap());
        let ctx = softbuffer::Context::new(win.clone()).unwrap();
        self.surf = Some(softbuffer::Surface::new(&ctx, win.clone()).unwrap());
        self.win = Some(win);
    }
    fn new_events(&mut self, el: &ActiveEventLoop, _: StartCause) {
        if !self.shown { return; }
        if Instant::now() >= self.due {
            self.tick();
            let (steps, gap) = self.phase.plan();
            self.due += gap;
            if self.step >= steps {
                self.meter.report(self.phase);
                self.phase = self.phase.next();
                self.step = 0;
                self.due = Instant::now() + self.phase.plan().1;
                if self.phase == Phase::Done {
                    if std::env::var_os("HOLD").is_some() { std::thread::sleep(std::time::Duration::from_secs(5)); }
                    el.exit();
                    return;
                }
            }
        }
        el.set_control_flow(ControlFlow::WaitUntil(self.due));
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::RedrawRequested => {
                self.draw(Damage::All);
                if !self.shown {
                    self.shown = true;
                    println!("start_to_first_draw={:.0}ms", self.began.elapsed().as_secs_f64() * 1e3);
                    self.due = Instant::now() + self.phase.plan().1;
                    el.set_control_flow(ControlFlow::WaitUntil(self.due));
                }
            }
            WindowEvent::CloseRequested => el.exit(),
            _ => {}
        }
    }
}

fn main() {
    let began = Instant::now();
    let path = std::env::args().nth(1).expect("usage: m0-own-layer <file>");
    let doc = doc::Doc::open(path.as_ref()).unwrap();
    println!("open_file={:.0}ms lines={}", began.elapsed().as_secs_f64() * 1e3, doc.lines);
    let mut fonts = FontSystem::new();
    let probe = shape(&mut fonts, "M");
    let char_w = probe.layout_runs().next().unwrap().line_w;
    let mut app = App { began, doc, fonts, swash: SwashCache::new(), shaped: HashMap::new(), win: None,
        surf: None, scroll: 0, cur: (12, 4), char_w, alpha: 1.0, phase: Phase::Settle, step: 0,
        due: began, meter: Meter::start(), shown: false };
    EventLoop::new().unwrap().run_app(&mut app).unwrap();
}
