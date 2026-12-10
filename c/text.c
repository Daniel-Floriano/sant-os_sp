/* text.c: UTF-8 helpers. Everything counts code points (like the prototype's ${#var}) and never
 * cuts inside a multi-byte character. */
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "sant_os.h"

void *xmalloc(size_t n) { void *p = malloc(n ? n : 1); if (!p) { perror("sant_os"); exit(1); } return p; }
void *xrealloc(void *p, size_t n) { p = realloc(p, n ? n : 1); if (!p) { perror("sant_os"); exit(1); } return p; }
char *xstrdup(const char *s) { return xstrndup(s, strlen(s)); }
char *xstrndup(const char *s, size_t n) { char *p = xmalloc(n + 1); memcpy(p, s, n); p[n] = 0; return p; }

char *xasprintf(const char *fmt, ...)
{
    va_list ap; va_start(ap, fmt);
    int n = vsnprintf(NULL, 0, fmt, ap); va_end(ap);
    char *p = xmalloc((size_t)n + 1);
    va_start(ap, fmt); vsnprintf(p, (size_t)n + 1, fmt, ap); va_end(ap);
    return p;
}

long long now_ms(void)
{
    struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t);
    return (long long)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

size_t utf8_decode(const char *s, uint32_t *cp)
{
    const unsigned char *u = (const unsigned char *)s;
    if (u[0] < 0x80) { *cp = u[0]; return 1; }
    int n = (u[0] & 0xe0) == 0xc0 ? 2 : (u[0] & 0xf0) == 0xe0 ? 3 : (u[0] & 0xf8) == 0xf0 ? 4 : 0;
    if (!n) { *cp = 0xfffd; return 1; }
    uint32_t c = u[0] & (0x7f >> n);
    for (int i = 1; i < n; i++) {
        if ((u[i] & 0xc0) != 0x80) { *cp = 0xfffd; return 1; }
        c = (c << 6) | (u[i] & 0x3f);
    }
    if ((n == 2 && c < 0x80) || (n == 3 && c < 0x800) || (n == 4 && (c < 0x10000 || c > 0x10ffff))) c = 0xfffd;
    *cp = c; return (size_t)n;
}

int utf8_encode(uint32_t c, char *o)
{
    if (c < 0x80) { o[0] = (char)c; return 1; }
    if (c < 0x800) { o[0] = (char)(0xc0 | c >> 6); o[1] = (char)(0x80 | (c & 0x3f)); return 2; }
    if (c < 0x10000) { o[0] = (char)(0xe0 | c >> 12); o[1] = (char)(0x80 | ((c >> 6) & 0x3f)); o[2] = (char)(0x80 | (c & 0x3f)); return 3; }
    o[0] = (char)(0xf0 | c >> 18); o[1] = (char)(0x80 | ((c >> 12) & 0x3f));
    o[2] = (char)(0x80 | ((c >> 6) & 0x3f)); o[3] = (char)(0x80 | (c & 0x3f)); return 4;
}

int cp_width(uint32_t c)
{
    if (c == 0 || (c >= 0x300 && c <= 0x36f) || (c >= 0x200b && c <= 0x200f) || (c >= 0xfe00 && c <= 0xfe0f)) return 0;
    if ((c >= 0x1100 && c <= 0x115f) || (c >= 0x2e80 && c <= 0xa4cf) || (c >= 0xac00 && c <= 0xd7a3) ||
        (c >= 0xf900 && c <= 0xfaff) || (c >= 0xfe30 && c <= 0xfe4f) || (c >= 0xff00 && c <= 0xff60) ||
        (c >= 0xffe0 && c <= 0xffe6) || (c >= 0x1f300 && c <= 0x1f64f) || (c >= 0x1f680 && c <= 0x1f6ff) ||
        (c >= 0x1f900 && c <= 0x1f9ff) || (c >= 0x20000 && c <= 0x3fffd) || c == 0x2764) return 2;
    return 1;
}

int str_width(const char *s) { int w = 0; uint32_t c; while (*s) { s += utf8_decode(s, &c); w += cp_width(c); } return w; }
int str_chars(const char *s) { int n = 0; uint32_t c; while (*s) { s += utf8_decode(s, &c); n++; } return n; }

static const char *skip_chars(const char *s, int n) { uint32_t c; while (*s && n-- > 0) s += utf8_decode(s, &c); return s; }

char *str_clip(const char *s, int m)
{
    if (str_chars(s) <= m) return xstrdup(s);
    if (m < 2) m = 2;
    const char *e = skip_chars(s, m - 1);
    char *r = xmalloc((size_t)(e - s) + 4);
    memcpy(r, s, (size_t)(e - s)); strcpy(r + (e - s), "…");
    return r;
}

void sl_push(strlist *l, char *s)
{
    if (l->n == l->cap) { l->cap = l->cap ? l->cap * 2 : 16; l->v = xrealloc(l->v, sizeof *l->v * (size_t)l->cap); }
    l->v[l->n++] = s;
}
void sl_free(strlist *l) { for (int i = 0; i < l->n; i++) free(l->v[i]); free(l->v); l->v = NULL; l->n = l->cap = 0; }

/* Word wrap like the prototype: words split on blanks, a word longer than the width is cut into
 * width-sized pieces, each '\n' starts a new line (an empty paragraph gives an empty line). */
void wrap_text(const char *text, int width, strlist *out)
{
    if (width < 4) width = 4;
    const char *p = text;
    for (;;) {
        const char *nl = strchr(p, '\n');
        size_t plen = nl ? (size_t)(nl - p) : strlen(p);
        char *para = xstrndup(p, plen);
        char *line = xstrdup(""); int lc = 0;
        char *q = para;
        for (;;) {
            while (*q == ' ' || *q == '\t' || *q == '\r') q++;
            if (!*q) break;
            char *ws = q; while (*q && *q != ' ' && *q != '\t' && *q != '\r') q++;
            char *word = xstrndup(ws, (size_t)(q - ws));
            char *wp = word; int wc = str_chars(wp);
            while (wc > width) {
                if (lc) { sl_push(out, line); line = xstrdup(""); lc = 0; }
                const char *e = skip_chars(wp, width);
                sl_push(out, xstrndup(wp, (size_t)(e - wp)));
                wp = (char *)e; wc -= width;
            }
            if (!lc) { free(line); line = xstrdup(wp); lc = wc; }
            else if (lc + 1 + wc <= width) { char *t = xasprintf("%s %s", line, wp); free(line); line = t; lc += 1 + wc; }
            else { sl_push(out, line); line = xstrdup(wp); lc = wc; }
            free(word);
        }
        sl_push(out, line);
        free(para);
        if (!nl) break;
        p = nl + 1;
    }
}

void sb_addn(sbuf *b, const char *s, size_t n)
{
    if (b->n + n + 1 > b->cap) { b->cap = (b->n + n + 1) * 2; b->s = xrealloc(b->s, b->cap); }
    memcpy(b->s + b->n, s, n); b->n += n; b->s[b->n] = 0;
}
void sb_add(sbuf *b, const char *s) { sb_addn(b, s, strlen(s)); }
char *sb_take(sbuf *b) { char *s = b->s ? b->s : xstrdup(""); b->s = NULL; b->n = b->cap = 0; return s; }
void sb_clear(sbuf *b) { b->n = 0; if (b->s) b->s[0] = 0; }
