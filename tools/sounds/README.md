# sant_os sounds

The button sounds and the background music of Sant OS, and the scripts that make them.

- `sant_os_sfx.py`: the button sounds, as data (one list of tones and noise ticks per button).
- `compose.py`: renders previews of every sound and the Old Hundredth arrangement (WAV and MIDI).
- `chorales.py`: ambient arrangements of public-domain chorale tunes from Bach's four-part settings
  (needs `pip install music21`).
- `export_sound_data.py`: writes `c/sound_data.h` and `rust/src/sound_data.rs`, the tables the
  apps play from. The apps synthesize everything live, so the image holds no audio files.

```
python3 compose.py out && python3 chorales.py out && python3 export_sound_data.py out
```

Check the apps against the previews: `sant_os --soundtest out.wav [piece] [seconds]` renders the
music, then every button sound, without a sound device.

Tunes: Old Hundredth (Louis Bourgeois, 1551) and A Mighty Fortress (Martin Luther, 1529), both public domain.
The Old Hundredth harmony is original. A Mighty Fortress follows Bach's setting (BWV 80.8), which is also public domain.
