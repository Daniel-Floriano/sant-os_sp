/* term.c: raw terminal mode and a cell grid with a diff renderer: each frame is drawn into the
 * grid from scratch, and only the cells that changed since the last frame are written out. */
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <termios.h>
#include <unistd.h>
#include "sant_os.h"

int W = 80, H = 24;
typedef struct { uint32_t cp; uint8_t at; uint32_t fg; } cell;   /* cp 0 = right half of a wide character; fg 0 = default colour, else 0x1rrggbb */
static cell *cur, *prev;
static int gw, gh;
static int tfd = -1, raw_on;
static struct termios saved;
static char obuf[1 << 16]; static size_t olen;
static uint32_t pen;                                       /* text colour for the next puts (scr_color) */

void scr_color(uint32_t rgb) { pen = rgb ? 0x1000000 | (rgb & 0xffffff) : 0; }

static void out(const char *s, size_t n)
{
    if (olen + n > sizeof obuf) { if (write(tfd, obuf, olen) < 0) {} olen = 0; }
    if (n > sizeof obuf) { if (write(tfd, s, n) < 0) {} return; }
    memcpy(obuf + olen, s, n); olen += n;
}
static void outs(const char *s) { out(s, strlen(s)); }
static void oflush(void) { if (olen && write(tfd, obuf, olen) < 0) {} olen = 0; }

int term_fd(void) { return tfd; }

void term_size(void)
{
    struct winsize ws;
    int h = 24, w = 80;
    if (ioctl(tfd, TIOCGWINSZ, &ws) == 0 && ws.ws_row > 0 && ws.ws_col > 0) { h = ws.ws_row; w = ws.ws_col; }
    if (w != gw || h != gh || !cur) {
        free(cur); free(prev);
        gw = W = w; gh = H = h;
        cur = xmalloc(sizeof *cur * (size_t)(w * h));
        prev = xmalloc(sizeof *prev * (size_t)(w * h));
        outs("\033[0m\033[2J");
        scr_invalidate();
    }
}

int term_init(void)
{
    tfd = STDOUT_FILENO;
    if (tcgetattr(STDIN_FILENO, &saved) == 0) {
        struct termios t = saved;
        t.c_lflag &= ~(tcflag_t)(ICANON | ECHO);           /* keys are never echoed over the screen */
        t.c_iflag &= ~(tcflag_t)(IXON | ICRNL);
        t.c_cc[VMIN] = 1; t.c_cc[VTIME] = 0;
        tcsetattr(STDIN_FILENO, TCSANOW, &t);
        raw_on = 1;
    }
    outs("\033[?1049h\033[?25l");
    term_size();
    oflush();
    return 0;
}

void term_restore(void)
{
    if (tfd < 0) return;
    outs("\033[0m\033[?25h\033[?1049l"); oflush();
    if (raw_on) tcsetattr(STDIN_FILENO, TCSANOW, &saved);
    raw_on = 0;
}

void scr_invalidate(void) { for (int i = 0; i < gw * gh; i++) { prev[i].cp = 0xffffffff; prev[i].at = 0xff; prev[i].fg = 0xffffffff; } }
void scr_clear(void) { pen = 0; for (int i = 0; i < gw * gh; i++) { cur[i].cp = ' '; cur[i].at = 0; cur[i].fg = 0; } }

void scr_putn(int y, int x, const char *s, int maxchars, int attr)
{
    if (y < 0 || y >= gh) return;
    uint32_t c;
    while (*s && maxchars-- != 0) {
        s += utf8_decode(s, &c);
        int w = cp_width(c);
        if (w == 0) continue;
        if (x >= 0 && x + w <= gw) {
            cell *p = &cur[y * gw + x];
            if (x > 0 && p->cp == 0) p[-1].cp = ' ';          /* overwrote the right half of a wide char */
            p->cp = c; p->at = (uint8_t)attr; p->fg = pen;
            if (w == 2) { p[1].cp = 0; p[1].at = (uint8_t)attr; p[1].fg = pen; }
            else if (x + 1 < gw && p[1].cp == 0) p[1].cp = ' ';
        }
        x += w;
    }
}
void scr_put(int y, int x, const char *s, int attr) { scr_putn(y, x, s, -1, attr); }
void scr_fill(int y, int x, const char *ch, int n, int attr) { for (int i = 0; i < n; i++) scr_put(y, x + i, ch, attr); }

static void sgr(int at, uint32_t fg)
{
    char b[64] = "\033[0";
    if (fg) snprintf(b + strlen(b), sizeof b - strlen(b), ";38;2;%u;%u;%u", (fg >> 16) & 255, (fg >> 8) & 255, fg & 255);
    if (at & A_BOLD) strcat(b, ";1");
    if (at & A_DIM) strcat(b, ";2");
    if (at & A_UNDER) strcat(b, ";4");
    if (at & A_REV) strcat(b, ";7");
    strcat(b, "m"); outs(b);
}

void scr_flush(void)
{
    int cy = -1, cx = -1, cat = -1; uint32_t cfg = 0xffffffff;
    for (int y = 0; y < gh; y++)
        for (int x = 0; x < gw; x++) {
            cell *c = &cur[y * gw + x], *p = &prev[y * gw + x];
            if (c->cp == p->cp && c->at == p->at && c->fg == p->fg) continue;
            if (c->cp == 0) { *p = *c; continue; }         /* drawn with its left half */
            if (y != cy || x != cx) { char b[32]; snprintf(b, sizeof b, "\033[%d;%dH", y + 1, x + 1); outs(b); }
            if (c->at != cat || c->fg != cfg) { sgr(c->at, c->fg); cat = c->at; cfg = c->fg; }
            char u[4]; out(u, (size_t)utf8_encode(c->cp, u));
            if (c->cp == 0x2764) outs("\xef\xb8\x8f");      /* ❤ + VS16: the red emoji heart, two cells */
            int w = cp_width(c->cp);
            *p = *c;
            if (w == 2 && x + 1 < gw) { prev[y * gw + x + 1] = cur[y * gw + x + 1]; x++; }
            cy = y; cx = x + 1;
        }
    if (cat > 0 || (cfg && cfg != 0xffffffff)) outs("\033[0m");
    oflush();
}
