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
    Up, Down, Left, Right, Enter, Back, PgUp, PgDn, Home, Char(char),
}

pub struct Term {
    saved: Option<libc::termios>,
    pub out: Vec<u8>,
    pending: Vec<u8>,
}

impl Term {
    pub fn new() -> Term {
        Term { saved: None, out: Vec::with_capacity(16384), pending: Vec::new() }
    }

    /// Like `stty -echo -icanon`: keys pressed while drawing are not echoed over the frame.
    pub fn start(&mut self) {
        unsafe {
            let mut t: libc::termios = core::mem::zeroed();
            if libc::tcgetattr(0, &mut t) == 0 {
                self.saved = Some(t);
                t.c_lflag &= !(libc::ECHO | libc::ICANON);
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

    pub fn rep(&mut self, c: &str, n: i64) -> &mut Self {
        for _ in 0..n.max(0) {
            self.out.extend_from_slice(c.as_bytes());
        }
        self
    }

    pub fn spaces(&mut self, n: i64) -> &mut Self {
        self.rep(" ", n)
    }

    pub fn dim(&mut self, s: &str) -> &mut Self {
        self.s("\x1b[2m").s(s).s("\x1b[22m")
    }

    pub fn bold(&mut self, s: &str) -> &mut Self {
        self.s("\x1b[1m").s(s).s("\x1b[22m")
    }

    pub fn flush(&mut self) {
        let mut o = std::io::stdout().lock();
        let _ = o.write_all(&self.out);
        let _ = o.flush();
        self.out.clear();
    }

    fn fill(&mut self, ms: i32) -> bool {
        let mut p = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
        if unsafe { libc::poll(&mut p, 1, ms) } <= 0 {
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
