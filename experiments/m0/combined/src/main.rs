//! M0 experiment: Slint draws panels and controls; we draw the editor text.
//!
//! An invisible native text field (the "bridge") sits under our drawing. It gives us
//! keyboard input, input methods and screen-reader support without drawing anything.
//! SCRIPT=1 runs the timed test; BRIDGE=line keeps only the cursor's line in the bridge.
#[path = "../../common/doc.rs"] mod doc;
#[path = "../../common/script.rs"] mod script;
mod text;

use script::{soft_blink, Meter, Phase};
use slint::winit_030::{winit::event::{Ime, WindowEvent}, EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{cell::RefCell, rc::Rc, time::{Duration, Instant}};

slint::slint! {
    #[edition = "1.19"]
    import { Button, LineEdit, ListView } from "std-widgets.slint";
    export component Shell inherits Window {
        title: "M0 combined";
        preferred-width: 1366px; preferred-height: 768px;
        background: #16181d;
        in property <[string]> files;
        in property <[image]> rows;
        in property <length> offset;
        in property <length> cursor-x;
        in property <length> cursor-y;
        in property <float> alpha: 1;
        in-out property <string> page <=> bridge.text;
        out property <int> caret <=> bridge.cursor-position-byte-offset;
        in property <string> status;
        in property <length> bridge-width: 1px;
        callback edited();
        callback moved();
        public function select(at: int) { bridge.set-selection-offsets(at, at); }
        public function focus-editor() { bridge.focus(); }
        VerticalLayout {
            HorizontalLayout {
                height: 40px; padding: 4px; spacing: 6px;
                Button { text: "File"; }
                Button { text: "Edit"; }
                Button { text: "Run"; }
                LineEdit { placeholder-text: "Search files and commands"; accessible-label: "Command search"; }
            }
            HorizontalLayout {
                ListView {
                    width: 240px;
                    accessible-label: "Project files";
                    for f in root.files: Text { text: f; color: #aab0bb; height: 24px; accessible-role: list-item; accessible-label: f; }
                }
                editor := Rectangle {
                    clip: true; background: #1e2127;
                    bridge := TextInput {
                        x: 70px; // matches text::LEFT, so popups and screen readers get true positions
                        // One pixel wide: its built-in cursor cannot be switched off here, and each
                        // blink repaints this whole area. Side effect: Home and End behave differently
                        // on right-to-left lines, so a real editor must move the cursor itself.
                        // BRIDGE_WIDE=1 shows the difference.
                        width: root.bridge-width; height: 100%;
                        single-line: false; wrap: no-wrap;
                        font-family: "DejaVu Sans Mono"; font-size: 14px;
                        color: transparent; text-cursor-width: 0px;
                        accessible-label: "Editor";
                        edited => { root.edited(); }
                        cursor-position-changed(p) => { root.moved(); }
                    }
                    for row[i] in root.rows: Image {
                        x: 0; y: i * 20px - root.offset; source: row; image-rendering: pixelated;
                        accessible-role: none;
                    }
                    Rectangle {
                        x: root.cursor-x; y: root.cursor-y; width: 2px; height: 20px;
                        background: #ffb454.with-alpha(root.alpha);
                    }
                }
            }
            Rectangle {
                height: 24px; background: #111318;
                Text { x: 8px; text: root.status; color: #8b93a1; accessible-live-region: AccessibleLiveness.polite; }
            }
        }
    }
}

const ROWS: usize = 37;
const WIDTH: u32 = 1126;

struct State {
    doc: doc::Doc, paint: text::Painter, rows: Rc<VecModel<Image>>,
    top: usize, line: usize, byte: usize, compose: String, whole_page: bool,
    busy: bool, target: (f32, f32), at: (f32, f32), speed: (f32, f32), last_key: Instant,
}

impl State {
    fn render(&mut self, line: usize) -> Image {
        let t = self.doc.line(line);
        let compose = (line == self.line && !self.compose.is_empty()).then(|| (self.byte.min(t.len()), self.compose.as_str()));
        self.paint.row(WIDTH, line + 1, &t, compose)
    }
    fn repaint_line(&mut self) {
        if (self.top..self.top + ROWS).contains(&self.line) {
            let img = self.render(self.line);
            self.rows.set_row_data(self.line - self.top, img);
        }
    }
    fn place_cursor(&mut self) {
        let mut t = self.doc.line(self.line);
        self.byte = self.byte.min(t.len());
        t.insert_str(self.byte, &self.compose);
        let x = self.paint.cursor_x(&t, self.byte + self.compose.len());
        self.target = (x, (self.line as f32 - self.top as f32) * text::LINE as f32);
        self.last_key = Instant::now();
    }
    /// First line held by the bridge, and its text.
    fn page(&self) -> (usize, String) {
        if !self.whole_page { return (self.line, self.doc.line(self.line)); }
        let v: Vec<_> = (self.top..self.top + ROWS).map(|n| self.doc.line(n)).collect();
        (self.top, v.join("\n"))
    }
    /// Copy document text and caret into the bridge.
    fn sync(s: &Rc<RefCell<Self>>, ui: &Shell) {
        let (page, at) = {
            let mut s = s.borrow_mut();
            s.busy = true;
            let (first, page) = s.page();
            let before: usize = (first..s.line).map(|n| s.doc.line(n).len() + 1).sum();
            (page, before + s.byte)
        };
        ui.set_page(page.into());
        ui.invoke_select(at as i32);
        s.borrow_mut().busy = false;
    }
    /// The user edited or moved inside the bridge: copy that back to the document.
    fn pull(&mut self, ui: &Shell) {
        if self.busy { return; }
        let page = ui.get_page();
        let caret = (ui.get_caret() as usize).min(page.len());
        let first = if self.whole_page { self.top } else { self.line };
        let old = self.line;
        self.line = first + page[..caret].matches('\n').count();
        self.byte = caret - page[..caret].rfind('\n').map_or(0, |i| i + 1);
        let now = page.split('\n').nth(self.line - first).unwrap_or("").to_owned();
        if self.doc.line(self.line) != now { self.doc.set_line(self.line, now); }
        if old != self.line && (self.top..self.top + ROWS).contains(&old) {
            let img = self.render(old);
            self.rows.set_row_data(old - self.top, img);
        }
        self.repaint_line();
        self.place_cursor();
        if std::env::var_os("TRACE").is_some() { println!("caret line {} byte {}", self.line + 1, self.byte); }
    }
    /// Critically damped spring: glides without bouncing and can change target at any time.
    fn glide(&mut self, dt: f32) {
        const W: f32 = 45.0; // settles in about 120 ms
        for (x, v, t) in [(&mut self.at.0, &mut self.speed.0, self.target.0), (&mut self.at.1, &mut self.speed.1, self.target.1)] {
            let (d, e) = (*x - t, (-W * dt).exp());
            let c = *v + W * d;
            *x = t + (d + c * dt) * e;
            *v = (*v - W * c * dt) * e;
            if (*x - t).abs() < 0.3 { (*x, *v) = (t, 0.0); }
        }
    }
}

fn main() {
    let began = Instant::now();
    std::env::set_var("SLINT_BACKEND", "winit-software");
    let path = std::env::args().nth(1).expect("usage: m0-combined <file>");
    let doc = doc::Doc::open(path.as_ref()).unwrap();
    let ui = Shell::new().unwrap();
    ui.window().set_size(slint::PhysicalSize::new(1366, 768));
    let st = Rc::new(RefCell::new(State {
        doc, paint: text::Painter::new(), rows: Rc::new(VecModel::default()), top: 0, line: 0, byte: 0,
        compose: String::new(), whole_page: std::env::var("BRIDGE").as_deref() != Ok("line"),
        busy: false, target: (0.0, 0.0), at: (text::LEFT as f32, 0.0), speed: (0.0, 0.0), last_key: Instant::now(),
    }));
    {
        let mut s = st.borrow_mut();
        for n in 0..ROWS {
            let img = s.render(n);
            s.rows.push(img);
        }
        s.place_cursor();
        s.at = s.target;
        ui.set_rows(ModelRc::from(s.rows.clone()));
    }
    ui.set_files(ModelRc::new(VecModel::from((1..200).map(|n| slint::format!("module_{n}.py")).collect::<Vec<SharedString>>())));
    ui.set_status("Ready".into());
    if std::env::var_os("BRIDGE_WIDE").is_some() { ui.set_bridge_width(1000.0); }
    State::sync(&st, &ui);
    ui.invoke_focus_editor();

    let (s, w) = (st.clone(), ui.as_weak());
    ui.on_edited(move || if let Ok(mut s) = s.try_borrow_mut() { s.pull(&w.unwrap()) });
    let (s, w) = (st.clone(), ui.as_weak());
    ui.on_moved(move || if let Ok(mut s) = s.try_borrow_mut() { s.pull(&w.unwrap()) });
    let s = st.clone();
    ui.window().on_winit_window_event(move |_, ev| {
        if let WindowEvent::Ime(ime) = ev {
            let mut s = s.borrow_mut();
            match ime {
                Ime::Preedit(t, _) => { println!("compose {t:?}"); s.compose = t.clone(); }
                Ime::Commit(t) => { println!("commit {t:?}"); s.compose.clear(); }
                _ => {}
            }
            s.repaint_line();
            s.place_cursor();
        }
        EventResult::Propagate
    });

    let scripted = std::env::var_os("SCRIPT").is_some();
    let timer = Rc::new(Timer::default());
    let w = ui.as_weak();
    let end = st.clone();
    if scripted {
        let (mut phase, mut step, mut scroll) = (Phase::Settle, 0u32, 0usize);
        let mut meter = Meter::start();
        { let mut s = st.borrow_mut(); s.line = 12; s.byte = 4; s.place_cursor(); s.at = s.target; }
        State::sync(&st, &ui);
        let (c, _) = { let s = st.borrow(); (s.at, 0) };
        ui.set_cursor_x(c.0); ui.set_cursor_y(c.1);
        let handle = timer.clone();
        timer.start(TimerMode::Repeated, phase.plan().1, move || {
            let ui = w.unwrap();
            step += 1;
            match phase {
                Phase::HardBlink => ui.set_alpha((step % 2) as f32),
                Phase::SmoothBlink => ui.set_alpha(soft_blink(step as f32 * 33.0 / 1100.0 % 1.0)),
                Phase::Type => {
                    ui.set_alpha(1.0);
                    let at = {
                        let mut s = st.borrow_mut();
                        let (l, b) = (s.line, s.byte);
                        s.doc.insert(l, b, (b'a' + (step % 26) as u8) as char);
                        s.byte = (b + 1) % 100;
                        s.repaint_line();
                        s.place_cursor();
                        s.target
                    };
                    ui.set_cursor_x(at.0);
                    State::sync(&st, &ui);
                }
                Phase::Scroll => {
                    scroll += 57;
                    let moved = {
                        let mut s = st.borrow_mut();
                        let new = scroll / 20;
                        let n = new - s.top;
                        for i in 0..n {
                            let next = s.top + ROWS + i;
                            let img = s.render(next);
                            s.rows.remove(0);
                            s.rows.push(img);
                        }
                        s.top = new;
                        if s.line < new { s.line = new; s.byte = 0; }
                        n > 0
                    };
                    ui.set_offset((scroll % 20) as f32);
                    if moved { State::sync(&st, &ui); }
                }
                _ => {}
            }
            if step >= phase.plan().0 {
                meter.report(phase);
                phase = phase.next();
                step = 0;
                if phase == Phase::Done { slint::quit_event_loop().unwrap(); return; }
                handle.set_interval(phase.plan().1);
            }
        });
    } else {
        let mut last = Instant::now();
        let s = st.clone();
        timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
            let ui = w.unwrap();
            let mut s = s.borrow_mut();
            let dt = last.elapsed().as_secs_f32().min(0.05);
            last = Instant::now();
            s.glide(dt);
            ui.set_cursor_x(s.at.0);
            ui.set_cursor_y(s.at.1);
            // Solid while typing, soft blink after, solid again once idle for 10 s.
            let idle = s.last_key.elapsed().as_secs_f32();
            ui.set_alpha(if (0.5..10.0).contains(&idle) { soft_blink((idle - 0.5) / 1.1 % 1.0) } else { 1.0 });
            ui.set_status(slint::format!("Line {}, column {}", s.line + 1, s.byte + 1));
        });
    }
    Timer::single_shot(Duration::ZERO, move || println!("start_to_event_loop={:.0}ms", began.elapsed().as_secs_f64() * 1e3));
    ui.run().unwrap();
    if !scripted {
        let s = end.borrow();
        for n in 0..12 { println!("line {}: {}", n + 1, s.doc.line(n)); }
    }
}
