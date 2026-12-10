#!/usr/bin/env python3
"""Ambient arrangements of public-domain chorale tunes for sant_os.

Notes come from J. S. Bach's four-part settings (public domain) in the
music21 corpus. Each piece is moved to D major or B minor so the button
sounds still fit, slowed right down, and every fermata gets a long breath.
Soprano -> soft bell + breathy voice an octave down; alto/tenor -> pad;
bass -> sub bass.
"""
import sys, os, json
import numpy as np
from music21 import corpus, pitch
import sant_os_synth as syn
from sant_os_synth import write_midi, mix_notes, echo, lowpass, save_wav

OUT = sys.argv[1] if len(sys.argv) > 1 else "out"
os.makedirs(OUT, exist_ok=True)
syn.PAD_ATTACK = 1.1

PIECES = [  # file name, corpus id, title, tune source, transpose, bpm
    ("sacred_head", "bach/bwv244.62", "O Sacred Head (Passion Chorale)", "Hans Leo Hassler, 1601", 2, 26),
    ("now_thank_we", "bach/bwv252", "Now Thank We All Our God", "Johann Crüger, 1647", -5, 26),
    ("mighty_fortress", "bach/bwv80.8", "A Mighty Fortress", "Martin Luther, 1529", 0, 26),
    ("if_thou_but_suffer", "bach/bwv93.7", "If Thou But Suffer God to Guide Thee", "Georg Neumark, 1657", -1, 26),
]
BREATH = 3.0  # extra beats after each fermata

def extract(cid, tr):
    s = corpus.parse(cid)
    try:
        s = s.expandRepeats()
    except Exception:
        pass
    parts = {p.partName: p.stripTies().flatten().notes for p in s.parts}
    sop = parts["Soprano"]
    ferm = sorted({float(n.offset + n.quarterLength) for n in sop
                   if any(e.name == "fermata" for e in n.expressions)})
    def shift(t, inclusive):
        return t + BREATH * sum(1 for f in ferm if (f <= t if inclusive else f < t))
    out = {}
    total = float(s.highestTime)
    for name in ("Soprano", "Alto", "Tenor", "Bass"):
        raw = [(float(n.offset), float(n.offset + n.quarterLength), n.pitch.midi)
               for n in parts[name] if n.isNote]
        # Plainer line: keep only what sounds on each beat, so Bach's quick
        # passing notes drop out and every change lands on the pulse.
        grid = []
        for b in range(int(round(total))):
            hit = [m for a, e, m in raw if a <= b + 1e-6 < e]
            starts = [m for a, e, m in raw if abs(a - b) < 1e-6]
            if not hit:
                continue
            m = hit[0]
            new_note = bool(starts)
            if grid and grid[-1][2] == m and (name != "Soprano" or not new_note):
                grid[-1] = (grid[-1][0], grid[-1][1] + 1, m)  # hold through
            else:
                grid.append((float(b), 1.0, m))
        ev = []
        for a, d, m in grid:
            b = a + d
            ev.append((shift(a, True), shift(b, True) - shift(a, True), m + tr))
        out[name] = ev
    end = max(a + d for v in out.values() for a, d, _ in v)
    end = shift(float(s.highestTime), True)
    if not ferm or ferm[-1] < float(s.highestTime) - 1e-6:
        end += BREATH  # always leave a breath before the loop starts again
    return out, end

def merge_repeats(ev):
    """Join repeated notes in an inner voice, so the pad swells instead of re-striking."""
    res = []
    for a, d, n in ev:
        if res and res[-1][2] == n and abs(res[-1][0] + res[-1][1] - a) < 1e-6:
            res[-1] = (res[-1][0], res[-1][1] + d, n)
        else:
            res.append((a, d, n))
    return res

catalog = []
for key, cid, title, src, tr, bpm in PIECES:
    v, beats = extract(cid, tr)
    mel = [(a, d, n + 12, 80) for a, d, n in v["Soprano"]]
    lead = [(a, d * 0.96, n, 60) for a, d, n in v["Soprano"]]
    pad = [(a, d + 0.3, n, 50) for a, d, n in merge_repeats(v["Alto"])] + \
          [(a, d + 0.3, n, 48) for a, d, n in merge_repeats(v["Tenor"])] + \
          [(a, d + 0.3, n + 12, 30) for a, d, n in merge_repeats(v["Bass"])]  # soft octave-up bass colour
    bass = [(a, d, n - 12 if n >= 48 else n, 64) for a, d, n in merge_repeats(v["Bass"])]
    loop_s = beats * 60 / bpm
    write_midi(f"{OUT}/sant_os_ambient_{key}.mid", [
        ("melody bells", 11, 0, mel),
        ("pad", 89, 2, pad), ("bass", 38, 3, bass)], bpm)
    mix = (mix_notes(pad, bpm, loop_s, "pad") * 0.75
           + mix_notes(bass, bpm, loop_s, "bass") * 0.75
           + echo(mix_notes(mel, bpm, loop_s, "bell"), 1.1, 0.25, 0.3))
    mix = lowpass(np.concatenate([mix, mix]), 3800)[len(mix):]
    save_wav(f"{OUT}/sant_os_ambient_{key}_loop.wav", mix, peak=0.6)
    json.dump({"key": key, "title": title, "bpm": bpm, "beats": beats, "pad_attack": syn.PAD_ATTACK,
               "pad_w": 0.75, "bass_w": 0.75, "cutoff": 3800, "gain": 0.6 / float(np.max(np.abs(mix))),
               "pad": pad, "bass": bass, "bell": mel}, open(f"{OUT}/piece_{key}.json", "w"))
    lo = min(n for _, _, n in v["Soprano"]); hi = max(n for _, _, n in v["Soprano"])
    catalog.append((key, title, src, round(loop_s), pitch.Pitch(midi=lo).nameWithOctave, pitch.Pitch(midi=hi).nameWithOctave))
    print(key, f"{loop_s:.0f}s", "melody", catalog[-1][4], "-", catalog[-1][5])
