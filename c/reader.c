/* reader.c: reading books and notes inside Sant OS. Three screens share one open book:
 *   the reader     wrapped paragraphs, a page at a time
 *   the contents   the book's table of contents; Enter jumps there
 *   focus mode     one word at a time (after fltrdr): the word's pivot letter stays in one
 *                  column, bold and underlined, between two guide rules marked ┬ and ┴
 * Your place (part, paragraph, focus speed) is saved when you leave. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "sant_os.h"

static book *B;
static char *FILE_;                                        /* the open file */
static place P;                                            /* part, paragraph, wpm */

/* the current part, wrapped */
static strlist L; static int *LB; static unsigned char *LA; static int TW, TOP, WRAPPED_W = -1, WRAPPED_CH = -1;

static int rows(void) { int r = H - 7; return r < 1 ? 1 : r; }
static int text_width(void) { int w = W - 8; return w > 72 ? 72 : w < 10 ? 10 : w; }

static void unwrap(void) { sl_free(&L); free(LB); free(LA); LB = NULL; LA = NULL; WRAPPED_CH = -1; }

static void wrap_part(void)
{
    TW = text_width();
    if (WRAPPED_W == TW && WRAPPED_CH == P.chapter) return;
    unwrap();
    book_load_chapter(B, P.chapter);
    chapter *c = &B->ch[P.chapter];
    int cap = 0;
    for (int b = 0; b < c->nb; b++) {
        strlist w = { 0 };
        wrap_text(c->b[b].text, TW, &w);
        for (int i = 0; i <= w.n; i++) {                   /* the paragraph, then one blank line */
            if (i == w.n && b == c->nb - 1) break;
            sl_push(&L, i < w.n ? w.v[i] : xstrdup(""));
            if (L.n > cap) { cap = L.cap; LB = xrealloc(LB, sizeof *LB * (size_t)cap); LA = xrealloc(LA, (size_t)cap); }
            LB[L.n - 1] = b; LA[L.n - 1] = c->b[b].heading && i < w.n ? A_BOLD : 0;
        }
        free(w.v);                                         /* the strings moved into L */
    }
    WRAPPED_W = TW; WRAPPED_CH = P.chapter;
}

static int max_top(void) { int m = L.n - rows(); return m < 0 ? 0 : m; }

static void seek_blk(int blk)
{
    wrap_part();
    TOP = 0;
    for (int i = 0; i < L.n; i++) if (LB[i] >= blk) { TOP = i; break; }
    if (TOP > max_top()) TOP = max_top();
}

static void free_words(void);
static void save(void)
{
    if (!B || !L.n) return;
    P.blk = LB[TOP < L.n ? TOP : L.n - 1];
    state_set(FS.root, FILE_, P);
}

static const char *part_title(int i)
{
    static char t[32];
    if (B->ch[i].title) return B->ch[i].title;
    snprintf(t, sizeof t, "Part %d", i + 1);
    return t;
}

int reader_open(const char *file, int kind)
{
    reader_close();
    book *b = kind == T_BOOK ? book_open(file, 0) : text_open(file);
    if (b->err) { snprintf(MSG, sizeof MSG, "%s", b->err); book_free(b); return -1; }
    B = b; FILE_ = xstrdup(file);
    P = state_get(FS.root, file);
    if (P.chapter >= B->nch) P.chapter = 0, P.blk = 0;
    WRAPPED_W = -1;
    seek_blk(P.blk);
    return 0;
}

void reader_close(void)
{
    if (!B) return;
    save();
    unwrap();
    free_words();
    book_free(B); B = NULL;
    free(FILE_); FILE_ = NULL;
}

static void go_part(int ch, int blk, int at_end)
{
    save();
    P.chapter = ch;
    WRAPPED_W = -1;
    seek_blk(blk);
    if (at_end) TOP = max_top();
    save();
}

static void draw_top(const char *right)
{
    int rw = right ? str_width(right) : 0;
    char *t = str_clip(B->title, W - 8 - rw - 2);
    scr_put(3, 3, t, A_BOLD); free(t);
    if (right) scr_put(3, W - 3 - rw, right, A_DIM);
}

/* ---------- focus mode ---------- */
typedef struct { char *w; int blk; } word;
static word *WD; static int NW, WI, PLAYING, WDCH = -1;
static long long DUE;

static void free_words(void) { for (int i = 0; i < NW; i++) free(WD[i].w); free(WD); WD = NULL; NW = 0; WDCH = -1; }

static void load_words(void)
{
    free_words();
    book_load_chapter(B, P.chapter);
    chapter *c = &B->ch[P.chapter];
    int cap = 0;
    for (int b = 0; b < c->nb; b++)
        for (const char *p = c->b[b].text; *p; ) {
            while (*p == ' ') p++;
            if (!*p) break;
            const char *e = p; while (*e && *e != ' ') e++;
            if (NW == cap) { cap = cap ? cap * 2 : 1024; WD = xrealloc(WD, sizeof *WD * (size_t)cap); }
            WD[NW++] = (word){ xstrndup(p, (size_t)(e - p)), b };
            p = e;
        }
    WDCH = P.chapter;
}

static int is_letter(uint32_t c) { return (c >= '0' && c <= '9') || (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || c >= 0xc0; }

/* The pivot letter: about a third of the way into the word (the letters, not the punctuation). */
static int pivot_of(const char *w, int *nchars)
{
    uint32_t cs[256]; int n = 0;
    for (const char *p = w; *p && n < 256; ) { p += utf8_decode(p, &cs[n]); n++; }
    *nchars = n;
    int a = 0, z = n;
    while (a < n && !is_letter(cs[a])) a++;
    while (z > a && !is_letter(cs[z - 1])) z--;
    int len = z - a;
    if (len <= 0) return n / 2;
    int k = len <= 1 ? 0 : len <= 5 ? 1 : len <= 9 ? 2 : len <= 13 ? 3 : 4;
    return a + k;
}

static long word_ms(const word *w, int last_in_par)
{
    long ms = 60000L / (P.wpm > 0 ? P.wpm : 250);
    size_t n = strlen(w->w);
    const char *e = w->w + n;
    for (;;) {                                             /* look past closing quotes and brackets */
        if (e > w->w && strchr("\"')]}", e[-1])) { e--; continue; }
        if (e - w->w >= 3 && (unsigned char)e[-3] == 0xe2 && (unsigned char)e[-2] == 0x80 &&
            ((unsigned char)e[-1] == 0x9d || (unsigned char)e[-1] == 0x99)) { e -= 3; continue; }   /* ” ’ */
        break;
    }
    char last = e > w->w ? e[-1] : 0;
    if (last_in_par) ms = ms * 5 / 2;
    else if (last == '.' || last == '!' || last == '?') ms *= 2;
    else if (last == ',' || last == ';' || last == ':' || (e - w->w >= 3 && (unsigned char)e[-3] == 0xe2 && (unsigned char)e[-1] == 0x94)) ms = ms * 3 / 2;
    if (str_chars(w->w) > 8) ms = ms * 5 / 4;
    return ms;
}

static void focus_start(void)
{
    if (WDCH != P.chapter) load_words();
    int blk = L.n ? LB[TOP] : 0;
    WI = 0;
    for (int i = 0; i < NW; i++) if (WD[i].blk >= blk) { WI = i; break; }
    PLAYING = 1;
    DUE = now_ms() + 600;                                  /* a moment to find the word first */
    VIEW = V_FOCUS;
}

static void focus_leave(void)
{
    PLAYING = 0;
    if (NW) seek_blk(WD[WI].blk);
    save();
    VIEW = V_READER;
}

long reader_due_ms(void)
{
    if (VIEW != V_FOCUS || !PLAYING) return -1;
    long long d = DUE - now_ms();
    return d < 0 ? 0 : (long)d;
}

static void focus_step(void)
{
    if (WI + 1 < NW) { WI++; return; }
    if (P.chapter + 1 < B->nch) {                          /* on to the next part */
        P.chapter++; load_words(); WI = 0;
        if (!NW) PLAYING = 0;
        return;
    }
    PLAYING = 0;
    snprintf(MSG, sizeof MSG, "The end.");
}

void reader_tick(void)
{
    if (VIEW != V_FOCUS || !PLAYING || !NW) return;
    long long now = now_ms();
    if (now < DUE) return;
    focus_step();
    if (NW) DUE = now + word_ms(&WD[WI], WI + 1 >= NW || WD[WI + 1].blk != WD[WI].blk);
}

/* Focus mode has three views, cycled with Y: the word alone; the word with the rest of its sentence
 * below; the whole page of text with the word marked as it moves. */
enum { FV_WORD, FV_SENTENCE, FV_PAGE };
static int FVIEW, PAGE0;

static int ends_sentence(const char *w)
{
    size_t n = strlen(w);
    while (n && strchr("\"')]}", w[n - 1])) n--;
    while (n >= 3 && (unsigned char)w[n - 3] == 0xe2 && (unsigned char)w[n - 2] == 0x80) n -= 3;   /* ” ’ */
    return n && strchr(".!?", w[n - 1]);
}

static int sentence_start(int i)
{
    while (i > 0 && WD[i - 1].blk == WD[i].blk && !ends_sentence(WD[i - 1].w)) i--;
    return i;
}

/* Lays out words from..to (inclusive) in rows y0..y1, x0 + width tw, a blank line between
 * paragraphs; the current word reversed. Returns the last word that fit. */
static int lay_words(int from, int to, int y0, int y1, int x0, int tw, int others)
{
    int y = y0, x = 0, last = from - 1;
    for (int i = from; i <= to && i < NW; i++) {
        if (i > from && WD[i].blk != WD[i - 1].blk) { y += 2; x = 0; }
        int w = str_width(WD[i].w);
        if (x && x + 1 + w > tw) { y++; x = 0; }
        if (y > y1) break;
        if (x) x++;
        scr_put(y, x0 + x, WD[i].w, i == WI ? A_REV | A_BOLD : others);
        x += w; last = i;
    }
    return last;
}

static void draw_focus(void)
{
    char right[64];
    snprintf(right, sizeof right, "part %d of %d", P.chapter + 1, B->nch);
    draw_top(right);
    char *ct = str_clip(part_title(P.chapter), W - 6);
    scr_put(4, 3, ct, A_DIM); free(ct);
    int tw = text_width(), x0 = (W - tw) / 2;
    if (FVIEW == FV_PAGE && NW) {
        if (WI < PAGE0 || PAGE0 >= NW) PAGE0 = WI;
        if (lay_words(PAGE0, NW - 1, 6, H - 4, x0, tw, 0) < WI) {   /* the word ran off the page: turn it */
            PAGE0 = sentence_start(WI);
            scr_clear(); draw_frame(); draw_top(right);
            ct = str_clip(part_title(P.chapter), W - 6); scr_put(4, 3, ct, A_DIM); free(ct);
            lay_words(PAGE0, NW - 1, 6, H - 4, x0, tw, 0);
        }
    } else {
        int cy = FVIEW == FV_SENTENCE ? 5 + (H - 8) / 4 : H / 2, px = W / 2 - 2;
        if (cy - 2 < 5) cy = 7;
        scr_fill(cy - 2, x0, "─", tw, A_DIM); scr_put(cy - 2, px, "┬", A_DIM);
        scr_fill(cy + 2, x0, "─", tw, A_DIM); scr_put(cy + 2, px, "┴", A_DIM);
        if (NW) {
            const char *w = WD[WI].w;
            int n, pv = pivot_of(w, &n), x = px - pv, i = 0;
            for (const char *p = w; *p; i++) {
                uint32_t c; size_t k = utf8_decode(p, &c);
                char one[8]; memcpy(one, p, k); one[k] = 0;
                scr_put(cy, x + i, one, i == pv ? A_BOLD | A_UNDER : 0);
                p += k;
            }
            if (FVIEW == FV_SENTENCE) {                    /* the whole sentence the word is in */
                int a = sentence_start(WI), z = WI;
                while (z + 1 < NW && WD[z + 1].blk == WD[WI].blk && !ends_sentence(WD[z].w)) z++;
                lay_words(a, z, cy + 4, H - 4, x0, tw, A_DIM);
            }
        }
    }
    snprintf(right, sizeof right, "%s%d wpm  %d%%", PLAYING ? "" : "paused  ", P.wpm, NW ? (int)((long)WI * 100 / NW) : 0);
    draw_msg("[A] Play  [↑↓] Speed  [←→] Paragraph  [Y] View  [B] Back", right);
}

static void focus_key(int k)
{
    switch (k) {
    case K_ENTER:
        PLAYING = !PLAYING;
        if (PLAYING) DUE = now_ms() + 300;
        break;
    case K_UP:   if (P.wpm < 1000) P.wpm += 25; break;
    case K_DOWN: if (P.wpm > 100) P.wpm -= 25; break;
    case K_LEFT: case K_PGUP: {                            /* start of this paragraph, or the one before */
        if (!NW) break;
        int b = WD[WI].blk, i = WI;
        while (i > 0 && WD[i - 1].blk == b) i--;
        if (i == WI && i > 0) { b = WD[i - 1].blk; while (i > 0 && WD[i - 1].blk == b) i--; }
        WI = i; DUE = now_ms() + 600;
        break;
    }
    case K_RIGHT: case K_PGDN: {
        if (!NW) break;
        int b = WD[WI].blk, i = WI;
        while (i + 1 < NW && WD[i].blk == b) i++;
        if (WD[i].blk != b) WI = i;
        DUE = now_ms() + 600;
        break;
    }
    case K_Y: FVIEW = (FVIEW + 1) % 3; PAGE0 = NW ? sentence_start(WI) : 0; break;
    case K_BACK: case K_X: focus_leave(); break;
    }
}

/* ---------- contents ---------- */
static int CSEL;

static int toc_count(void) { return B->ntoc ? B->ntoc : B->nch; }

static void contents_open(void)
{
    CSEL = 0;
    int blk = L.n ? LB[TOP] : 0;
    if (B->ntoc) {
        for (int i = 0; i < B->ntoc; i++)
            if (B->toc[i].chapter < P.chapter || (B->toc[i].chapter == P.chapter && B->toc[i].blk <= blk)) CSEL = i;
    } else CSEL = P.chapter;
    VIEW = V_CONTENTS;
}

static void draw_contents(void)
{
    draw_top("contents");
    int n = toc_count(), r = rows() + 1, first = CSEL - r / 2;
    if (first > n - r) first = n - r;
    if (first < 0) first = 0;
    for (int k = 0; k < r && first + k < n; k++) {
        int i = first + k, depth = B->ntoc ? B->toc[i].depth : 0;
        if (depth > 4) depth = 4;
        const char *t = B->ntoc ? B->toc[i].title : part_title(i);
        char *c = str_clip(t, W - 10 - depth * 2);
        char *s = xasprintf(" %s ", c);
        scr_put(5 + k, 4 + depth * 2, s, i == CSEL ? A_REV | A_BOLD : 0);
        free(s); free(c);
    }
    draw_msg("[A] Go  [B] Back", NULL);
}

static void contents_key(int k)
{
    int n = toc_count();
    switch (k) {
    case K_UP:   if (CSEL > 0) CSEL--; break;
    case K_DOWN: if (CSEL < n - 1) CSEL++; break;
    case K_PGUP: CSEL -= rows(); if (CSEL < 0) CSEL = 0; break;
    case K_PGDN: CSEL += rows(); if (CSEL > n - 1) CSEL = n - 1; break;
    case K_ENTER:
        if (B->ntoc) {
            tocent *t = &B->toc[CSEL];
            book_load_chapter(B, t->chapter);              /* resolves the #fragment to a paragraph */
            go_part(t->chapter, t->blk, 0);
        } else go_part(CSEL, 0, 0);
        VIEW = V_READER;
        break;
    case K_BACK: case K_Y: VIEW = V_READER; break;
    }
}

/* ---------- the reader ---------- */
void reader_draw(void)
{
    if (!B) { VIEW = HOME_VIEW; return; }
    draw_frame();
    if (VIEW == V_FOCUS) { draw_focus(); return; }
    if (VIEW == V_CONTENTS) { draw_contents(); return; }
    int blk = L.n ? LB[TOP] : 0;
    if (WRAPPED_W != text_width()) seek_blk(blk);          /* the screen changed size */
    char right[64];
    snprintf(right, sizeof right, "%s", B->nch > 1 ? part_title(P.chapter) : "");
    char *rt = str_clip(right, W / 3);
    draw_top(*rt ? rt : NULL); free(rt);
    int x = (W - TW) / 2;
    for (int r = 0; r < rows() && TOP + r < L.n; r++) scr_put(5 + r, x, L.v[TOP + r], LA[TOP + r]);
    double done = B->nch ? (P.chapter + (L.n ? (double)(TOP + rows()) / L.n : 1.0)) / B->nch : 0;
    if (done > 1) done = 1;
    snprintf(right, sizeof right, "%d%%", (int)(done * 100 + 0.5));
    draw_msg("[A]/[X] Focus  [Y] Contents  [L/R] Page  [B] Back", right);
}

void reader_key(int k)
{
    if (VIEW == V_FOCUS) { focus_key(k); return; }
    if (VIEW == V_CONTENTS) { contents_key(k); return; }
    int r = rows();
    switch (k) {
    case K_DOWN:
        if (TOP < max_top()) TOP++;
        else if (P.chapter + 1 < B->nch) go_part(P.chapter + 1, 0, 0);
        break;
    case K_UP:
        if (TOP > 0) TOP--;
        else if (P.chapter > 0) go_part(P.chapter - 1, 0, 1);
        break;
    case K_RIGHT: case K_PGDN:
        if (TOP < max_top()) { TOP += r - 1; if (TOP > max_top()) TOP = max_top(); }
        else if (P.chapter + 1 < B->nch) go_part(P.chapter + 1, 0, 0);
        break;
    case K_LEFT: case K_PGUP:
        if (TOP > 0) { TOP -= r - 1; if (TOP < 0) TOP = 0; }
        else if (P.chapter > 0) go_part(P.chapter - 1, 0, 1);
        break;
    case K_ENTER: case K_X: focus_start(); break;
    case K_Y: contents_open(); break;
    case K_BACK: reader_close(); VIEW = HOME_VIEW; break;
    }
}
