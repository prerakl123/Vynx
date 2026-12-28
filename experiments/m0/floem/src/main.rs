//! M0 experiment: the same panels and editor text built with Floem, drawing on the CPU.
#[path = "../../common/doc.rs"] mod doc;
#[path = "../../common/script.rs"] mod script;

use floem::kurbo::{Point, Rect};
use floem::peniko::Color;
use floem::prelude::*;
use floem::text::{Attrs, AttrsList, FamilyOwned, TextLayout};
use floem::Timer;
use floem::window::WindowConfig;
use floem::Application;
use script::{soft_blink, Meter, Phase};
use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Instant};

const LINE: f64 = 20.0;
const LEFT: f64 = 70.0;

struct State {
    doc: doc::Doc, shaped: HashMap<usize, (TextLayout, TextLayout)>, scroll: f64,
    line: usize, col: usize, alpha: f32, phase: Phase, step: u32, meter: Meter,
}

fn shape(text: &str, color: Color) -> TextLayout {
    let family = [FamilyOwned::Name("DejaVu Sans Mono".into())];
    let attrs = Attrs::new().family(&family).font_size(14.0).color(color);
    TextLayout::new_with_text(text, AttrsList::new(attrs), None)
}

fn tick(st: Rc<RefCell<State>>, version: RwSignal<u64>) {
    let gap = {
        let mut s = st.borrow_mut();
        s.step += 1;
        let i = s.step;
        match s.phase {
            Phase::HardBlink => s.alpha = (i % 2) as f32,
            Phase::SmoothBlink => s.alpha = soft_blink(i as f32 * 33.0 / 1100.0 % 1.0),
            Phase::Type => {
                s.alpha = 1.0;
                let (l, c) = (s.line, s.col);
                s.doc.insert(l, c, (b'a' + (i % 26) as u8) as char);
                s.shaped.remove(&l);
                s.col = (c + 1) % 100;
            }
            Phase::Scroll => s.scroll += 57.0,
            _ => {}
        }
        if !matches!(s.phase, Phase::Settle | Phase::Still) { version.update(|v| *v += 1); }
        if i >= s.phase.plan().0 {
            let p = s.phase;
            s.meter.report(p);
            s.phase = p.next();
            s.step = 0;
            if s.phase == Phase::Done { Application::quit(); return; }
        }
        s.phase.plan().1
    };
    Timer::after(gap, move || tick(st, version));
}

fn main() {
    let began = Instant::now();
    std::env::set_var("FLOEM_FORCE_TINY_SKIA", "1");
    let path = std::env::args().nth(1).expect("usage: m0-floem <file>");
    let doc = doc::Doc::open(path.as_ref()).unwrap();
    let st = Rc::new(RefCell::new(State { doc, shaped: HashMap::new(), scroll: 0.0, line: 12, col: 4,
        alpha: 1.0, phase: Phase::Settle, step: 0, meter: Meter::start() }));
    Application::new().window(move |_| view(st, began),
        Some(WindowConfig::default().size((1366.0, 768.0)).title("M0 floem"))).run();
}

fn view(st: Rc<RefCell<State>>, began: Instant) -> impl IntoView {
    let version = RwSignal::new(0u64);
    let search = RwSignal::new(String::new());
    let edit = RwSignal::new(String::from("type here"));
    let s = st.clone();
    let first = std::cell::Cell::new(true);
    let canvas = Canvas::new(move |cx, size| {
        version.get();
        let t = Instant::now();
        let mut s = s.borrow_mut();
        let s = &mut *s;
        cx.fill(&Rect::ZERO.with_size(size), Color::from_rgb8(0x1e, 0x21, 0x27), 0.0);
        let a = (s.scroll / LINE) as usize;
        let b = ((s.scroll + size.height) / LINE) as usize;
        for n in a..=b {
            let doc = &s.doc;
            let (num, text) = s.shaped.entry(n).or_insert_with(|| (
                shape(&format!("{:>6}", n + 1), Color::from_rgb8(0x6b, 0x72, 0x80)),
                shape(&doc.line(n), Color::from_rgb8(0xd7, 0xda, 0xe0))));
            let y = n as f64 * LINE - s.scroll;
            num.draw(cx, Point::new(4.0, y));
            text.draw(cx, Point::new(LEFT, y));
            if n == s.line {
                let x = LEFT + text.cursor_point(s.col, floem::text::Affinity::Downstream).x;
                cx.fill(&Rect::new(x, y, x + 2.0, y + LINE), Color::from_rgba8(0xff, 0xb4, 0x54, (s.alpha * 255.0) as u8), 0.0);
            }
        }
        s.shaped.retain(|n, _| *n + 8 >= a && *n <= b + 40);
        s.meter.frames.push(t.elapsed().as_secs_f64() * 1e3);
        if first.replace(false) { println!("start_to_first_paint={:.0}ms", began.elapsed().as_secs_f64() * 1e3); }
    }).style(|s| s.flex_grow(1.0).height_full());
    if std::env::var_os("SCRIPT").is_some() {
        Timer::after(Phase::Settle.plan().1, move || tick(st, version));
    }
    let files = VirtualStack::with_view(
        move || (1..200).collect::<floem::imbl::Vector<usize>>(),
        |n| Label::new(format!("module_{n}.py")).style(|s| s.height(24.0)),
    ).item_size_fixed(|| 24.0).style(|s| s.flex_col().width_full());
    let bar = Stack::horizontal().children((
        Button::new().children("File"), Button::new().children("Edit"), Button::new().children("Run"),
        TextInput::new_rw(search).placeholder("Search files and commands").accessible_label("Command search").style(|s| s.flex_grow(1.0)),
    )).style(|s| s.height(40.0).width_full().gap(6.0).padding(4.0));
    let middle = Stack::horizontal().children((
        Scroll::new(files).style(|s| s.width(240.0).height_full()),
        canvas,
    )).style(|s| s.flex_grow(1.0).min_height(0.0).width_full());
    // Floem's own multi-line editor, to test input methods and screen readers.
    let probe = TextArea::new_rw(edit).rows(3).accessible_label("Editor").style(|s| s.width_full());
    let show_probe = std::env::var_os("SCRIPT").is_none();
    let status = Label::new("Ready").style(|s| s.height(24.0));
    if show_probe {
        floem::reactive::Effect::new(move |_| println!("text {:?}", edit.get()));
        Stack::vertical().children((bar, middle, probe, status)).style(|s| s.size_full()).into_any()
    } else {
        Stack::vertical().children((bar, middle, status)).style(|s| s.size_full()).into_any()
    }
}
