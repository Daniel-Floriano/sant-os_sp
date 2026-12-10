//! The terminal: raw-ish mode, one output buffer per frame, and key reading with a timeout.

use core::sync::atomic::{AtomicBool, Ordering};
use std::io::Write;

pub static RESIZED: AtomicBool = AtomicBool::new(false);
pub static QUIT: AtomicBool = AtomicBool::new(false);

extern "C" fn on_winch(_: libc::c_int) {
    RESIZED.store(true, Ordering::Relaxed);
}
extern "C" fn on_quit(_: libc::c_int) {
    QUIT.store(true, Ordering::Relaxed);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Up, Down, Left, Right, Enter, Back, PgUp, PgDn, Home, X, Y, Select, Menu, Quit, Char(char),
}

pub struct Term {
    saved: Option<libc::termios>,
    pub out: Vec<u8>,
    pending: Vec<u8>,
    mounts: i32,             // /proc/self/mounts: poll() says when a card comes or goes
    pub mounts_changed: bool,
}

pub const BOLD: u8 = 1;
pub const DIM: u8 = 2;
pub const UNDER: u8 = 4;
pub const REV: u8 = 8;

/// A grid of cells. Each frame is drawn into it from scratch, and only the cells that changed
/// since the last frame are written out (the same diff renderer as the C version).
pub struct Screen {
    pub w: i64,
    pub h: i64,
    cur: Vec<(char, u8, u32)>, // '\0' = the right half of a wide character; colour 0 = default, else 0x1rrggbb
    prev: Vec<(char, u8, u32)>,
    pen: u32,
}

impl Screen {
    pub fn new() -> Screen { Screen { w: 0, h: 0, cur: Vec::new(), prev: Vec::new(), pen: 0 } }

    /// Follow the terminal's size; a new size clears the terminal and redraws every cell.
    pub fn resize(&mut self, t: &mut Term) {
        let (h, w) = Term::size();
        if w as i64 != self.w || h as i64 != self.h || self.cur.is_empty() {
            self.w = w as i64;
            self.h = h as i64;
            self.cur = vec![(' ', 0, 0); w * h];
            t.s("\x1b[0m\x1b[2J");
            self.invalidate();
        }
    }

    pub fn invalidate(&mut self) { self.prev = vec![('\u{ffff}', 0xff, u32::MAX); self.cur.len()]; }
    pub fn clear(&mut self) { self.pen = 0; self.cur.iter_mut().for_each(|c| *c = (' ', 0, 0)); }
    /// Text colour (0xrrggbb) for the next puts; 0 = the terminal's own.
    pub fn color(&mut self, rgb: u32) { self.pen = if rgb != 0 { 0x1000000 | (rgb & 0xffffff) } else { 0 }; }

    pub fn put(&mut self, y: i64, mut x: i64, s: &str, at: u8) {
        if y < 0 || y >= self.h { return; }
        let row = (y * self.w) as usize;
        for c in s.chars() {
            let cw = crate::text::cwidth(c) as i64;
            if cw == 0 { continue; }
            if x >= 0 && x + cw <= self.w {
                let i = row + x as usize;
                if x > 0 && self.cur[i].0 == '\0' { self.cur[i - 1].0 = ' '; }
                self.cur[i] = (c, at, self.pen);
                if cw == 2 { self.cur[i + 1] = ('\0', at, self.pen); }
                else if x + 1 < self.w && self.cur[i + 1].0 == '\0' { self.cur[i + 1].0 = ' '; }
            }
            x += cw;
        }
    }

    pub fn fill(&mut self, y: i64, x: i64, c: &str, n: i64, at: u8) {
        for i in 0..n.max(0) { self.put(y, x + i, c, at); }
    }

    pub fn flush(&mut self, t: &mut Term) {
        let (mut cy, mut cx, mut cat, mut cfg) = (-1i64, -1i64, 0xffu8, u32::MAX);
        let w = self.w as usize;
        let mut i = 0;
        while i < self.cur.len() {
            let (c, p) = (self.cur[i], self.prev[i]);
            if c == p || c.0 == '\0' { self.prev[i] = c; i += 1; continue; }
            let (y, x) = ((i / w) as i64, (i % w) as i64);
            if y != cy || x != cx { t.at(y, x); }
            if c.1 != cat || c.2 != cfg {
                let mut s = String::from("\x1b[0");
                if c.2 != 0 { s += &format!(";38;2;{};{};{}", (c.2 >> 16) & 255, (c.2 >> 8) & 255, c.2 & 255); }
                for (b, code) in [(BOLD, ";1"), (DIM, ";2"), (UNDER, ";4"), (REV, ";7")] { if c.1 & b != 0 { s += code; } }
                s += "m";
                t.s(&s);
                cat = c.1;
                cfg = c.2;
            }
            let mut b = [0u8; 4];
            t.s(c.0.encode_utf8(&mut b));
            if c.0 == '\u{2764}' { t.s("\u{fe0f}"); } // ❤ + VS16: the red emoji heart, two cells
            self.prev[i] = c;
            let mut nx = x + 1;
            if crate::text::cwidth(c.0) == 2 && x + 1 < self.w { self.prev[i + 1] = self.cur[i + 1]; i += 1; nx += 1; }
            cy = y; cx = nx;
            i += 1;
        }
        if (cat != 0 && cat != 0xff) || (cfg != 0 && cfg != u32::MAX) { t.s("\x1b[0m"); }
        t.flush();
    }
}

impl Term {
    pub fn new() -> Term {
        Term { saved: None, out: Vec::with_capacity(16384), pending: Vec::new(), mounts: -1, mounts_changed: false }
    }

    /// Like `stty -echo -icanon`: keys pressed while drawing are not echoed over the frame.
    pub fn start(&mut self) {
        unsafe {
            let mut t: libc::termios = core::mem::zeroed();
            if libc::tcgetattr(0, &mut t) == 0 {
                self.saved = Some(t);
                t.c_lflag &= !(libc::ECHO | libc::ICANON);
                t.c_iflag &= !(libc::IXON | libc::ICRNL);
                t.c_cc[libc::VMIN] = 1;
                t.c_cc[libc::VTIME] = 0;
                libc::tcsetattr(0, libc::TCSANOW, &t);
            }
            libc::signal(libc::SIGWINCH, on_winch as *const () as libc::sighandler_t);
            libc::signal(libc::SIGINT, on_quit as *const () as libc::sighandler_t);
            libc::signal(libc::SIGTERM, on_quit as *const () as libc::sighandler_t);
        }
        self.s("\x1b[?1049h\x1b[?25l");
        self.flush();
    }

    pub fn stop(&mut self) {
        self.s("\x1b[0m\x1b[?25h\x1b[?1049l");
        self.flush();
        if let Some(t) = self.saved.take() {
            unsafe { libc::tcsetattr(0, libc::TCSANOW, &t) };
        }
    }

    /// The size of one cell in pixels (8x16 when the terminal doesn't say).
    pub fn cell_px() -> (usize, usize) {
        unsafe {
            let mut ws: libc::winsize = core::mem::zeroed();
            if libc::ioctl(0, libc::TIOCGWINSZ, &mut ws) == 0 && ws.ws_xpixel > 0 && ws.ws_col > 0 && ws.ws_row > 0 {
                ((ws.ws_xpixel / ws.ws_col) as usize, (ws.ws_ypixel / ws.ws_row) as usize)
            } else {
                (8, 16)
            }
        }
    }

    /// Rows and columns; 24x80 when the size is unknown.
    pub fn size() -> (usize, usize) {
        unsafe {
            let mut ws: libc::winsize = core::mem::zeroed();
            if libc::ioctl(0, libc::TIOCGWINSZ, &mut ws) == 0 && ws.ws_row > 0 && ws.ws_col > 0 {
                (ws.ws_row as usize, ws.ws_col as usize)
            } else {
                (24, 80)
            }
        }
    }

    pub fn s(&mut self, s: &str) -> &mut Self {
        self.out.extend_from_slice(s.as_bytes());
        self
    }

    /// Move to row, col (0-based).
    pub fn at(&mut self, row: i64, col: i64) -> &mut Self {
        let _ = write!(self.out, "\x1b[{};{}H", row + 1, col + 1);
        self
    }

    pub fn dim(&mut self, s: &str) -> &mut Self {
        self.s("\x1b[2m").s(s).s("\x1b[22m")
    }

    pub fn flush(&mut self) {
        let mut o = std::io::stdout().lock();
        let _ = o.write_all(&self.out);
        let _ = o.flush();
        self.out.clear();
    }

    fn fill(&mut self, ms: i32) -> bool {
        if self.mounts < 0 {
            self.mounts = unsafe { libc::open(c"/proc/self/mounts".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
        }
        let mut p = [libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 },
                     libc::pollfd { fd: self.mounts, events: libc::POLLPRI, revents: 0 }];
        let n = if self.mounts >= 0 { 2 } else { 1 };
        if unsafe { libc::poll(p.as_mut_ptr(), n, ms) } <= 0 {
            return false;
        }
        if p[1].revents & (libc::POLLPRI | libc::POLLERR) != 0 {
            self.mounts_changed = true;
        }
        if p[0].revents & libc::POLLIN == 0 {
            return false;
        }
        let mut buf = [0u8; 64];
        let n = unsafe { libc::read(0, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if n <= 0 {
            if n == 0 {
                QUIT.store(true, Ordering::Relaxed); // stdin closed
            }
            return false;
        }
        self.pending.extend_from_slice(&buf[..n as usize]);
        true
    }

    /// Wait up to `ms` for a key. None on timeout, a signal, or an unknown sequence.
    pub fn key(&mut self, ms: i32) -> Option<Option<Key>> {
        if self.pending.is_empty() && !self.fill(ms) {
            return None;
        }
        if self.pending[0] == 0x1b && self.pending.len() < 3 {
            while self.pending.len() < 4 && self.fill(50) {}
        }
        let p = &self.pending;
        let (k, used) = if p[0] == 0x1b && p.len() >= 3 && (p[1] == b'[' || p[1] == b'O') {
            match p[2] {
                b'A' => (Some(Key::Up), 3),
                b'B' => (Some(Key::Down), 3),
                b'C' => (Some(Key::Right), 3),
                b'D' => (Some(Key::Left), 3),
                b'H' => (Some(Key::Home), 3),
                b'1' | b'3' | b'5' | b'6' | b'7' if p.len() >= 4 && p[3] == b'~' => (
                    Some(match p[2] { b'3' => Key::Back, b'5' => Key::PgUp, b'6' => Key::PgDn, _ => Key::Home }),
                    4,
                ),
                _ => {
                    // skip an unknown CSI sequence up to its final byte
                    let end = p[2..].iter().position(|&b| (0x40..=0x7e).contains(&b)).map(|i| i + 3);
                    (None, end.unwrap_or(p.len()))
                }
            }
        } else {
            match p[0] {
                b'\n' | b'\r' | b' ' => (Some(Key::Enter), 1),
                0x7f | 0x08 => (Some(Key::Back), 1),
                b'x' | b'f' => (Some(Key::X), 1),
                b'y' | b'c' => (Some(Key::Y), 1),
                b'\t' => (Some(Key::Select), 1),
                b'm' => (Some(Key::Menu), 1),
                b'q' | b'Q' => (Some(Key::Quit), 1),
                b'h' => (Some(Key::Left), 1),
                b'l' => (Some(Key::Right), 1),
                b'k' => (Some(Key::Up), 1),
                b'j' => (Some(Key::Down), 1),
                c if c < 0x80 => (Some(Key::Char(c as char)), 1),
                _ => {
                    let n = p.iter().skip(1).take_while(|&&b| b & 0xc0 == 0x80).count() + 1;
                    (None, n)
                }
            }
        };
        self.pending.drain(..used.min(self.pending.len()));
        Some(k)
    }
}
