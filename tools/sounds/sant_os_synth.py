#!/usr/bin/env python3
"""sant_os_synth: tiny MIDI writer and numpy synth shared by the sound scripts.

Writes Standard MIDI files and renders them with a tiny additive/FM synth
(numpy only), so the on-device player can stay just as small.
"""
import struct, sys, os, math
import numpy as np

SR = 22050
PAD_ATTACK = 2.5

def hz(n):
    return 440.0 * 2 ** ((n - 69) / 12)

# ---------------------------------------------------------------- MIDI ----
def vlq(n):
    b = [n & 0x7F]
    n >>= 7
    while n:
        b.append(0x80 | (n & 0x7F))
        n >>= 7
    return bytes(reversed(b))

def write_midi(path, tracks, bpm, tpq=480):
    """tracks: list of (name, program, channel, notes[(beat, dur_beats, note, vel)])"""
    chunks = []
    tempo = int(60_000_000 / bpm)
    meta = b"\x00\xff\x51\x03" + tempo.to_bytes(3, "big") + b"\x00\xff\x58\x04\x04\x02\x18\x08"
    meta += b"\x00\xff\x2f\x00"
    chunks.append(meta)
    for name, prog, ch, notes in tracks:
        ev = []
        for beat, dur, n, v in notes:
            on = round(beat * tpq); off = round((beat + dur) * tpq)
            ev.append((on, 1, bytes([0x90 | ch, n, v])))
            ev.append((off, 0, bytes([0x80 | ch, n, 0])))
        ev.sort(key=lambda e: (e[0], e[1]))
        nm = name.encode()
        data = b"\x00\xff\x03" + vlq(len(nm)) + nm + b"\x00" + bytes([0xC0 | ch, prog])
        t = 0
        for at, _, msg in ev:
            data += vlq(at - t) + msg
            t = at
        data += b"\x00\xff\x2f\x00"
        chunks.append(data)
    with open(path, "wb") as f:
        f.write(b"MThd" + struct.pack(">IHHH", 6, 1, len(chunks), tpq))
        for c in chunks:
            f.write(b"MTrk" + struct.pack(">I", len(c)) + c)

# --------------------------------------------------------------- synth ----
def env_adsr(n, a, d, s, r, total):
    """n = samples held, total = samples rendered; times in seconds"""
    t = np.arange(total) / SR
    e = np.where(t < a, t / max(a, 1e-4),
        np.where(t < a + d, 1 - (1 - s) * (t - a) / max(d, 1e-4), s))
    held = n / SR
    at_release = float(np.interp(held, t, e)) if n < total else s
    rel = np.clip(1 - (t - held) / max(r, 1e-4), 0, 1) * at_release
    return np.where(t < held, e, rel)

def voice(kind, f, dur, vel=1.0, glide_to=None):
    """Render one note. dur in seconds. Returns float array."""
    if kind == "pad":
        rel = 3.0
        total = int((dur + rel) * SR)
        t = np.arange(total) / SR
        sig = np.zeros(total)
        for det, amp in ((-0.11, 1.0), (0.0, 0.8), (0.13, 1.0)):
            ff = f * 2 ** (det / 12)
            # soft saw-ish: first few harmonics with falling weights
            for h, ha in ((1, 1), (2, .35), (3, .15), (4, .06)):
                sig += amp * ha * np.sin(2 * np.pi * ff * h * t + h * det * 7)
        # slow breathing tremolo
        sig *= 0.85 + 0.15 * np.sin(2 * np.pi * 0.11 * t + f)
        e = env_adsr(int(dur * SR), PAD_ATTACK, 1.0, 0.8, rel, total)
        return sig * e * vel * 0.05
    if kind == "bell":
        rel = 4.0
        total = int((dur + rel) * SR)
        t = np.arange(total) / SR
        mod = np.sin(2 * np.pi * f * 3.5 * t) * 1.2 * np.exp(-t * 3)
        sig = np.sin(2 * np.pi * f * t + mod) + 0.25 * np.sin(2 * np.pi * f * 2.01 * t) * np.exp(-t * 2)
        e = np.exp(-t * 1.1) * np.minimum(1, t / 0.004)
        return sig * e * vel * 0.16
    if kind == "lead":  # breathy sine with slow vibrato, for a sung line
        rel = 2.5
        total = int((dur + rel) * SR)
        t = np.arange(total) / SR
        vib = 1 + 0.004 * np.sin(2 * np.pi * 4.8 * t) * np.minimum(1, t / 0.8)
        ph = 2 * np.pi * f * np.cumsum(vib) / SR
        sig = np.sin(ph) + 0.18 * np.sin(2 * ph) + 0.05 * np.sin(3 * ph)
        e = env_adsr(int(dur * SR), 0.35, 0.6, 0.75, rel, total)
        return sig * e * vel * 0.11
    if kind == "bass":
        rel = 2.0
        total = int((dur + rel) * SR)
        t = np.arange(total) / SR
        sig = np.sin(2 * np.pi * f * t) + 0.2 * np.sin(2 * np.pi * f * 2 * t)
        e = env_adsr(int(dur * SR), 1.5, 1.0, 0.7, rel, total)
        return sig * e * vel * 0.22
    raise ValueError(kind)

def mix_notes(notes, bpm, length_s, kind, loop=True):
    buf = np.zeros(int(length_s * SR))
    spb = 60 / bpm
    for beat, dur, n, v in notes:
        s = voice(kind, hz(n), dur * spb, v / 127)
        i = int(beat * spb * SR)
        j = i + len(s)
        if j <= len(buf):
            buf[i:j] += s
        else:  # wrap tail around so the loop is seamless
            k = len(buf) - i
            buf[i:] += s[:k]
            rest = s[k:]
            if loop:
                buf[:len(rest)] += rest[:len(buf)]
    return buf

def echo(x, delay_s, fb, mix):
    d = int(delay_s * SR)
    y = x.copy()
    for _ in range(2):  # run twice so wrap-around tail feeds the loop start
        for i in range(0, len(y), d):
            seg = y[i:i + d]
            src = np.roll(y, d)[i:i + d]
            y[i:i + d] = x[i:i + d] + src * fb
    return x * (1 - mix) + y * mix

def lowpass(x, cutoff):
    a = math.exp(-2 * math.pi * cutoff / SR)
    y = np.empty_like(x); z = 0.0
    for i, v in enumerate(x):
        z = (1 - a) * v + a * z
        y[i] = z
    return y

def save_wav(path, x, peak=0.89):
    x = x / (np.max(np.abs(x)) + 1e-9) * peak
    pcm = (x * 32767).astype("<i2").tobytes()
    with open(path, "wb") as f:
        f.write(b"RIFF" + struct.pack("<I", 36 + len(pcm)) + b"WAVEfmt ")
        f.write(struct.pack("<IHHIIHH", 16, 1, 1, SR, SR * 2, 2, 16))
        f.write(b"data" + struct.pack("<I", len(pcm)) + pcm)

