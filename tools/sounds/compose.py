#!/usr/bin/env python3
"""sant_os sounds: ambient loops and button sounds."""
import sys, os
import numpy as np
import sant_os_synth as syn
from sant_os_synth import *

OUT = sys.argv[1] if len(sys.argv) > 1 else "out"
os.makedirs(OUT, exist_ok=True)

# ------------------------------------------------------- ambient piece ----
# "Morning Ledger": 64 s loop at 60 BPM, D major / Lydian colour.
# 8 chords x 8 beats. Pad voicings are open (spread over two octaves).
BPM = 60
D, E, Fs, G, A, B, Cs = 62, 64, 66, 67, 69, 71, 73
chords = [  # (bass root, pad voicing)
    (38, [50, 57, 64, 66, 69]),        # Dmaj9  (D A E F# A)
    (35, [47, 54, 61, 62, 66]),        # Bm11-ish (B F# C# D F#)
    (43, [55, 62, 66, 69, 73]),        # Gmaj7#11 colour (G D F# A C#)
    (45, [57, 64, 66, 69, 71]),        # A6sus (A E F# A B)
    (38, [50, 57, 62, 64, 69]),        # Dadd9
    (42, [54, 61, 64, 69, 71]),        # F#m11 (F# C# E A B)
    (43, [55, 59, 62, 66, 73]),        # Gmaj7 + C# (Lydian lift)
    (40, [52, 59, 62, 66, 69]),        # Em9 -> back to D
]
pad, bass = [], []
for i, (root, voicing) in enumerate(chords):
    b0 = i * 8
    bass.append((b0, 8, root, 70))
    for k, n in enumerate(voicing):
        pad.append((b0 + k * 0.15, 8.2, n, 60 - k * 3))

# Sparse bell melody, written by hand; long rests are part of the piece.
melody = [
    (2, 2, 81), (5, 3, 78),                          # A5 . F#5
    (10, 1.5, 76), (12, 4, 74),                      # E5  D5
    (18, 2, 78), (20.5, 1.5, 81), (22, 2, 85),       # F#5 A5 C#6
    (27, 4, 83),                                     # B5
    (34, 2, 81), (36, 1, 76), (37, 3, 78),           # A5 E5 F#5
    (43, 1.5, 74), (44.5, 3.5, 76),                  # D5 E5
    (50, 2, 85), (52, 2, 83), (54, 4, 79),           # C#6 B5 G5
    (59, 1.5, 78), (61, 3, 74),                      # F#5 D5 (resolves into loop)
]
bells = [(b, d, n, 78) for b, d, n in melody]

LOOP_S = 64
write_midi(f"{OUT}/sant_os_ambient_morning_ledger.mid", [
    ("pad", 89, 0, pad),          # GM 90 Pad 2 (warm)
    ("bells", 11, 1, bells),      # GM 12 Vibraphone
    ("bass", 38, 2, bass),        # GM 39 Synth Bass 1 (played soft)
], BPM)

mix = (mix_notes(pad, BPM, LOOP_S, "pad")
       + mix_notes(bass, BPM, LOOP_S, "bass")
       + echo(mix_notes(bells, BPM, LOOP_S, "bell"), 0.75, 0.45, 0.55))
mix = lowpass(np.concatenate([mix, mix]), 4200)[len(mix):]  # circular, so the seam is clean
save_wav(f"{OUT}/sant_os_ambient_morning_ledger_loop.wav", mix, peak=0.6)


# ------------------------------------------------- Old Hundredth, ambient ----
# Tune: Louis Bourgeois, Genevan Psalter 1551 (public domain). Arrangement and
# harmony here are original. Set in D major so the button sounds still fit.
# Each line: long note, six short, long note, then a two-beat breath.
# 40 BPM, 4 lines x 12 beats = 48 beats = 72 s loop.
syn.PAD_ATTACK = 0.9
BPM2 = 30
T = 7  # transpose from G major to D major
L, S = 2, 1  # long and short note lengths in beats
hymn = [  # (melody note in G, chord root in G, chord quality)
    [(67, 'G', ''), (67, 'E', 'm'), (66, 'D', ''), (64, 'C', ''), (62, 'G', ''), (67, 'E', 'm'), (69, 'D', ''), (71, 'G', '')],
    [(71, 'G', ''), (71, 'E', 'm'), (71, 'G', ''), (69, 'D', ''), (67, 'E', 'm'), (72, 'C', ''), (71, 'G', ''), (69, 'D', 'sus')],
    [(67, 'G', ''), (69, 'D', ''), (71, 'G', ''), (69, 'D', ''), (67, 'C', ''), (64, 'A', 'm'), (66, 'D', ''), (67, 'G', '')],
    [(74, 'G', ''), (71, 'E', 'm'), (67, 'C', ''), (69, 'D', ''), (72, 'A', 'm'), (71, 'G', ''), (69, 'D', ''), (67, 'G', '')],
]
ROOT = {'G': 43, 'A': 45, 'C': 48, 'D': 50, 'E': 52}
def chord(root, q):
    r = ROOT[root] + T  # bass note
    third = 3 if q == 'm' else (5 if q == 'sus' else 4)
    # open voicing: root, fifth, add9 colour, third an octave up
    return r, [r + 12, r + 19, r + 26, r + 24 + third]
mel, lead, pad2, bass2 = [], [], [], []
beat = 0.0
for li, line in enumerate(hymn):
    for i, (m, root, q) in enumerate(line):
        d = L if i in (0, 7) else S
        hold = d + (3 if i == 7 else 0)  # last chord rings through the breath
        b, voicing = chord(root, q)
        mel.append((beat, d, m + T, 84 if i in (0, 7) else 74))
        lead.append((beat, d * 0.95, m + T - 12, 70))
        bass2.append((beat, hold, b, 66))
        for k, n in enumerate(voicing):
            pad2.append((beat + k * 0.04, hold, n, 54 - k * 4))
        beat += d
    beat += 3
LOOP2 = beat * 60 / BPM2

write_midi(f"{OUT}/sant_os_ambient.mid", [
    ("melody bells", 11, 0, mel),     # GM 12 Vibraphone
    ("pad", 89, 2, pad2),             # GM 90 Warm pad
    ("bass", 38, 3, bass2),
], BPM2)
mix2 = (mix_notes(pad2, BPM2, LOOP2, "pad") * 0.8
        + mix_notes(bass2, BPM2, LOOP2, "bass") * 0.8
        + echo(mix_notes(mel, BPM2, LOOP2, "bell"), 1.1, 0.25, 0.3))
mix2 = lowpass(np.concatenate([mix2, mix2]), 3800)[len(mix2):]
save_wav(f"{OUT}/sant_os_ambient_loop.wav", mix2, peak=0.6)
save_wav(f"{OUT}/sant_os_ambient_preview_2x.wav", np.concatenate([mix2, mix2]), peak=0.6)
print("old hundredth loop seconds", LOOP2)
import json
json.dump({"key": "old_hundredth", "title": "Old Hundredth", "bpm": BPM2, "beats": beat, "pad_attack": syn.PAD_ATTACK,
           "pad_w": 0.8, "bass_w": 0.8, "cutoff": 3800, "gain": 0.6 / float(np.max(np.abs(mix2))),
           "pad": pad2, "bass": bass2, "bell": mel}, open(f"{OUT}/piece_old_hundredth.json", "w"))

# --------------------------------------------------------- button sfx ----
import sant_os_sfx
sfx = {name: sant_os_sfx.render(name) for name in sant_os_sfx.SFX}
for name, sig in sfx.items():
    save_wav(f"{OUT}/sfx_{name}.wav", sig, peak=sant_os_sfx.SFX[name][0])

# A MIDI sheet of the pitched sfx parts, one per beat-pair, for reference/editing.
sfx_notes = []
plan = [("dpad", [(0, .05, 93)]), ("a", [(0, .1, 86), (.1, .2, 93)]), ("b", [(0, .1, 81), (.1, .2, 74)]),
        ("x", [(0, .2, 78)]), ("y", [(0, .4, 88)]), ("l1", [(0, .15, 86)]), ("r1", [(0, .15, 79)]),
        ("l2", [(0, .15, 81), (.15, .4, 62)]), ("r2", [(0, .15, 74), (.15, .4, 86)]),
        ("start", [(0, .15, 74), (.13, .15, 78), (.26, .4, 81)]), ("select", [(0, .05, 90), (.13, .05, 90)]),
        ("menu", [(0, .8, 74), (0, .8, 81), (0, .8, 88)])]
for i, (_, ns) in enumerate(plan):
    for o, d, n in ns:
        sfx_notes.append((i * 2 + o, d, n, 100))
write_midi(f"{OUT}/sant_os_button_sounds.mid", [("buttons", 11, 0, sfx_notes)], 120)

# Audition reel: every sfx in order with gaps.
reel = np.concatenate([np.concatenate([s / (np.max(np.abs(s)) + 1e-9) * 0.55, np.zeros(int(SR * .6))])
                       for s in sfx.values()])
save_wav(f"{OUT}/sfx_all_in_order.wav", reel, peak=0.55)
print("done", list(sfx))
