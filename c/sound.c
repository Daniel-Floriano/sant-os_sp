/* sound.c: button sounds and background music, with no libraries linked in.
 *
 * The button sounds are rendered once at start from the parts in sound_data.h. The music is
 * played live by a small synth (pad, bass and bell voices, an echo on the bell, a gentle
 * low-pass), from the note tables in sound_data.h: a few kilobytes instead of a recording.
 * tools/sounds/ has the Python that wrote those tables and renders the same sounds as previews.
 *
 * Output goes through ALSA's "default" device, with libasound opened by dlopen() when sound is
 * first needed: $SANT_ALSA_LIB if set, else libasound.so.2 from the usual places, else the one the
 * image gives games (nix-ld's library folder, there when nixos/games.nix is on).
 * With no libasound, Sant OS stays silent. A thread mixes 256 frames at a time; when nothing is
 * playing it stops the device and sleeps. */
#include <dlfcn.h>
#include <math.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "sant_os.h"
#include "sound_data.h"

#define SR 22050
#define BLOCK 256
#define NVOICE 64
#define TAB 2048
#define ECHO_D ((int)(1.1 * SR))

/* ---- the synth ---- */
static float SINT[TAB + 1];
static inline float tsin(float cyc)                        /* sin(2*pi*cyc) from the table */
{
    cyc -= floorf(cyc);
    float x = cyc * TAB; int i = (int)x; float fr = x - i;
    return SINT[i] + (SINT[i + 1] - SINT[i]) * fr;
}

typedef struct { int on, kind; float f, held, rel, vel, t, ph[12], inc[12], e1, e2, e3; } voice;
typedef struct {
    const spiece *p; long pos, len; int next;
    voice v[NVOICE];
    float *echo; int ei; float lp, lpa;
} synth;

static const float DET[3] = { -0.11f, 0.0f, 0.13f }, DAMP[3] = { 1.0f, 0.8f, 1.0f };
static const float HAMP[4] = { 1.0f, 0.35f, 0.15f, 0.06f };

static float midi_hz(int n) { return 440.0f * powf(2.0f, (n - 69) / 12.0f); }

static void voice_start(synth *s, const snote *n)
{
    voice *v = NULL;
    for (int i = 0; i < NVOICE && !v; i++) if (!s->v[i].on) v = &s->v[i];
    if (!v) return;                                        /* full: drop the note */
    memset(v, 0, sizeof *v);
    v->on = 1; v->kind = n->kind; v->f = midi_hz(n->note); v->vel = n->vel / 127.0f; v->t = 0;
    v->held = n->dur * 60.0f / s->p->bpm;
    if (v->kind == 0) {                                    /* pad: 3 detuned voices x 4 harmonics */
        v->rel = 3.0f;
        for (int d = 0; d < 3; d++)
            for (int h = 0; h < 4; h++) {
                float ff = v->f * powf(2.0f, DET[d] / 12.0f) * (h + 1);
                v->inc[d * 4 + h] = ff / SR;
                v->ph[d * 4 + h] = (h + 1) * DET[d] * 7.0f / (2.0f * (float)M_PI);
            }
    } else if (v->kind == 1) {                             /* bass: sine and its octave */
        v->rel = 2.0f; v->inc[0] = v->f / SR; v->inc[1] = 2 * v->f / SR;
    } else {                                               /* bell: two-operator FM plus a partial */
        v->rel = 4.0f; v->inc[0] = v->f / SR; v->inc[1] = 3.5f * v->f / SR; v->inc[2] = 2.01f * v->f / SR;
        v->e1 = v->e2 = v->e3 = 1.0f;
    }
}

static float adsr(float t, float held, float a, float d, float s, float r)
{
    float e;
    if (t >= held) {
        float eh = held < a ? held / a : held < a + d ? 1 - (1 - s) * (held - a) / d : s;
        e = 1 - (t - held) / r; return e > 0 ? e * eh : 0;
    }
    return t < a ? t / a : t < a + d ? 1 - (1 - s) * (t - a) / d : s;
}

static float voice_next(voice *v, float pad_attack)
{
    float out = 0, t = v->t;
    if (v->kind == 0) {
        for (int i = 0; i < 12; i++) { out += DAMP[i / 4] * HAMP[i % 4] * tsin(v->ph[i]); v->ph[i] += v->inc[i]; if (v->ph[i] > 1) v->ph[i] -= 1; }
        out *= (0.85f + 0.15f * tsin(0.11f * t + v->f / (2.0f * (float)M_PI)));
        out *= adsr(t, v->held, pad_attack, 1.0f, 0.8f, v->rel) * v->vel * 0.05f;
    } else if (v->kind == 1) {
        out = tsin(v->ph[0]) + 0.2f * tsin(v->ph[1]);
        for (int i = 0; i < 2; i++) { v->ph[i] += v->inc[i]; if (v->ph[i] > 1) v->ph[i] -= 1; }
        out *= adsr(t, v->held, 1.5f, 1.0f, 0.7f, v->rel) * v->vel * 0.22f;
    } else {
        float mod = tsin(v->ph[1]) * 1.2f * v->e3;
        out = tsin(v->ph[0] + mod / (2.0f * (float)M_PI)) + 0.25f * tsin(v->ph[2]) * v->e2;
        for (int i = 0; i < 3; i++) { v->ph[i] += v->inc[i]; if (v->ph[i] > 1) v->ph[i] -= 1; }
        out *= v->e1 * (t < 0.004f ? t / 0.004f : 1) * v->vel * 0.16f;
        v->e1 *= 0.99995011f; v->e2 *= 0.99990930f; v->e3 *= 0.99986396f;  /* exp(-1.1, -2, -3 per s) */
    }
    v->t += 1.0f / SR;
    if (v->t >= v->held + v->rel) v->on = 0;
    return out;
}

static void synth_reset(synth *s, const spiece *p)
{
    float *e = s->echo;
    memset(s, 0, sizeof *s);
    s->echo = e; if (s->echo) memset(s->echo, 0, sizeof(float) * ECHO_D);
    s->p = p;
    if (p) {
        s->len = (long)(p->beats * 60.0f / p->bpm * SR);
        s->lpa = expf(-2.0f * (float)M_PI * p->cutoff / SR);
    }
}

static float synth_next(synth *s)
{
    const spiece *p = s->p;
    while (s->next < p->nn && (long)(p->n[s->next].start * 60.0f / p->bpm * SR) <= s->pos) voice_start(s, &p->n[s->next++]);
    if (++s->pos >= s->len) { s->pos = 0; s->next = 0; }
    float pad = 0, bass = 0, bell = 0;
    for (int i = 0; i < NVOICE; i++) {
        voice *v = &s->v[i];
        if (!v->on) continue;
        float x = voice_next(v, p->pad_attack);
        if (v->kind == 0) pad += x; else if (v->kind == 1) bass += x; else bell += x;
    }
    float y = bell + 0.25f * s->echo[s->ei];               /* echo: 1.1 s, feedback 0.25, mix 0.3 */
    s->echo[s->ei] = y; if (++s->ei >= ECHO_D) s->ei = 0;
    float x = pad * p->pad_w + bass * p->bass_w + bell * 0.7f + y * 0.3f;
    s->lp = (1 - s->lpa) * x + s->lpa * s->lp;
    return s->lp * p->gain;
}

/* ---- button sounds: rendered once ---- */
static float *SBUF[NSFX]; static int SLEN[NSFX];

static void sfx_render(void)
{
    for (int i = 0; i < NSFX; i++) {
        const ssfx *x = &SFX[i]; int n = 0;
        for (int j = 0; j < x->np; j++) { int e = (int)(x->p[j].at / 1000 * SR) + (int)(x->p[j].ms / 1000 * SR); if (e > n) n = e; }
        float *b = calloc(n ? n : 1, sizeof *b);
        unsigned seed = 7;
        for (int j = 0; j < x->np; j++) {
            const spart *q = &x->p[j];
            int o = (int)(q->at / 1000 * SR), m = (int)(q->ms / 1000 * SR);
            float ph = 0, lp = 0, a = expf(-2.0f * (float)M_PI * q->cutoff / SR);
            for (int k = 0; k < m; k++) {
                float t = (float)k / SR, s;
                if (q->noise) {
                    seed = seed * 1664525u + 1013904223u;
                    lp = (1 - a) * ((seed >> 8) / 8388608.0f - 1.0f) + a * lp;
                    s = lp * expf(-t * q->decay);
                } else {
                    float fr = q->f_end > 0 ? q->f * powf(q->f_end / q->f, t / ((m - 1) / (float)SR)) : q->f;
                    ph += 2.0f * (float)M_PI * fr / SR;
                    float p2 = q->f_end > 0 ? ph : 2.0f * (float)M_PI * q->f * t;
                    if (q->fm > 0) p2 += q->fm * sinf(2 * p2) * expf(-t * q->decay * 0.5f);
                    s = q->shape == 1 ? 2.0f / (float)M_PI * asinf(sinf(p2))
                      : q->shape == 2 ? sinf(p2) + sinf(3 * p2) / 5 + sinf(5 * p2) / 12 : sinf(p2);
                    float fade = (m - k) / (SR * 0.004f);
                    s *= expf(-t * q->decay) * (t < 0.002f ? t / 0.002f : 1) * (fade < 1 ? fade : 1);
                }
                b[o + k] += s * q->vol;
            }
        }
        for (int k = 0; k < n; k++) b[k] *= x->gain;
        SBUF[i] = b; SLEN[i] = n;
    }
}

/* ---- the player ---- */
static pthread_mutex_t MU = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t CV = PTHREAD_COND_INITIALIZER;
static synth SY;
static int MUSIC = -1, SFX_ON = 1, VOL = 6, PAUSED, STARTED, BROKEN;
static int SPOS[NSFX];                                    /* play position, or -1 */
static float MG, MT;                                      /* music gain and its target, for fades */
#define NOWANT (-99)
static int WANT = NOWANT;                                 /* piece to switch to once faded out */

static long SEEK = -1;                                     /* resume the first piece here (samples) */

/* Jump into the piece at pos: notes that start from there on play; the ones already sounding are
 * skipped, and the pad's slow attack fades the music in. */
static void synth_seek(synth *s, long pos)
{
    if (!s->p || s->len <= 0) return;
    pos %= s->len;
    s->pos = pos; s->next = 0;
    while (s->next < s->p->nn && (long)(s->p->n[s->next].start * 60.0f / s->p->bpm * SR) < pos) s->next++;
}

static void *LIB, *PCM;
static int (*p_open)(void **, const char *, int, int);
static int (*p_set)(void *, int, int, unsigned, unsigned, int, unsigned);
static long (*p_writei)(void *, const void *, unsigned long);
static int (*p_recover)(void *, int, int), (*p_drop)(void *), (*p_prepare)(void *), (*p_close)(void *);

static void quiet_alsa(const char *f, int l, const char *fn, int e, const char *fmt, ...) { (void)f; (void)l; (void)fn; (void)e; (void)fmt; }

static int alsa_load(void)
{
    if (LIB) return 1;
    const char *e = getenv("SANT_ALSA_LIB");
    const char *cand[] = { e && *e ? e : "libasound.so.2", "/run/current-system/sw/share/nix-ld/lib/libasound.so.2" };
    for (int i = 0; i < 2 && !LIB; i++) LIB = dlopen(cand[i], RTLD_NOW | RTLD_LOCAL);
    if (!LIB) return 0;
    p_open = dlsym(LIB, "snd_pcm_open"); p_set = dlsym(LIB, "snd_pcm_set_params");
    p_writei = dlsym(LIB, "snd_pcm_writei"); p_recover = dlsym(LIB, "snd_pcm_recover");
    p_drop = dlsym(LIB, "snd_pcm_drop"); p_prepare = dlsym(LIB, "snd_pcm_prepare"); p_close = dlsym(LIB, "snd_pcm_close");
    int (*seth)(void *) = dlsym(LIB, "snd_lib_error_set_handler");
    if (seth) seth((void *)quiet_alsa);                   /* keep ALSA's messages off the screen */
    if (!p_open || !p_set || !p_writei || !p_recover || !p_drop || !p_prepare || !p_close) { dlclose(LIB); LIB = NULL; return 0; }
    return 1;
}

static int busy(void)                                      /* with MU held */
{
    if (PAUSED) return 0;
    if (MUSIC >= 0 || MG > 0 || WANT != NOWANT) return 1;
    for (int i = 0; i < NSFX; i++) if (SPOS[i] >= 0) return 1;
    return 0;
}

/* mix one block; with MU held */
static void mix(short *out, int n)
{
    float master = VOL * VOL / 100.0f;
    for (int k = 0; k < n; k++) {
        float x = 0;
        if (MG < MT) MG = MG + 0.0005f > MT ? MT : MG + 0.0005f;
        else if (MG > MT) MG = MG - 0.0005f < MT ? MT : MG - 0.0005f;
        if (MG <= 0 && WANT != NOWANT) { MUSIC = WANT; WANT = NOWANT; synth_reset(&SY, MUSIC >= 0 ? &PIECES[MUSIC] : NULL); MT = MUSIC >= 0; }
        if (SY.p && MG > 0) x += synth_next(&SY) * MG * 0.8f;
        for (int i = 0; i < NSFX; i++)
            if (SPOS[i] >= 0) { x += SBUF[i][SPOS[i]++]; if (SPOS[i] >= SLEN[i]) SPOS[i] = -1; }
        x *= master;
        out[k] = (short)(x > 1 ? 32767 : x < -1 ? -32767 : x * 32767);
    }
}

static void *player(void *arg)
{
    (void)arg;
    short buf[BLOCK];
    for (;;) {
        pthread_mutex_lock(&MU);
        while (!busy()) {
            if (PCM) { if (PAUSED) { p_close(PCM); PCM = NULL; } else p_drop(PCM); }
            pthread_cond_wait(&CV, &MU);
            if (PCM) p_prepare(PCM);
        }
        if (!PCM) {
            static int tries;
            if (p_open(&PCM, "default", 0, 0) < 0 || p_set(PCM, 2 /* S16_LE */, 3 /* RW interleaved */, 1, SR, 1, 60000) < 0) {
                if (PCM) p_close(PCM);
                PCM = NULL;
                /* Busy, as while the Sant OS before a text-size change still holds it: try again
                 * for up to 8 s, keeping the music's place, before giving up. */
                if (++tries < 80) {
                    pthread_mutex_unlock(&MU);
                    struct timespec ts = { 0, 100 * 1000000L }; nanosleep(&ts, NULL);
                    pthread_mutex_lock(&MU);
                    if (SY.p && MUSIC >= 0) { SY.pos += SR / 10; if (SY.pos >= SY.len) SY.pos -= SY.len; synth_seek(&SY, SY.pos); }
                    for (int i = 0; i < NSFX; i++) SPOS[i] = -1;   /* a click that waited would come late */
                    pthread_mutex_unlock(&MU);
                    continue;
                }
                BROKEN = 1;                                /* no device: stay silent from now on */
                for (int i = 0; i < NSFX; i++) SPOS[i] = -1;
                MUSIC = -1; MT = MG = 0;
                pthread_mutex_unlock(&MU);
                return NULL;
            }
            tries = 0;
        }
        mix(buf, BLOCK);
        void *pcm = PCM;
        pthread_mutex_unlock(&MU);
        long w = p_writei(pcm, buf, BLOCK);
        if (w < 0) p_recover(pcm, (int)w, 1);
    }
    return NULL;
}

static void start(void)                                    /* with MU held */
{
    if (STARTED || BROKEN) return;
    STARTED = 1;
    if (!alsa_load()) { BROKEN = 1; return; }
    if (!SY.echo) SY.echo = calloc(ECHO_D, sizeof(float));
    sigset_t all, old; sigfillset(&all);
    pthread_sigmask(SIG_BLOCK, &all, &old);                /* signals stay with the main thread */
    pthread_t th;
    if (pthread_create(&th, NULL, player, NULL)) BROKEN = 1; else pthread_detach(th);
    pthread_sigmask(SIG_SETMASK, &old, NULL);
}

static void engine_init(void)
{
    static int done;
    if (done) return;
    done = 1;
    for (int i = 0; i <= TAB; i++) SINT[i] = sinf(2.0f * (float)M_PI * i / TAB);
    for (int i = 0; i < NSFX; i++) SPOS[i] = -1;
    sfx_render();
}

/* ---- what the rest of Sant OS calls ---- */
int sound_pieces(void) { return NPIECES; }
const char *sound_piece_key(int i) { return PIECES[i].key; }
const char *sound_piece_title(int i) { return PIECES[i].title; }

void sound_apply(int sfx_on, int music, int vol)
{
    engine_init();
    pthread_mutex_lock(&MU);
    SFX_ON = sfx_on; VOL = vol < 0 ? 0 : vol > 10 ? 10 : vol;
    if (music >= NPIECES) music = -1;
    if (music != (WANT != NOWANT ? WANT : MUSIC)) {
        if (MG > 0) { WANT = music; MT = 0; }              /* fade out, then switch */
        else {
            MUSIC = music; WANT = NOWANT; synth_reset(&SY, music >= 0 ? &PIECES[music] : NULL); MT = music >= 0;
            if (SEEK >= 0 && music >= 0) synth_seek(&SY, SEEK);
        }
        SEEK = -1;
    }
    if ((MUSIC >= 0 || WANT >= 0) && VOL > 0) start();
    pthread_cond_signal(&CV);
    pthread_mutex_unlock(&MU);
}

void sound_key(int k)
{
    static const signed char MAP[] = { [K_UP] = 0, [K_DOWN] = 0, [K_LEFT] = 0, [K_RIGHT] = 0, [K_ENTER] = 1, [K_BACK] = 2,
        [K_X] = 3, [K_Y] = 4, [K_PGUP] = 5, [K_PGDN] = 6, [K_L2] = 7, [K_R2] = 8, [K_START] = 9, [K_SELECT] = 10, [K_MENU] = 11, [K_QUIT] = -1 };
    if (k <= K_NONE || k >= (int)sizeof MAP || MAP[k] < 0) return;
    engine_init();
    pthread_mutex_lock(&MU);
    if (SFX_ON && VOL > 0 && !PAUSED) { start(); if (!BROKEN) { SPOS[(int)MAP[k]] = 0; pthread_cond_signal(&CV); } }
    pthread_mutex_unlock(&MU);
}

/* The music's place, for the next Sant OS to carry on from (text-size change). -1: no music. */
long sound_music_pos(void)
{
    pthread_mutex_lock(&MU);
    long p = MUSIC >= 0 && SY.p ? SY.pos : -1;
    pthread_mutex_unlock(&MU);
    return p;
}
void sound_music_seek(long pos) { pthread_mutex_lock(&MU); SEEK = pos; pthread_mutex_unlock(&MU); }

void sound_pause(int on)                                   /* a game is running: let go of the device */
{
    pthread_mutex_lock(&MU);
    PAUSED = on;
    if (on) for (int i = 0; i < NSFX; i++) SPOS[i] = -1;
    pthread_cond_signal(&CV);
    pthread_mutex_unlock(&MU);
}

/* sant_os --soundtest out.wav: the music (first piece, 30 s by default) then every button sound,
 * rendered with no device, to compare with the previews from tools/sounds/. */
int sound_test(const char *path, int piece, int secs)
{
    engine_init();
    synth s = { 0 }; s.echo = calloc(ECHO_D, sizeof(float));
    synth_reset(&s, &PIECES[piece < 0 || piece >= NPIECES ? 0 : piece]);
    long n = (long)secs * SR, tot = n;
    for (int i = 0; i < NSFX; i++) tot += SLEN[i] + SR / 2;
    short *pcm = calloc(tot, sizeof *pcm); long at = 0;
    for (long k = 0; k < n; k++) { float x = synth_next(&s); pcm[at++] = (short)(x > 1 ? 32767 : x < -1 ? -32767 : x * 32767); }
    for (int i = 0; i < NSFX; i++) {
        for (int k = 0; k < SLEN[i]; k++) pcm[at++] = (short)(SBUF[i][k] * 32767);
        at += SR / 2;
    }
    FILE *f = fopen(path, "wb");
    if (!f) return 1;
    unsigned data = (unsigned)(tot * 2), v;
    fwrite("RIFF", 1, 4, f); v = 36 + data; fwrite(&v, 4, 1, f); fwrite("WAVEfmt ", 1, 8, f);
    unsigned short h[2] = { 1, 1 }; v = 16; fwrite(&v, 4, 1, f); fwrite(h, 2, 2, f);
    v = SR; fwrite(&v, 4, 1, f); v = SR * 2; fwrite(&v, 4, 1, f); h[0] = 2; h[1] = 16; fwrite(h, 2, 2, f);
    fwrite("data", 1, 4, f); fwrite(&data, 4, 1, f); fwrite(pcm, 2, tot, f);
    fclose(f); free(pcm); free(s.echo);
    return 0;
}
