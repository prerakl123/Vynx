//! A slow link: moves real network packets between two TUN devices with delay, a speed
//! limit, a short queue, optional jitter, and outages. Commands on stdin: `down`, `up`.
use std::{collections::VecDeque, ffi::CString, sync::{atomic::{AtomicBool, Ordering}, Arc, Condvar, Mutex}, time::{Duration, Instant}};

fn tun(name: &str) -> i32 {
    // SAFETY: plain system calls on a zeroed request with a short, valid name.
    unsafe {
        let fd = libc::open(CString::new("/dev/net/tun").unwrap().as_ptr(), libc::O_RDWR);
        let mut req: libc::ifreq = std::mem::zeroed();
        for (d, s) in req.ifr_name.iter_mut().zip(name.bytes()) { *d = s as _; }
        req.ifr_ifru.ifru_flags = (libc::IFF_TUN | libc::IFF_NO_PI) as _;
        assert!(fd >= 0 && libc::ioctl(fd, libc::TUNSETIFF as _, &req) == 0, "cannot create {name}");
        fd
    }
}

fn pipe(from: i32, to: i32, delay: f64, jitter: f64, rate: f64, open: Arc<AtomicBool>) {
    type Q = (Mutex<VecDeque<(Instant, Vec<u8>)>>, Condvar);
    let q: Arc<Q> = Arc::default();
    let out = q.clone();
    std::thread::spawn(move || {
        let (mut line_free, mut last, mut rng) = (Instant::now(), Instant::now(), 1u64);
        let mut buf = [0u8; 2048];
        loop {
            // SAFETY: `buf` is valid for its whole length.
            let n = unsafe { libc::read(from, buf.as_mut_ptr() as _, buf.len()) };
            if n <= 0 || !open.load(Ordering::Relaxed) { continue; }
            let now = Instant::now();
            line_free = line_free.max(now);
            // Drop when more than 200 ms is already waiting, as a home router would.
            if line_free - now > Duration::from_millis(200) { continue; }
            line_free += Duration::from_secs_f64(n as f64 / rate);
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            let extra = (rng >> 40) as f64 / (1u64 << 24) as f64 * jitter;
            last = last.max(line_free + Duration::from_secs_f64(delay + extra)); // keep order
            q.0.lock().unwrap().push_back((last, buf[..n as usize].to_vec()));
            q.1.notify_one();
        }
    });
    std::thread::spawn(move || loop {
        let (due, p) = {
            let mut g = out.0.lock().unwrap();
            loop { if let Some(x) = g.pop_front() { break x; } g = out.1.wait(g).unwrap(); }
        };
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        // SAFETY: `p` is valid for its length.
        unsafe { libc::write(to, p.as_ptr() as _, p.len()) };
    });
}

/// delaynet <name-a> <name-b> <one-way ms> <jitter ms> <bytes per second>
pub fn run(a: &[String]) {
    let (x, y) = (tun(&a[0]), tun(&a[1]));
    let f = |i: usize| a[i].parse::<f64>().unwrap();
    let open = Arc::new(AtomicBool::new(true));
    pipe(x, y, f(2) / 1e3, f(3) / 1e3, f(4), open.clone());
    pipe(y, x, f(2) / 1e3, f(3) / 1e3, f(4), open.clone());
    for l in std::io::stdin().lines().map_while(Result::ok) {
        open.store(l.trim() == "up", Ordering::Relaxed);
    }
    loop { std::thread::park(); }
}
