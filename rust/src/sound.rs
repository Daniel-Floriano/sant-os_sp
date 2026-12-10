//! Button sounds and background music, with no libraries linked in (the same engine as c/sound.c).
//!
//! The button sounds are rendered once from the parts in sound_data.rs. The music is played live by
//! a small synth (pad, bass and bell voices, an echo on the bell, a gentle low-pass) from the note
//! tables in sound_data.rs: a few kilobytes instead of a recording. tools/sounds/ has the Python that
//! wrote those tables and renders the same sounds as previews.
//!
//! Output goes through ALSA's "default" device, with libasound opened by dlopen() when sound is first
//! needed: $SANT_ALSA_LIB if set, else libasound.so.2 from the usual places, else the one the image
//! gives games (nix-ld's library folder, there when nixos/games.nix is on). With no libasound, Sant
//! OS stays silent. A thread mixes 256 frames at a time; when nothing is playing it
//! stops the device and sleeps.

use crate::sound_data::{PIECES, SFX};
use crate::term::Key;
use core::f32::consts::PI;
use std::ffi::{c_void, CString};
use std::sync::{Condvar, Mutex, OnceLock};

const SR: usize = 22050;
const BLOCK: usize = 256;
const NVOICE: usize = 64;
const TAB: usize = 2048;
const ECHO_D: usize = (1.1 * SR as f64) as usize;

pub struct Note { pub start: f32, pub dur: f32, pub note: u8, pub vel: u8, pub kind: u8 }
pub struct Piece {
    pub key: &'static str, pub title: &'static str, pub bpm: f32, pub beats: f32, pub pad_attack: f32,
    pub pad_w: f32, pub bass_w: f32, pub cutoff: f32, pub gain: f32, pub notes: &'static [Note],
}
pub struct Part {
    pub at: f32, pub f: f32, pub ms: f32, pub shape: u8, pub decay: f32, pub f_end: f32, pub fm: f32, pub vol: f32,
    pub noise: bool, pub cutoff: f32,
}
pub struct Sfx { #[allow(dead_code)] pub name: &'static str, pub gain: f32, pub parts: &'static [Part] }

// ---------- the synth ----------
struct Tables { sin: Vec<f32>, sfx: Vec<Vec<f32>> }
static TABLES: OnceLock<Tables> = OnceLock::new();
fn tables() -> &'static Tables { TABLES.get_or_init(|| Tables { sin: (0..=TAB).map(|i| (2.0 * PI * i as f32 / TAB as f32).sin()).collect(), sfx: sfx_render() }) }

#[inline]
fn tsin(t: &[f32], cyc: f32) -> f32 { // sin(2*pi*cyc) from the table
    let c = cyc - cyc.floor();
    let x = c * TAB as f32;
    let i = (x as usize).min(TAB - 1);
    let fr = x - i as f32;
    t[i] + (t[i + 1] - t[i]) * fr
}

#[derive(Clone, Copy, Default)]
struct Voice { on: bool, kind: u8, f: f32, held: f32, rel: f32, vel: f32, t: f32, ph: [f32; 12], inc: [f32; 12], e1: f32, e2: f32, e3: f32 }

const DET: [f32; 3] = [-0.11, 0.0, 0.13];
const DAMP: [f32; 3] = [1.0, 0.8, 1.0];
const HAMP: [f32; 4] = [1.0, 0.35, 0.15, 0.06];

fn midi_hz(n: u8) -> f32 { 440.0 * 2f32.powf((n as f32 - 69.0) / 12.0) }

fn adsr(t: f32, held: f32, a: f32, d: f32, s: f32, r: f32) -> f32 {
    let at = |t: f32| if t < a { t / a } else if t < a + d { 1.0 - (1.0 - s) * (t - a) / d } else { s };
    if t >= held { (1.0 - (t - held) / r).max(0.0) * at(held) } else { at(t) }
}

impl Voice {
    fn start(n: &Note, bpm: f32) -> Voice {
        let mut v = Voice { on: true, kind: n.kind, f: midi_hz(n.note), vel: n.vel as f32 / 127.0, held: n.dur * 60.0 / bpm, ..Default::default() };
        match v.kind {
            0 => { // pad: 3 detuned voices x 4 harmonics
                v.rel = 3.0;
                for d in 0..3 {
                    for h in 0..4 {
                        v.inc[d * 4 + h] = v.f * 2f32.powf(DET[d] / 12.0) * (h + 1) as f32 / SR as f32;
                        v.ph[d * 4 + h] = (h + 1) as f32 * DET[d] * 7.0 / (2.0 * PI);
                    }
                }
            }
            1 => { v.rel = 2.0; v.inc[0] = v.f / SR as f32; v.inc[1] = 2.0 * v.f / SR as f32; } // bass: sine and its octave
            _ => { // bell: two-operator FM plus a partial
                v.rel = 4.0;
                v.inc[0] = v.f / SR as f32; v.inc[1] = 3.5 * v.f / SR as f32; v.inc[2] = 2.01 * v.f / SR as f32;
                v.e1 = 1.0; v.e2 = 1.0; v.e3 = 1.0;
            }
        }
        v
    }

    fn next(&mut self, s: &[f32], pad_attack: f32) -> f32 {
        let t = self.t;
        let mut out;
        let step = |v: &mut Voice, n: usize| for i in 0..n { v.ph[i] += v.inc[i]; if v.ph[i] > 1.0 { v.ph[i] -= 1.0; } };
        match self.kind {
            0 => {
                out = 0.0;
                for i in 0..12 { out += DAMP[i / 4] * HAMP[i % 4] * tsin(s, self.ph[i]); }
                step(self, 12);
                out *= 0.85 + 0.15 * tsin(s, 0.11 * t + self.f / (2.0 * PI));
                out *= adsr(t, self.held, pad_attack, 1.0, 0.8, self.rel) * self.vel * 0.05;
            }
            1 => {
                out = tsin(s, self.ph[0]) + 0.2 * tsin(s, self.ph[1]);
                step(self, 2);
                out *= adsr(t, self.held, 1.5, 1.0, 0.7, self.rel) * self.vel * 0.22;
            }
            _ => {
                let m = tsin(s, self.ph[1]) * 1.2 * self.e3;
                out = tsin(s, self.ph[0] + m / (2.0 * PI)) + 0.25 * tsin(s, self.ph[2]) * self.e2;
                step(self, 3);
                out *= self.e1 * if t < 0.004 { t / 0.004 } else { 1.0 } * self.vel * 0.16;
                self.e1 *= 0.999_950_1; self.e2 *= 0.999_909_3; self.e3 *= 0.999_863_96; // exp(-1.1, -2, -3 per s)
            }
        }
        self.t += 1.0 / SR as f32;
        if self.t >= self.held + self.rel { self.on = false; }
        out
    }
}

struct Synth { p: Option<&'static Piece>, pos: usize, len: usize, next: usize, v: Vec<Voice>, echo: Vec<f32>, ei: usize, lp: f32, lpa: f32 }

impl Synth {
    fn new() -> Synth { Synth { p: None, pos: 0, len: 0, next: 0, v: vec![Voice::default(); NVOICE], echo: vec![0.0; ECHO_D], ei: 0, lp: 0.0, lpa: 0.0 } }

    fn reset(&mut self, p: Option<&'static Piece>) {
        self.p = p; self.pos = 0; self.next = 0; self.ei = 0; self.lp = 0.0;
        self.v.iter_mut().for_each(|v| v.on = false);
        self.echo.iter_mut().for_each(|x| *x = 0.0);
        if let Some(p) = p {
            self.len = (p.beats * 60.0 / p.bpm * SR as f32) as usize;
            self.lpa = (-2.0 * PI * p.cutoff / SR as f32).exp();
        }
    }

    fn next(&mut self, s: &[f32]) -> f32 {
        let Some(p) = self.p else { return 0.0 };
        while self.next < p.notes.len() && (p.notes[self.next].start * 60.0 / p.bpm * SR as f32) as usize <= self.pos {
            if let Some(v) = self.v.iter_mut().find(|v| !v.on) { *v = Voice::start(&p.notes[self.next], p.bpm); }
            self.next += 1;
        }
        self.pos += 1;
        if self.pos >= self.len { self.pos = 0; self.next = 0; }
        let (mut pad, mut bass, mut bell) = (0.0, 0.0, 0.0);
        for v in self.v.iter_mut().filter(|v| v.on) {
            let x = v.next(s, p.pad_attack);
            match v.kind { 0 => pad += x, 1 => bass += x, _ => bell += x }
        }
        let y = bell + 0.25 * self.echo[self.ei]; // echo: 1.1 s, feedback 0.25, mix 0.3
        self.echo[self.ei] = y;
        self.ei = (self.ei + 1) % ECHO_D;
        let x = pad * p.pad_w + bass * p.bass_w + bell * 0.7 + y * 0.3;
        self.lp = (1.0 - self.lpa) * x + self.lpa * self.lp;
        self.lp * p.gain
    }
}

// ---------- button sounds: rendered once ----------
fn sfx_render() -> Vec<Vec<f32>> {
    SFX.iter().map(|x| {
        let n = x.parts.iter().map(|q| (q.at / 1000.0 * SR as f32) as usize + (q.ms / 1000.0 * SR as f32) as usize).max().unwrap_or(1);
        let mut b = vec![0.0f32; n.max(1)];
        let mut seed: u32 = 7;
        for q in x.parts {
            let o = (q.at / 1000.0 * SR as f32) as usize;
            let m = (q.ms / 1000.0 * SR as f32) as usize;
            let (mut ph, mut lp) = (0.0f32, 0.0f32);
            let a = (-2.0 * PI * q.cutoff / SR as f32).exp();
            for k in 0..m {
                let t = k as f32 / SR as f32;
                let s = if q.noise {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    lp = (1.0 - a) * ((seed >> 8) as f32 / 8388608.0 - 1.0) + a * lp;
                    lp * (-t * q.decay).exp()
                } else {
                    let fr = if q.f_end > 0.0 { q.f * (q.f_end / q.f).powf(t / ((m - 1) as f32 / SR as f32)) } else { q.f };
                    ph += 2.0 * PI * fr / SR as f32;
                    let mut p2 = if q.f_end > 0.0 { ph } else { 2.0 * PI * q.f * t };
                    if q.fm > 0.0 { p2 += q.fm * (2.0 * p2).sin() * (-t * q.decay * 0.5).exp(); }
                    let w = match q.shape { 1 => 2.0 / PI * p2.sin().asin(), 2 => p2.sin() + (3.0 * p2).sin() / 5.0 + (5.0 * p2).sin() / 12.0, _ => p2.sin() };
                    let fade = ((m - k) as f32 / (SR as f32 * 0.004)).min(1.0);
                    w * (-t * q.decay).exp() * if t < 0.002 { t / 0.002 } else { 1.0 } * fade
                };
                b[o + k] += s * q.vol;
            }
        }
        b.iter_mut().for_each(|v| *v *= x.gain);
        b
    }).collect()
}

// ---------- the player ----------
struct State {
    synth: Synth, music: Option<usize>, want: Option<Option<usize>>, sfx_on: bool, vol: i32, paused: bool,
    started: bool, broken: bool, spos: Vec<Option<usize>>, mg: f32, mt: f32,
}
static ST: Mutex<Option<State>> = Mutex::new(None);
static CV: Condvar = Condvar::new();

type PcmOpen = unsafe extern "C" fn(*mut *mut c_void, *const libc::c_char, i32, i32) -> i32;
type PcmSet = unsafe extern "C" fn(*mut c_void, i32, i32, u32, u32, i32, u32) -> i32;
type PcmWrite = unsafe extern "C" fn(*mut c_void, *const c_void, libc::c_ulong) -> libc::c_long;
type PcmRecover = unsafe extern "C" fn(*mut c_void, i32, i32) -> i32;
type PcmOne = unsafe extern "C" fn(*mut c_void) -> i32;
struct Alsa { open: PcmOpen, set: PcmSet, write: PcmWrite, recover: PcmRecover, drop: PcmOne, prepare: PcmOne, close: PcmOne }

unsafe extern "C" fn quiet_alsa(_f: *const libc::c_char, _l: i32, _fun: *const libc::c_char, _e: i32, _fmt: *const libc::c_char) {}

fn alsa_load() -> Option<Alsa> {
    let first = std::env::var("SANT_ALSA_LIB").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "libasound.so.2".into());
    unsafe {
        let lib = [first.as_str(), "/run/current-system/sw/share/nix-ld/lib/libasound.so.2"].iter()
            .filter_map(|n| CString::new(*n).ok())
            .map(|n| libc::dlopen(n.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL))
            .find(|l| !l.is_null())?;
        let sym = |s: &str| { let c = CString::new(s).unwrap(); let p = libc::dlsym(lib, c.as_ptr()); if p.is_null() { None } else { Some(p) } };
        if let Some(h) = sym("snd_lib_error_set_handler") { // keep ALSA's messages off the screen
            let seth: unsafe extern "C" fn(*const c_void) -> i32 = core::mem::transmute(h);
            seth(quiet_alsa as *const c_void);
        }
        Some(Alsa {
            open: core::mem::transmute::<*mut c_void, PcmOpen>(sym("snd_pcm_open")?),
            set: core::mem::transmute::<*mut c_void, PcmSet>(sym("snd_pcm_set_params")?),
            write: core::mem::transmute::<*mut c_void, PcmWrite>(sym("snd_pcm_writei")?),
            recover: core::mem::transmute::<*mut c_void, PcmRecover>(sym("snd_pcm_recover")?),
            drop: core::mem::transmute::<*mut c_void, PcmOne>(sym("snd_pcm_drop")?),
            prepare: core::mem::transmute::<*mut c_void, PcmOne>(sym("snd_pcm_prepare")?),
            close: core::mem::transmute::<*mut c_void, PcmOne>(sym("snd_pcm_close")?),
        })
    }
}

impl State {
    fn new() -> State {
        State { synth: Synth::new(), music: None, want: None, sfx_on: true, vol: 6, paused: false, started: false, broken: false,
            spos: vec![None; SFX.len()], mg: 0.0, mt: 0.0 }
    }
    fn busy(&self) -> bool {
        !self.paused && (self.music.is_some() || self.mg > 0.0 || self.want.is_some() || self.spos.iter().any(|p| p.is_some()))
    }
    fn mix(&mut self, out: &mut [i16]) {
        let t = tables();
        let master = (self.vol * self.vol) as f32 / 100.0;
        for o in out.iter_mut() {
            if self.mg < self.mt { self.mg = (self.mg + 0.0005).min(self.mt); } else if self.mg > self.mt { self.mg = (self.mg - 0.0005).max(self.mt); }
            if self.mg <= 0.0 {
                if let Some(w) = self.want.take() {
                    self.music = w;
                    self.synth.reset(w.map(|i| &PIECES[i]));
                    self.mt = if w.is_some() { 1.0 } else { 0.0 };
                }
            }
            let mut x = 0.0;
            if self.mg > 0.0 { x += self.synth.next(&t.sin) * self.mg * 0.8; }
            for (i, p) in self.spos.iter_mut().enumerate() {
                if let Some(k) = *p { x += t.sfx[i][k]; *p = if k + 1 >= t.sfx[i].len() { None } else { Some(k + 1) }; }
            }
            x *= master;
            *o = (x.clamp(-1.0, 1.0) * 32767.0) as i16;
        }
    }
}

struct Pcm(*mut c_void);
unsafe impl Send for Pcm {}

fn player(a: Alsa) {
    let mut buf = [0i16; BLOCK];
    let mut pcm: Option<Pcm> = None;
    loop {
        let mut g = ST.lock().unwrap();
        while !g.as_ref().unwrap().busy() {
            if let Some(p) = &pcm {
                if g.as_ref().unwrap().paused { unsafe { (a.close)(p.0); } pcm = None; } else { unsafe { (a.drop)(p.0); } }
            }
            g = CV.wait(g).unwrap();
            if let Some(p) = &pcm { unsafe { (a.prepare)(p.0); } }
        }
        let s = g.as_mut().unwrap();
        if pcm.is_none() {
            let mut h: *mut c_void = core::ptr::null_mut();
            let ok = unsafe { (a.open)(&mut h, c"default".as_ptr(), 0, 0) >= 0 && (a.set)(h, 2 /* S16_LE */, 3 /* RW interleaved */, 1, SR as u32, 1, 60000) >= 0 };
            if !ok { // no device: stay silent from now on
                if !h.is_null() { unsafe { (a.close)(h); } }
                s.broken = true; s.music = None; s.want = None; s.mt = 0.0; s.mg = 0.0;
                s.spos.iter_mut().for_each(|p| *p = None);
                return;
            }
            pcm = Some(Pcm(h));
        }
        s.mix(&mut buf);
        drop(g);
        let h = pcm.as_ref().unwrap().0;
        let w = unsafe { (a.write)(h, buf.as_ptr() as *const c_void, BLOCK as libc::c_ulong) };
        if w < 0 { unsafe { (a.recover)(h, w as i32, 1); } }
    }
}

fn start(s: &mut State) {
    if s.started || s.broken { return; }
    s.started = true;
    let Some(a) = alsa_load() else { s.broken = true; return };
    tables();
    unsafe { // signals stay with the main thread
        let mut all: libc::sigset_t = core::mem::zeroed();
        let mut old: libc::sigset_t = core::mem::zeroed();
        libc::sigfillset(&mut all);
        libc::pthread_sigmask(libc::SIG_BLOCK, &all, &mut old);
        if std::thread::Builder::new().name("sound".into()).spawn(move || player(a)).is_err() { s.broken = true; }
        libc::pthread_sigmask(libc::SIG_SETMASK, &old, core::ptr::null_mut());
    }
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = ST.lock().unwrap();
    let r = f(g.get_or_insert_with(State::new));
    CV.notify_one();
    r
}

// ---------- what the rest of Sant OS calls ----------
pub fn pieces() -> &'static [Piece] { PIECES }

/// music: a piece index or None; vol 0..10. Applies at once (the music fades over).
pub fn apply(sfx_on: bool, music: Option<usize>, vol: i32) {
    with(|s| {
        s.sfx_on = sfx_on;
        s.vol = vol.clamp(0, 10);
        let music = music.filter(|&i| i < PIECES.len());
        let cur = s.want.unwrap_or(s.music);
        if music != cur {
            if s.mg > 0.0 { s.want = Some(music); s.mt = 0.0; } // fade out, then switch
            else { s.music = music; s.want = None; s.synth.reset(music.map(|i| &PIECES[i])); s.mt = if music.is_some() { 1.0 } else { 0.0 }; }
        }
        if (s.music.is_some() || matches!(s.want, Some(Some(_)))) && s.vol > 0 { start(s); }
    });
}

/// The sound of a button (keyboard keys that stand for buttons count too).
pub fn key(k: Key) {
    let i = match k {
        Key::Up | Key::Down | Key::Left | Key::Right => 0,
        Key::Enter => 1, Key::Back => 2, Key::X => 3, Key::Y => 4, Key::PgUp => 5, Key::PgDn => 6,
        Key::Char('[') => 7, Key::Char(']') => 8, Key::Home => 9, Key::Select => 10, Key::Menu => 11,
        _ => return,
    };
    with(|s| {
        if s.sfx_on && s.vol > 0 && !s.paused {
            start(s);
            if !s.broken { s.spos[i] = Some(0); }
        }
    });
}

/// A game is running: let go of the device.
pub fn pause(on: bool) {
    with(|s| { s.paused = on; if on { s.spos.iter_mut().for_each(|p| *p = None); } });
}

/// sant_os --soundtest out.wav [piece] [seconds]: the music then every button sound, rendered with no
/// device, to compare with the previews from tools/sounds/.
pub fn test(path: &str, piece: usize, secs: usize) -> std::io::Result<()> {
    let t = tables();
    let mut s = Synth::new();
    s.reset(Some(&PIECES[piece.min(PIECES.len() - 1)]));
    let mut pcm: Vec<i16> = (0..secs * SR).map(|_| (s.next(&t.sin).clamp(-1.0, 1.0) * 32767.0) as i16).collect();
    for b in &t.sfx {
        pcm.extend(b.iter().map(|x| (x * 32767.0) as i16));
        pcm.extend(std::iter::repeat(0).take(SR / 2));
    }
    let data = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF"); out.extend_from_slice(&(36 + data).to_le_bytes()); out.extend_from_slice(b"WAVEfmt ");
    for v in [16u32] { out.extend_from_slice(&v.to_le_bytes()); }
    for v in [1u16, 1] { out.extend_from_slice(&v.to_le_bytes()); }
    for v in [SR as u32, SR as u32 * 2] { out.extend_from_slice(&v.to_le_bytes()); }
    for v in [2u16, 16] { out.extend_from_slice(&v.to_le_bytes()); }
    out.extend_from_slice(b"data"); out.extend_from_slice(&data.to_le_bytes());
    for v in pcm { out.extend_from_slice(&v.to_le_bytes()); }
    std::fs::write(path, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_piece_plays_and_loops() {
        let t = tables();
        for p in PIECES {
            let mut s = Synth::new();
            s.reset(Some(p));
            let n = s.len + SR; // past the loop point
            let (mut peak, mut sum) = (0f32, 0f64);
            for _ in 0..n { let x = s.next(&t.sin); assert!(x.is_finite()); peak = peak.max(x.abs()); sum += (x * x) as f64; }
            let rms = (sum / n as f64).sqrt();
            assert!(peak > 0.3 && peak < 1.0, "{}: peak {}", p.key, peak);
            assert!(rms > 0.05, "{}: rms {}", p.key, rms);
        }
    }

    #[test]
    fn every_button_has_a_sound() {
        let t = tables();
        assert_eq!(t.sfx.len(), 12);
        for (b, x) in t.sfx.iter().zip(SFX) {
            let peak = b.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.3 && peak < 0.6, "{}: peak {}", x.name, peak);
        }
    }
}
