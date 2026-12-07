/* vcard.c: the prototype's awk vCard parser, line for line. Bytes in, bytes out: only ASCII
 * punctuation is interpreted, so UTF-8 passes through. vCard 2.1/3.0/4.0, several cards per file,
 * folded lines, CRLF, a BOM, Apple "item1." prefixes, TYPE= variants. Contacts come out sorted by
 * their lowercased name (ASCII lowercase, byte order), ties in file order. */
#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "sant_os.h"

#define RSC "\036"                                         /* stands for an escaped newline (\n) */

static char *trim(const char *s)
{
    while (*s == ' ' || *s == '\t') s++;
    size_t n = strlen(s);
    while (n && (s[n - 1] == ' ' || s[n - 1] == '\t')) n--;
    return xstrndup(s, n);
}

/* gsub(/\\,/, ","), gsub(/\\;/, ";"), gsub(/\\[nN]/, RSC), one pass each, in that order */
static char *gsub2(const char *s, char a, char b, const char *rep)
{
    sbuf o = { 0 };
    for (const char *p = s; *p; p++) {
        if (p[0] == '\\' && (p[1] == a || p[1] == b)) { sb_add(&o, rep); p++; }
        else sb_addn(&o, p, 1);
    }
    return sb_take(&o);
}
static char *unesc(const char *s)
{
    char *a = gsub2(s, ',', ',', ","), *b = gsub2(a, ';', ';', ";"), *c = gsub2(b, 'n', 'N', RSC);
    free(a); free(b); return c;
}
static char *trim_unesc(const char *s) { char *u = unesc(s), *t = trim(u); free(u); return t; }

static int split(const char *s, char sep, strlist *out)   /* awk split(): "" gives 0 fields */
{
    if (!*s) return 0;
    const char *p = s;
    for (;;) {
        const char *e = strchr(p, sep);
        if (!e) { sl_push(out, xstrdup(p)); break; }
        sl_push(out, xstrndup(p, (size_t)(e - p))); p = e + 1;
    }
    return out->n;
}
static const char *field(const strlist *l, int i) { return i >= 1 && i <= l->n ? l->v[i - 1] : ""; }

static const char *label_of(const char *params)
{
    char *t = xstrdup(params), *save = NULL;
    const char *res = "";
    for (char *tk = strtok_r(t, ";,=", &save); tk; tk = strtok_r(NULL, ";,=", &save)) {
        char clean[64]; size_t k = 0;
        for (char *c = tk; *c && k < sizeof clean - 1; c++) if (*c != '"') clean[k++] = *c;
        clean[k] = 0;
        if (!strcmp(clean, "cell") || !strcmp(clean, "mobile") || !strcmp(clean, "iphone")) { res = "mobile"; break; }
        static const char *L[] = { "work", "home", "fax", "pager", "main", "other" };
        int hit = 0;
        for (int i = 0; i < 6; i++) if (!strcmp(clean, L[i])) { res = L[i]; hit = 1; break; }
        if (hit) break;
    }
    free(t); return res;
}

static char *dateish(const char *v)
{
    int digits = strlen(v) >= 8;
    for (int i = 0; i < 8 && digits; i++) if (!isdigit((unsigned char)v[i])) digits = 0;
    if (digits) return xasprintf("%.4s-%.2s-%.2s", v, v + 4, v + 6);
    return xstrndup(v, strnlen(v, 10));
}

/* ---- parser state ---- */
typedef struct { char *name, *sub, *src, *key; vfield *f; int nf, ord; } card;
static card *cards; static int ncards, capcards;
static char *fn, *nfull, *org, *title, *nick, *bday, *rev, *note;
static vfield *fl; static int nfl, capfl;
static int incard;
static const char *src;

static void setv(char **dst, char *v) { free(*dst); *dst = v; }
static void reset(void)
{
    setv(&fn, xstrdup("")); setv(&nfull, xstrdup("")); setv(&org, xstrdup("")); setv(&title, xstrdup(""));
    setv(&nick, xstrdup("")); setv(&bday, xstrdup("")); setv(&rev, xstrdup("")); setv(&note, xstrdup(""));
    for (int i = 0; i < nfl; i++) { free(fl[i].kind); free(fl[i].label); free(fl[i].value); }
    nfl = 0;
}
static void addf(const char *kind, const char *lab, char *v)
{
    char *t = trim(v); free(v);
    if (!*t) { free(t); return; }
    if (nfl == capfl) { capfl = capfl ? capfl * 2 : 16; fl = xrealloc(fl, sizeof *fl * (size_t)capfl); }
    fl[nfl++] = (vfield){ xstrdup(kind), xstrdup(lab), t };
}

static void out_add(card *c, const char *k, const char *l, const char *v)
{
    c->f = xrealloc(c->f, sizeof *c->f * (size_t)(c->nf + 1));
    c->f[c->nf++] = (vfield){ xstrdup(k), xstrdup(l), xstrdup(v) };
}

static void finish(void)
{
    const char *nm = *fn ? fn : *nfull ? nfull : org;
    if (!*nm) for (int i = 0; i < nfl; i++) if (!strcmp(fl[i].kind, "email")) { nm = fl[i].value; break; }
    if (!*nm) nm = "(unnamed)";
    const char *sb = *org ? org : title;
    if (!*sb) for (int i = 0; i < nfl; i++) if (!strcmp(fl[i].kind, "email") || !strcmp(fl[i].kind, "tel")) { sb = fl[i].value; break; }
    if (ncards == capcards) { capcards = capcards ? capcards * 2 : 32; cards = xrealloc(cards, sizeof *cards * (size_t)capcards); }
    card *c = &cards[ncards++];
    memset(c, 0, sizeof *c);
    c->ord = ncards - 1;
    c->name = xstrdup(nm); c->sub = xstrdup(sb); c->src = xstrdup(src);
    c->key = xstrdup(nm); for (char *p = c->key; *p; p++) if (*p >= 'A' && *p <= 'Z') *p = (char)(*p + 32);
    if (*org) out_add(c, "org", "", org);
    if (*title) out_add(c, "title", "", title);
    if (*nick) out_add(c, "nick", "", nick);
    static const char *K[] = { "tel", "email", "addr", "url" };
    for (int k = 0; k < 4; k++) for (int i = 0; i < nfl; i++) if (!strcmp(fl[i].kind, K[k])) out_add(c, fl[i].kind, fl[i].label, fl[i].value);
    if (*bday) out_add(c, "bday", "", bday);
    if (*rev) out_add(c, "rev", "", rev);
    if (*note) out_add(c, "note", "", note);
}

static void handle(const char *line)
{
    int inq = 0; const char *colon = NULL;
    for (const char *p = line; *p; p++) {
        if (*p == '"') inq = !inq;
        else if (*p == ':' && !inq) { colon = p; break; }
    }
    if (!colon) return;
    char *left = xstrndup(line, (size_t)(colon - line)), *val = xstrdup(colon + 1);
    for (char *p = val; *p; p++) if ((*p >= 1 && *p <= 31) || *p == 127) *p = ' ';
    strlist parts = { 0 };
    int np = split(left, ';', &parts);
    char *name = xstrdup(field(&parts, 1));
    for (char *p = name; *p; p++) *p = (char)toupper((unsigned char)*p);
    char *dot = strchr(name, '.'); if (dot) memmove(name, dot + 1, strlen(dot + 1) + 1);

    if (!strcmp(name, "BEGIN")) {
        char *t = trim(val); for (char *p = t; *p; p++) *p = (char)toupper((unsigned char)*p);
        if (!strcmp(t, "VCARD")) { incard = 1; reset(); }
        free(t); goto done;
    }
    if (!strcmp(name, "END")) { if (incard) finish(); incard = 0; goto done; }
    if (!incard) goto done;

    sbuf pb = { 0 };
    for (int j = 2; j <= np; j++) {
        sb_add(&pb, ";");
        char *lw = xstrdup(field(&parts, j)); for (char *p = lw; *p; p++) *p = (char)tolower((unsigned char)*p);
        sb_add(&pb, lw); free(lw);
    }
    char *params = sb_take(&pb);
    const char *lab = label_of(params);

    if (!strcmp(name, "FN")) setv(&fn, trim_unesc(val));
    else if (!strcmp(name, "N")) {
        strlist a = { 0 }; split(val, ';', &a);
        char *nm = xasprintf("%s %s %s %s %s", field(&a, 4), field(&a, 2), field(&a, 3), field(&a, 1), field(&a, 5));
        sbuf o = { 0 };                                     /* gsub(/  +/, " ") */
        for (char *p = nm; *p; p++) { if (*p == ' ' && p[1] == ' ') { while (p[1] == ' ') p++; } sb_addn(&o, p, 1); }
        char *col = sb_take(&o);
        setv(&nfull, trim_unesc(col)); free(col); free(nm); sl_free(&a);
    }
    else if (!strcmp(name, "ORG")) {
        sbuf o = { 0 };                                     /* gsub(/;+/, ", ") then sub(/, $/, "") */
        for (char *p = val; *p; p++) { if (*p == ';') { while (p[1] == ';') p++; sb_add(&o, ", "); } else sb_addn(&o, p, 1); }
        char *v = sb_take(&o); size_t n = strlen(v);
        if (n >= 2 && v[n - 2] == ',' && v[n - 1] == ' ') v[n - 2] = 0;
        setv(&org, trim_unesc(v)); free(v);
    }
    else if (!strcmp(name, "TITLE")) setv(&title, trim_unesc(val));
    else if (!strcmp(name, "NICKNAME")) setv(&nick, trim_unesc(val));
    else if (!strcmp(name, "TEL")) {
        const char *v = val;
        if (strncasecmp(v, "tel:", 4) == 0) v += 4;
        addf("tel", lab, unesc(v));
    }
    else if (!strcmp(name, "EMAIL")) addf("email", lab, unesc(val));
    else if (!strcmp(name, "ADR")) {
        strlist a = { 0 }; split(val, ';', &a);
        sbuf o = { 0 };
        for (int j = 1; j <= 7; j++) if (*field(&a, j)) { if (o.n) sb_add(&o, ", "); sb_add(&o, field(&a, j)); }
        char *s = sb_take(&o);
        addf("addr", lab, unesc(s)); free(s); sl_free(&a);
    }
    else if (!strcmp(name, "URL")) addf("url", "", unesc(val));
    else if (!strcmp(name, "BDAY")) { char *t = trim(val); setv(&bday, dateish(t)); free(t); }
    else if (!strcmp(name, "REV")) { char *t = trim(val); setv(&rev, dateish(t)); free(t); }
    else if (!strcmp(name, "NOTE")) setv(&note, trim_unesc(val));
    free(params);
done:
    free(name); sl_free(&parts); free(left); free(val);
}

static sbuf cur; static int have, skip;
static void flush(void)
{
    if (have && !skip && cur.n) handle(cur.s);
    have = 0; sb_clear(&cur); skip = 0;
}

static int skip_line(const char *line)                     /* ^(ITEM[0-9]+\.)?(PHOTO|LOGO|KEY|SOUND) on the first 16 */
{
    char u[17]; size_t i;
    for (i = 0; i < 16 && line[i]; i++) u[i] = (char)toupper((unsigned char)line[i]);
    u[i] = 0;
    const char *p = u;
    if (!strncmp(p, "ITEM", 4) && isdigit((unsigned char)p[4])) {
        const char *q = p + 4; while (isdigit((unsigned char)*q)) q++;
        if (*q == '.') p = q + 1;
    }
    return !strncmp(p, "PHOTO", 5) || !strncmp(p, "LOGO", 4) || !strncmp(p, "KEY", 3) || !strncmp(p, "SOUND", 5);
}

static int cmp_key(const void *a, const void *b)           /* stable: ties keep file order */
{
    const card *x = a, *y = b;
    int c = strcmp(x->key, y->key);
    return c ? c : x->ord - y->ord;
}

void load_contacts(const strlist *files, contacts *out)
{
    out->v = NULL; out->n = 0;
    ncards = 0;
    for (int f = 0; f < files->n; f++) {
        FILE *fp = fopen(files->v[f], "rb");
        if (!fp) continue;
        char *line = NULL; size_t cap = 0; ssize_t len; int fnr = 0;
        while ((len = getline(&line, &cap, fp)) >= 0) {
            fnr++;
            if (fnr == 1) { flush(); src = base_name(files->v[f]); incard = 0; }
            if (len && line[len - 1] == '\n') line[--len] = 0;
            char *l = line;
            if (fnr == 1 && !strncmp(l, "\xef\xbb\xbf", 3)) l += 3;
            size_t n = strlen(l);
            if (n && l[n - 1] == '\r') l[--n] = 0;
            if (have && (l[0] == ' ' || l[0] == '\t')) { if (!skip) sb_add(&cur, l + 1); continue; }
            flush();
            sb_clear(&cur); sb_add(&cur, l); have = 1;
            skip = skip_line(l);
        }
        flush();                                           /* src still names this file */
        free(line); fclose(fp);
    }
    card *sorted = xmalloc(sizeof *sorted * (size_t)(ncards ? ncards : 1));
    memcpy(sorted, cards, sizeof *sorted * (size_t)ncards);
    qsort(sorted, (size_t)ncards, sizeof *sorted, cmp_key);
    out->v = xmalloc(sizeof *out->v * (size_t)(ncards ? ncards : 1));
    for (int i = 0; i < ncards; i++) {
        out->v[i] = (contact){ sorted[i].name, sorted[i].sub, sorted[i].src, sorted[i].f, sorted[i].nf };
        free(sorted[i].key);
    }
    out->n = ncards;
    free(sorted);
}
