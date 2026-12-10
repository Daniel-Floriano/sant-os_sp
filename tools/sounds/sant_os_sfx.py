"""The button sounds of sant_os, as data: one list of parts per button.

A part is a tone or a noise tick, starting `at` ms into the sound:
  tone:  f (Hz), ms, shape (sine|tri|pulse), decay (1/s), f_end (Hz, sweep), fm (index), vol
  noise: ms, cutoff (Hz), decay (1/s), vol
The C and Rust engines render the same parts (c/sound.c, rust/src/sound.rs);
export_sound_data.py writes this table into both.
All pitches sit in D major so a press never clashes with the music.
"""
import math
import numpy as np

SR = 22050

def hz(n):
    return 440.0 * 2 ** ((n - 69) / 12)

def T(at, n, ms, shape="sine", decay=30.0, n_end=None, fm=0.0, vol=1.0, f=None):
    return dict(kind="tone", at=at, f=f if f else hz(n), ms=ms, shape=shape, decay=decay,
                f_end=hz(n_end) if n_end else 0.0, fm=fm, vol=vol)

def N(at, ms, cutoff, decay, vol):
    return dict(kind="noise", at=at, ms=ms, cutoff=cutoff, decay=decay, vol=vol)

# name -> (peak, parts). Order is the order of the key table in the engines.
SFX = {
    "dpad":   (0.42, [T(0, 93, 28, "tri", 90)]),                                     # one round blip
    "a":      (0.55, [T(0, 86, 60, fm=0.8, decay=35), T(55, 93, 110, fm=0.8, decay=28)]),  # rising fifth
    "b":      (0.55, [T(0, 81, 60, decay=35), T(55, 74, 120, decay=25)]),            # falling fifth
    "x":      (0.55, [T(0, 78, 140, decay=30, fm=2.5), N(0, 15, 2500, 300, 0.25)]),  # wooden knock
    "y":      (0.55, [T(0, 88, 260, decay=14, fm=1.6), T(0, 0, 120, decay=40, vol=0.25, f=hz(88) * 2.76)]),  # glass bell
    "l1":     (0.55, [T(0, 86, 70, decay=35, n_end=79), N(0, 40, 1500, 110, 0.1)]),  # page back
    "r1":     (0.55, [T(0, 79, 70, decay=35, n_end=86), N(0, 40, 1500, 110, 0.1)]),  # page on
    "l2":     (0.55, [T(0, 81, 90, "pulse", 18, n_end=74), T(80, 62, 220, decay=12)]),  # curtain closes (private)
    "r2":     (0.55, [T(0, 74, 90, "pulse", 18, n_end=81), T(80, 86, 220, decay=12)]),  # curtain opens (public)
    "start":  (0.55, [T(0, 74, 120, decay=18, fm=0.6), T(70, 78, 120, decay=18, fm=0.6), T(140, 81, 260, decay=10, fm=0.6)]),
    "select": (0.55, [T(0, 90, 22, "pulse", 120), T(70, 90, 22, "pulse", 120)]),     # double click
    "menu":   (0.55, [T(0, 74, 400, decay=7, fm=0.9), T(0, 81, 400, decay=8, fm=0.9, vol=0.7),
                      T(0, 88, 300, decay=10, fm=0.9, vol=0.45)]),                    # open chime
}

def lowpass(x, cutoff):
    a = math.exp(-2 * math.pi * cutoff / SR)
    y = np.empty_like(x); z = 0.0
    for i, v in enumerate(x):
        z = (1 - a) * v + a * z
        y[i] = z
    return y

def tone(p):
    n = int(p["ms"] / 1000 * SR)
    t = np.arange(n) / SR
    f = p["f"]
    if p["f_end"]:
        fr = f * (p["f_end"] / f) ** (t / t[-1])
        ph = 2 * np.pi * np.cumsum(fr) / SR
    else:
        ph = 2 * np.pi * f * t
    if p["fm"]:
        ph = ph + p["fm"] * np.sin(ph * 2) * np.exp(-t * p["decay"] * 0.5)
    s = {"sine": lambda: np.sin(ph),
         "tri": lambda: 2 / np.pi * np.arcsin(np.sin(ph)),
         "pulse": lambda: np.sin(ph) + np.sin(3 * ph) / 5 + np.sin(5 * ph) / 12}[p["shape"]]()
    e = np.exp(-t * p["decay"]) * np.minimum(1, t / 0.002)
    fade = np.minimum(1, (n - np.arange(n)) / (SR * 0.004))
    return s * e * fade * p["vol"]

def noise(p):
    rng = np.random.default_rng(7)
    n = int(p["ms"] / 1000 * SR)
    t = np.arange(n) / SR
    return lowpass(rng.uniform(-1, 1, n), p["cutoff"]) * np.exp(-t * p["decay"]) * p["vol"]

def render_raw(parts):
    sigs = [(int(p["at"] / 1000 * SR), tone(p) if p["kind"] == "tone" else noise(p)) for p in parts]
    out = np.zeros(max(i + len(s) for i, s in sigs))
    for i, s in sigs:
        out[i:i + len(s)] += s
    return out

def render(name):
    peak, parts = SFX[name]
    raw = render_raw(parts)
    return raw / (np.max(np.abs(raw)) + 1e-9) * peak

def gain(name):
    peak, parts = SFX[name]
    return peak / float(np.max(np.abs(render_raw(parts))))
