//! M0 experiment: the same surface and script built with Slint's software renderer.
#[path = "../../common/doc.rs"] mod doc;
#[path = "../../common/script.rs"] mod script;

use script::{soft_blink, Meter, Phase};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{cell::RefCell, rc::Rc, time::Instant};

slint::slint! {
    export struct Row { num: string, text: string }
    export component Editor inherits Window {
        title: "M0 Slint";
        preferred-width: 1366px; preferred-height: 768px;
        background: #1e2127;
        in property <[Row]> rows;
        in property <length> offset;
        in property <int> cur-row;
        in property <int> cur-col;
        in property <float> alpha: 1;
        probe := Text { text: "M"; font-family: "DejaVu Sans Mono"; font-size: 14px; visible: false; }
        for row[i] in root.rows: Rectangle {
            x: 0; y: i * 20px - root.offset; width: 100%; height: 20px;
            Text { x: 4px; width: 76px; horizontal-alignment: right; text: row.num; color: #6b7280;
                   font-family: "DejaVu Sans Mono"; font-size: 14px; }
            Text { x: 90px; text: row.text; color: #d7dae0;
                   font-family: "DejaVu Sans Mono"; font-size: 14px; }
        }
        Rectangle {
            x: 90px + root.cur-col * probe.preferred-width;
            y: root.cur-row * 20px - root.offset;
            width: 2px; height: 20px; background: #ffb454.with-alpha(root.alpha);
        }
    }
}

const VISIBLE: usize = 40;

fn main() {
    let began = Instant::now();
    std::env::set_var("SLINT_BACKEND", "winit-software");
    let path = std::env::args().nth(1).expect("usage: m0-slint <file>");
    let mut doc = doc::Doc::open(path.as_ref()).unwrap();
    println!("open_file={:.0}ms lines={}", began.elapsed().as_secs_f64() * 1e3, doc.lines);

    let row = |d: &doc::Doc, n: usize| Row {
        num: slint::format!("{}", n + 1), text: SharedString::from(d.line(n)),
    };
    let ui = Editor::new().unwrap();
    ui.window().set_size(slint::PhysicalSize::new(1366, 768));
    let rows = Rc::new(VecModel::from((0..VISIBLE).map(|n| row(&doc, n)).collect::<Vec<_>>()));
    ui.set_rows(ModelRc::from(rows.clone()));
    ui.set_cur_row(12);
    ui.set_cur_col(4);

    let (mut phase, mut step, mut scroll, mut top) = (Phase::Settle, 0u32, 0usize, 0usize);
    let mut meter = Meter::start();
    let weak = ui.as_weak();
    let timer = Rc::new(RefCell::new(None::<Timer>));
    let handle = timer.clone();
    let tick = move || {
        let ui = weak.unwrap();
        step += 1;
        match phase {
            Phase::HardBlink => ui.set_alpha((step % 2) as f32),
            Phase::SmoothBlink => ui.set_alpha(soft_blink(step as f32 * 33.0 / 1100.0 % 1.0)),
            Phase::Type => {
                ui.set_alpha(1.0);
                let c = ui.get_cur_col();
                doc.insert(12, c as usize, (b'a' + (step % 26) as u8) as char);
                rows.set_row_data(12, row(&doc, 12));
                ui.set_cur_col((c + 1) % 100);
            }
            Phase::Scroll => {
                scroll += 57;
                let new = scroll / 20;
                if new != top {
                    // Only rows whose content changed; the rest move by offset.
                    for i in 0..rows.row_count() { rows.set_row_data(i, row(&doc, new + i)); }
                    ui.set_cur_row(12 - new as i32);
                    top = new;
                }
                ui.set_offset((scroll % 20) as f32);
            }
            _ => {}
        }
        if step >= phase.plan().0 {
            meter.report(phase);
            phase = phase.next();
            step = 0;
            if phase == Phase::Done { slint::quit_event_loop().unwrap(); return; }
            if let Some(t) = handle.borrow().as_ref() { t.set_interval(phase.plan().1); }
        }
    };
    let t = Timer::default();
    t.start(TimerMode::Repeated, Phase::Settle.plan().1, tick);
    *timer.borrow_mut() = Some(t);
    // Runs once the event loop has shown the window; close to first draw, not exact.
    Timer::single_shot(std::time::Duration::ZERO, move || {
        println!("start_to_event_loop={:.0}ms", began.elapsed().as_secs_f64() * 1e3);
    });
    ui.run().unwrap();
}
