//! Pictures: decode PNG, JPEG, GIF (first frame) and BMP to RGB, fit them to the screen, and draw
//! them as real pixels on the Linux framebuffer.

use std::path::Path;

pub struct Rgb {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>, // 3 bytes per pixel
}

fn from_rgba(w: usize, h: usize, src: &[u8], ch: usize) -> Rgb {
    // Alpha is blended over black, the screen's background.
    let mut px = Vec::with_capacity(w * h * 3);
    for p in src.chunks_exact(ch).take(w * h) {
        let (r, g, b, a) = match ch {
            1 => (p[0], p[0], p[0], 255),
            2 => (p[0], p[0], p[0], p[1]),
            3 => (p[0], p[1], p[2], 255),
            _ => (p[0], p[1], p[2], p[3]),
        };
        let m = |c: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
        px.extend_from_slice(&[m(r), m(g), m(b)]);
    }
    px.resize(w * h * 3, 0);
    Rgb { w, h, px }
}

fn png(data: &[u8]) -> Option<Rgb> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(data));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let ch = info.color_type.samples();
    Some(from_rgba(info.width as usize, info.height as usize, &buf[..info.buffer_size()], ch))
}

fn jpeg(data: &[u8]) -> Option<Rgb> {
    use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
    let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(data), opts);
    let px = d.decode().ok()?;
    let (w, h) = d.dimensions()?;
    let img = Rgb { w, h, px };
    let orient = d.exif().and_then(|e| exif_orientation(e)).unwrap_or(1);
    Some(orient_rgb(img, orient))
}

fn gif(data: &[u8]) -> Option<Rgb> {
    let mut o = gif::DecodeOptions::new();
    o.set_color_output(gif::ColorOutput::RGBA);
    let mut d = o.read_info(std::io::Cursor::new(data)).ok()?;
    let (w, h) = (d.width() as usize, d.height() as usize);
    let f = d.read_next_frame().ok()??;
    let mut canvas = vec![0u8; w * h * 4];
    for y in 0..f.height as usize {
        for x in 0..f.width as usize {
            let (cx, cy) = (x + f.left as usize, y + f.top as usize);
            if cx < w && cy < h {
                let s = (y * f.width as usize + x) * 4;
                canvas[(cy * w + cx) * 4..][..4].copy_from_slice(&f.buffer[s..s + 4]);
            }
        }
    }
    Some(from_rgba(w, h, &canvas, 4))
}

/// Uncompressed BMP (1, 4, 8, 24 and 32 bits per pixel).
fn bmp(d: &[u8]) -> Option<Rgb> {
    let u32_ = |i: usize| Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?));
    let u16_ = |i: usize| Some(u16::from_le_bytes(d.get(i..i + 2)?.try_into().ok()?));
    if d.get(..2)? != b"BM" { return None; }
    let off = u32_(10)? as usize;
    let hsize = u32_(14)? as usize;
    let w = u32_(18)? as i32;
    let hraw = u32_(22)? as i32;
    let bpp = u16_(28)? as usize;
    let comp = u32_(30)?;
    if w <= 0 || hraw == 0 || !(comp == 0 || (comp == 3 && bpp == 32)) { return None; }
    let (w, h, bottom_up) = (w as usize, hraw.unsigned_abs() as usize, hraw > 0);
    if w > 20000 || h > 20000 { return None; }
    let pal_at = 14 + hsize;
    let stride = (w * bpp + 31) / 32 * 4;
    let mut px = vec![0u8; w * h * 3];
    for y in 0..h {
        let row = off + (if bottom_up { h - 1 - y } else { y }) * stride;
        let r = d.get(row..row + stride)?;
        for x in 0..w {
            let (b, g, rr) = match bpp {
                24 | 32 => { let i = x * bpp / 8; (r[i], r[i + 1], r[i + 2]) }
                1 | 4 | 8 => {
                    let bit = x * bpp;
                    let idx = (r[bit / 8] >> (8 - bpp - bit % 8)) & ((1u16 << bpp) - 1) as u8;
                    let p = d.get(pal_at + idx as usize * 4..pal_at + idx as usize * 4 + 3)?;
                    (p[0], p[1], p[2])
                }
                _ => return None,
            };
            px[(y * w + x) * 3..][..3].copy_from_slice(&[rr, g, b]);
        }
    }
    Some(Rgb { w, h, px })
}

/// The Orientation tag (0x0112) from an EXIF block.
fn exif_orientation(e: &[u8]) -> Option<u16> {
    let t = if e.starts_with(b"Exif\0\0") { &e[6..] } else { e };
    let le = t.get(..2)? == b"II";
    let r16 = |i: usize| -> Option<u16> { let b: [u8; 2] = t.get(i..i + 2)?.try_into().ok()?; Some(if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) }) };
    let r32 = |i: usize| -> Option<u32> { let b: [u8; 4] = t.get(i..i + 4)?.try_into().ok()?; Some(if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) }) };
    let ifd = r32(4)? as usize;
    for k in 0..r16(ifd)? as usize {
        let e = ifd + 2 + k * 12;
        if r16(e)? == 0x0112 { return r16(e + 8); }
    }
    None
}

fn orient_rgb(img: Rgb, o: u16) -> Rgb {
    if !(2..=8).contains(&o) { return img; }
    let (w, h) = (img.w, img.h);
    let swap = o >= 5;
    let (nw, nh) = if swap { (h, w) } else { (w, h) };
    let mut px = vec![0u8; w * h * 3];
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = match o {
                2 => (w - 1 - x, y), 3 => (w - 1 - x, h - 1 - y), 4 => (x, h - 1 - y),
                5 => (y, x), 6 => (y, h - 1 - x), 7 => (w - 1 - y, h - 1 - x), _ => (w - 1 - y, x),
            };
            px[(y * nw + x) * 3..][..3].copy_from_slice(&img.px[(sy * w + sx) * 3..][..3]);
        }
    }
    Rgb { w: nw, h: nh, px }
}

pub fn decode(path: &Path) -> Option<Rgb> {
    let data = std::fs::read(path).ok()?;
    match data.get(..4)? {
        [0x89, b'P', b'N', b'G'] => png(&data),
        [0xff, 0xd8, ..] => jpeg(&data),
        [b'G', b'I', b'F', _] => gif(&data),
        [b'B', b'M', ..] => bmp(&data),
        _ => None,
    }
}

/// Width and height from the file header alone, without decoding (for the details pane).
pub fn dimensions(path: &Path) -> Option<(usize, usize)> {
    use std::io::Read;
    let mut head = vec![0u8; 65536];
    let n = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
    let d = &head[..n];
    let be16 = |i: usize| Some(u16::from_be_bytes(d.get(i..i + 2)?.try_into().ok()?) as usize);
    let be32 = |i: usize| Some(u32::from_be_bytes(d.get(i..i + 4)?.try_into().ok()?) as usize);
    let le16 = |i: usize| Some(u16::from_le_bytes(d.get(i..i + 2)?.try_into().ok()?) as usize);
    let le32 = |i: usize| Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?) as i32);
    match d.get(..4)? {
        [0x89, b'P', b'N', b'G'] => Some((be32(16)?, be32(20)?)),
        [b'G', b'I', b'F', _] => Some((le16(6)?, le16(8)?)),
        [b'B', b'M', ..] => Some((le32(18)?.unsigned_abs() as usize, le32(22)?.unsigned_abs() as usize)),
        [0xff, 0xd8, ..] => {
            let mut i = 2;
            while i + 9 < d.len() {
                if d[i] != 0xff { i += 1; continue; }
                let m = d[i + 1];
                if (0xc0..=0xcf).contains(&m) && m != 0xc4 && m != 0xc8 && m != 0xcc {
                    return Some((be16(i + 7)?, be16(i + 5)?));
                }
                i += 2 + be16(i + 2)?;
            }
            None
        }
        _ => None,
    }
}

/// Scale to fit inside sw x sh, keeping the shape. Shrinks with an area average; small pictures
/// are enlarged by whole pixels (so they stay sharp), at most 4x.
pub fn fit(img: &Rgb, sw: usize, sh: usize) -> Rgb {
    let (w, h) = (img.w.max(1), img.h.max(1));
    let (nw, nh) = if w <= sw && h <= sh {
        let k = (sw / w).min(sh / h).clamp(1, 4);
        (w * k, h * k)
    } else if w * sh > h * sw {
        (sw, (h * sw / w).max(1))
    } else {
        ((w * sh / h).max(1), sh)
    };
    let mut px = vec![0u8; nw * nh * 3];
    for y in 0..nh {
        let (y0, y1) = (y * h / nh, ((y + 1) * h / nh).max(y * h / nh + 1).min(h));
        for x in 0..nw {
            let (x0, x1) = (x * w / nw, ((x + 1) * w / nw).max(x * w / nw + 1).min(w));
            let mut acc = [0u32; 3];
            for sy in y0..y1 {
                let row = &img.px[(sy * w + x0) * 3..(sy * w + x1) * 3];
                for p in row.chunks_exact(3) { acc[0] += p[0] as u32; acc[1] += p[1] as u32; acc[2] += p[2] as u32; }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            let o = (y * nw + x) * 3;
            px[o] = (acc[0] / n) as u8; px[o + 1] = (acc[1] / n) as u8; px[o + 2] = (acc[2] / n) as u8;
        }
    }
    Rgb { w: nw, h: nh, px }
}

/// Sixel for terminals that draw pictures (foot): 252 colours (6 red x 7 green x 6 blue levels)
/// with a 4x4 ordered dither, run-length encoded. The same encoding as the C version.
pub fn sixel(img: &Rgb, out: &mut Vec<u8>) {
    use std::io::Write;
    const BAYER: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
    let (w, h) = (img.w, img.h);
    let _ = write!(out, "\x1bP0;1;0q\"1;1;{};{}", w, h);
    for i in 0..252 {
        let (r, g, b) = (i / 42, i / 6 % 7, i % 6);
        let _ = write!(out, "#{};2;{};{};{}", i, r * 100 / 5, g * 100 / 6, b * 100 / 5);
    }
    let q = |v: u8, levels: i32, t: i32| -> usize {
        let step = 255.0 / (levels - 1) as f32;
        let x = v as f32 + (t as f32 / 16.0 - 0.5) * step;
        (x / step).round().clamp(0.0, (levels - 1) as f32) as usize
    };
    let idx: Vec<u8> = (0..w * h).map(|i| {
        let t = BAYER[(i / w % 4) * 4 + i % w % 4] as i32;
        let p = &img.px[i * 3..i * 3 + 3];
        ((q(p[0], 6, t) * 7 + q(p[1], 7, t)) * 6 + q(p[2], 6, t)) as u8
    }).collect();
    for band in (0..h).step_by(6) {
        let rows = (h - band).min(6);
        let mut used = [false; 252];
        for y in band..band + rows { for x in 0..w { used[idx[y * w + x] as usize] = true; } }
        let mut first = true;
        for c in (0..252).filter(|&c| used[c]) {
            if !first { out.push(b'$'); }
            first = false;
            let _ = write!(out, "#{}", c);
            let mut run = (0u8, 0usize);
            let emit = |out: &mut Vec<u8>, run: (u8, usize)| {
                if run.1 > 3 { let _ = write!(out, "!{}", run.1); out.push(run.0); } else { for _ in 0..run.1 { out.push(run.0); } }
            };
            for x in 0..w {
                let mut bits = 0u8;
                for k in 0..rows { if idx[(band + k) * w + x] as usize == c { bits |= 1 << k; } }
                let ch = 63 + bits;
                if ch == run.0 { run.1 += 1; } else { emit(out, run); run = (ch, 1); }
            }
            emit(out, run);
        }
        out.push(b'-');
    }
    out.extend_from_slice(b"\x1b\\");
}

/// True when pictures go to the terminal as sixel (SANT_GRAPHICS=sixel, or a foot terminal).
pub fn use_sixel() -> bool {
    match std::env::var("SANT_GRAPHICS") {
        Ok(v) => v == "sixel",
        Err(_) => std::env::var("TERM").map_or(false, |t| t.starts_with("foot")),
    }
}

// ---- the framebuffer --------------------------------------------------------------------------

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Bitfield { offset: u32, length: u32, msb_right: u32 }

#[repr(C)]
#[derive(Default)]
struct VarInfo {
    xres: u32, yres: u32, xres_virtual: u32, yres_virtual: u32, xoffset: u32, yoffset: u32,
    bits_per_pixel: u32, grayscale: u32, red: Bitfield, green: Bitfield, blue: Bitfield, transp: Bitfield,
    nonstd: u32, activate: u32, height: u32, width: u32, accel_flags: u32, pixclock: u32,
    left_margin: u32, right_margin: u32, upper_margin: u32, lower_margin: u32, hsync_len: u32,
    vsync_len: u32, sync: u32, vmode: u32, rotate: u32, colorspace: u32, reserved: [u32; 4],
}

#[repr(C)]
struct FixInfo {
    id: [u8; 16], smem_start: libc::c_ulong, smem_len: u32, type_: u32, type_aux: u32, visual: u32,
    xpanstep: u16, ypanstep: u16, ywrapstep: u16, line_length: u32, mmio_start: libc::c_ulong,
    mmio_len: u32, accel: u32, capabilities: u16, reserved: [u16; 2],
}

const FBIOGET_VSCREENINFO: libc::c_ulong = 0x4600;
const FBIOGET_FSCREENINFO: libc::c_ulong = 0x4602;
const KDSETMODE: libc::c_ulong = 0x4b3a;
const KD_TEXT: libc::c_ulong = 0;
const KD_GRAPHICS: libc::c_ulong = 1;

pub struct Fb {
    fd: i32,
    map: *mut u8,
    len: usize,
    pub w: usize,
    pub h: usize,
    stride: usize,
    bpp: usize,
    var: VarInfo,
}

impl Fb {
    pub fn open() -> Option<Fb> {
        let dev = std::env::var("SANT_FB").unwrap_or_else(|_| "/dev/fb0".into());
        let c = std::ffi::CString::new(dev).ok()?;
        unsafe {
            let fd = libc::open(c.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
            if fd < 0 { return None; }
            let mut var = VarInfo::default();
            let mut fix: FixInfo = core::mem::zeroed();
            if libc::ioctl(fd, FBIOGET_VSCREENINFO as _, &mut var) != 0 || libc::ioctl(fd, FBIOGET_FSCREENINFO as _, &mut fix) != 0 {
                libc::close(fd);
                return None;
            }
            let len = fix.smem_len as usize;
            let map = libc::mmap(core::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0);
            if map == libc::MAP_FAILED { libc::close(fd); return None; }
            let bpp = var.bits_per_pixel as usize;
            if ![16, 24, 32].contains(&bpp) { libc::munmap(map, len); libc::close(fd); return None; }
            Some(Fb { fd, map: map as *mut u8, len, w: var.xres as usize, h: var.yres as usize,
                      stride: fix.line_length as usize, bpp, var })
        }
    }

    /// Stop the text console from drawing (no cursor, no text over the picture).
    pub fn graphics(on: bool) {
        unsafe { libc::ioctl(0, KDSETMODE as _, if on { KD_GRAPHICS } else { KD_TEXT }) };
    }

    /// Clear to black and draw the picture in the middle.
    pub fn show(&mut self, img: &Rgb) {
        let v = &self.var;
        let pack = |r: u8, g: u8, b: u8| -> u32 {
            let c = |x: u8, f: &Bitfield| ((x as u32) >> (8 - f.length.min(8))) << f.offset;
            c(r, &v.red) | c(g, &v.green) | c(b, &v.blue)
        };
        let bytes = self.bpp / 8;
        let (ox, oy) = ((self.w.saturating_sub(img.w)) / 2, (self.h.saturating_sub(img.h)) / 2);
        let base = (v.yoffset as usize) * self.stride + (v.xoffset as usize) * bytes;
        let fb = unsafe { core::slice::from_raw_parts_mut(self.map, self.len) };
        let mut row = vec![0u8; self.w * bytes];
        for y in 0..self.h {
            row.iter_mut().for_each(|b| *b = 0);
            if y >= oy && y < oy + img.h {
                let sy = y - oy;
                for x in 0..img.w.min(self.w - ox) {
                    let p = &img.px[(sy * img.w + x) * 3..][..3];
                    let val = pack(p[0], p[1], p[2]).to_le_bytes();
                    row[(ox + x) * bytes..][..bytes].copy_from_slice(&val[..bytes]);
                }
            }
            let at = base + y * self.stride;
            if at + row.len() <= fb.len() { fb[at..at + row.len()].copy_from_slice(&row); }
        }
    }
}

impl Drop for Fb {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.map as *mut libc::c_void, self.len); libc::close(self.fd); }
    }
}
