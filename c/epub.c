/* epub.c: opens EPUB books (a zip of XHTML files) and plain .txt/.md files as books.
 * The zip entries are inflated with stb_image's zlib decoder; the XML is read with a small tag
 * scanner that only knows what a book needs: container.xml, the OPF (title, author, manifest,
 * spine), the table of contents (EPUB 3 nav or EPUB 2 NCX), and paragraphs of XHTML text. */
#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include "sant_os.h"
#include "third_party/stb_image.h"

/* ---------- zip ---------- */
static unsigned rd16(const unsigned char *p) { return p[0] | p[1] << 8; }
static unsigned long rd32(const unsigned char *p) { return (unsigned long)p[0] | (unsigned long)p[1] << 8 | (unsigned long)p[2] << 16 | (unsigned long)p[3] << 24; }

static unsigned char *read_file(const char *path, size_t *len)
{
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    if (fseek(f, 0, SEEK_END) != 0) { fclose(f); return NULL; }
    long n = ftell(f);
    if (n < 0 || n > (256L << 20)) { fclose(f); return NULL; }
    rewind(f);
    unsigned char *b = xmalloc((size_t)n + 1);
    if (fread(b, 1, (size_t)n, f) != (size_t)n) { free(b); fclose(f); return NULL; }
    b[n] = 0; *len = (size_t)n; fclose(f);
    return b;
}

/* Returns a malloc'd, 0-terminated copy of the entry, or NULL. */
static char *zip_get(const book *b, const char *name, size_t *outlen)
{
    const unsigned char *z = b->zip; size_t n = b->zlen;
    if (n < 22) return NULL;
    size_t e = n - 22, stop = n > 65557 ? n - 65557 : 0;
    while (rd32(z + e) != 0x06054b50) { if (e == stop) return NULL; e--; }
    unsigned long cnt = rd16(z + e + 10), off = rd32(z + e + 16);
    size_t nl = strlen(name);
    for (unsigned long i = 0; i < cnt; i++) {
        if (off + 46 > n || rd32(z + off) != 0x02014b50) return NULL;
        unsigned method = rd16(z + off + 10);
        unsigned long csize = rd32(z + off + 20), usize = rd32(z + off + 24);
        unsigned fnl = rd16(z + off + 28), exl = rd16(z + off + 30), cml = rd16(z + off + 32);
        unsigned long lho = rd32(z + off + 42);
        if (off + 46 + fnl > n) return NULL;
        if (fnl == nl && memcmp(z + off + 46, name, nl) == 0) {
            if (lho + 30 > n || rd32(z + lho) != 0x04034b50) return NULL;
            size_t data = lho + 30 + rd16(z + lho + 26) + rd16(z + lho + 28);
            if (data + csize > n || usize > (64UL << 20)) return NULL;
            char *out = xmalloc(usize + 1);
            if (method == 0) memcpy(out, z + data, usize);
            else if (method == 8) {
                int got = stbi_zlib_decode_noheader_buffer(out, (int)usize, (const char *)z + data, (int)csize);
                if (got < 0) { free(out); return NULL; }
                usize = (unsigned long)got;
            } else { free(out); return NULL; }
            out[usize] = 0;
            if (outlen) *outlen = usize;
            return out;
        }
        off += 46 + fnl + exl + cml;
    }
    return NULL;
}

/* ---------- a tiny XML/HTML scanner ---------- */
typedef struct { const char *p; } xs;
typedef struct { char name[32]; int close, selfclose; const char *attrs, *attrs_end; } tag;

/* Next tag; text before it is returned in [*t0,*t1). Returns 0 at the end. */
static int next_tag(xs *x, const char **t0, const char **t1, tag *t)
{
    const char *p = x->p;
    *t0 = p;
    for (;;) {
        while (*p && *p != '<') p++;
        *t1 = p;
        if (!*p) { x->p = p; return 0; }
        if (!strncmp(p, "<!--", 4)) { const char *e = strstr(p, "-->"); p = e ? e + 3 : p + strlen(p); *t1 = p; continue; }
        if (!strncmp(p, "<![CDATA[", 9)) { const char *e = strstr(p, "]]>"); p = e ? e + 3 : p + strlen(p); continue; }
        if (p[1] == '?' || p[1] == '!') { const char *e = strchr(p, '>'); p = e ? e + 1 : p + strlen(p); continue; }
        break;
    }
    p++;
    t->close = 0; t->selfclose = 0;
    if (*p == '/') { t->close = 1; p++; }
    size_t k = 0;
    while (*p && !isspace((unsigned char)*p) && *p != '>' && *p != '/') {
        if (k < sizeof t->name - 1) t->name[k++] = (char)tolower((unsigned char)*p);
        p++;
    }
    t->name[k] = 0;
    char *colon = strchr(t->name, ':');                    /* dc:title -> title, opf:item -> item */
    if (colon) memmove(t->name, colon + 1, strlen(colon));
    t->attrs = p;
    int q = 0;
    while (*p && (q || *p != '>')) { if (*p == '"' || *p == '\'') q = q == *p ? 0 : q ? q : *p; p++; }
    t->attrs_end = p;
    if (p > t->attrs && p[-1] == '/') t->selfclose = 1;
    x->p = *p ? p + 1 : p;
    return 1;
}

/* Value of attribute `name` (namespace prefix ignored), malloc'd and entity-decoded, or NULL. */
static char *decode_entities(const char *s, size_t n);
static char *attr(const tag *t, const char *name)
{
    const char *p = t->attrs;
    size_t nl = strlen(name);
    while (p < t->attrs_end) {
        while (p < t->attrs_end && (isspace((unsigned char)*p) || *p == '/')) p++;
        const char *a0 = p;
        while (p < t->attrs_end && *p != '=' && !isspace((unsigned char)*p)) p++;
        const char *a1 = p;
        while (p < t->attrs_end && isspace((unsigned char)*p)) p++;
        if (p >= t->attrs_end || *p != '=') { if (p == a0) p++; continue; }
        p++;
        while (p < t->attrs_end && isspace((unsigned char)*p)) p++;
        char qc = *p; const char *v0, *v1;
        if (qc == '"' || qc == '\'') { v0 = ++p; while (p < t->attrs_end && *p != qc) p++; v1 = p; if (p < t->attrs_end) p++; }
        else { v0 = p; while (p < t->attrs_end && !isspace((unsigned char)*p)) p++; v1 = p; }
        const char *c = memchr(a0, ':', (size_t)(a1 - a0));
        const char *an = c ? c + 1 : a0;
        if ((size_t)(a1 - an) == nl && strncasecmp(an, name, nl) == 0) return decode_entities(v0, (size_t)(v1 - v0));
    }
    return NULL;
}

static const struct { const char *n; uint32_t c; } ENT[] = {
    { "amp", '&' }, { "lt", '<' }, { "gt", '>' }, { "quot", '"' }, { "apos", '\'' }, { "nbsp", ' ' },
    { "mdash", 0x2014 }, { "ndash", 0x2013 }, { "hellip", 0x2026 }, { "lsquo", 0x2018 }, { "rsquo", 0x2019 },
    { "ldquo", 0x201c }, { "rdquo", 0x201d }, { "copy", 0xa9 }, { "reg", 0xae }, { "shy", 0xad },
    { "laquo", 0xab }, { "raquo", 0xbb }, { "eacute", 0xe9 }, { "egrave", 0xe8 }, { "aacute", 0xe1 },
    { "agrave", 0xe0 }, { "uuml", 0xfc }, { "ouml", 0xf6 }, { "auml", 0xe4 }, { "ccedil", 0xe7 },
    { "middot", 0xb7 }, { "bull", 0x2022 }, { "thinsp", ' ' }, { "ensp", ' ' }, { "emsp", ' ' }, { "zwnj", 0x200c },
};

static char *decode_entities(const char *s, size_t n)
{
    char *o = xmalloc(n + 1); size_t k = 0;
    for (size_t i = 0; i < n; i++) {
        if (s[i] == '&') {
            const char *semi = memchr(s + i, ';', n - i < 12 ? n - i : 12);
            if (semi) {
                uint32_t c = 0; const char *e = s + i + 1; size_t el = (size_t)(semi - e);
                if (el > 1 && e[0] == '#') c = (uint32_t)((e[1] == 'x' || e[1] == 'X') ? strtoul(e + 2, NULL, 16) : strtoul(e + 1, NULL, 10));
                else for (size_t j = 0; j < sizeof ENT / sizeof ENT[0]; j++)
                    if (strlen(ENT[j].n) == el && !strncmp(ENT[j].n, e, el)) { c = ENT[j].c; break; }
                if (c == 0xad || c == 0x200c) { i = (size_t)(semi - s); continue; }   /* soft hyphen: drop */
                if (c && c <= 0x10ffff) {
                    char u[4]; int m = utf8_encode(c == 0xa0 ? ' ' : c, u);
                    if (k + (size_t)m > n) { o = xrealloc(o, n + 16); }
                    memcpy(o + k, u, (size_t)m); k += (size_t)m;
                    i = (size_t)(semi - s); continue;
                }
            }
        }
        o[k++] = s[i];
    }
    o[k] = 0;
    return o;
}

/* ---------- paths ---------- */
static char *url_unescape(const char *s)
{
    char *o = xmalloc(strlen(s) + 1); size_t k = 0;
    for (; *s; s++) {
        if (*s == '%' && isxdigit((unsigned char)s[1]) && isxdigit((unsigned char)s[2])) {
            char h[3] = { s[1], s[2], 0 }; o[k++] = (char)strtol(h, NULL, 16); s += 2;
        } else o[k++] = *s;
    }
    o[k] = 0; return o;
}

/* dir + href ("a/b/" + "../c.xhtml#x"), normalized, without the fragment; *frag gets the fragment */
static char *join_path(const char *dir, const char *href, char **frag)
{
    char *h = url_unescape(href);
    char *hash = strchr(h, '#');
    if (frag) *frag = hash && hash[1] ? xstrdup(hash + 1) : NULL;
    if (hash) *hash = 0;
    char *full = h[0] == '/' ? xstrdup(h + 1) : xasprintf("%s%s", dir, h);
    free(h);
    /* resolve . and .. */
    char *parts[256]; int np = 0; char *save = NULL;
    for (char *t = strtok_r(full, "/", &save); t && np < 256; t = strtok_r(NULL, "/", &save)) {
        if (!strcmp(t, ".")) continue;
        if (!strcmp(t, "..")) { if (np) np--; continue; }
        parts[np++] = t;
    }
    size_t len = 1; for (int i = 0; i < np; i++) len += strlen(parts[i]) + 1;
    char *o = xmalloc(len); o[0] = 0;
    for (int i = 0; i < np; i++) { if (i) strcat(o, "/"); strcat(o, parts[i]); }
    free(full);
    return o;
}

static char *dir_of(const char *path)
{
    const char *s = strrchr(path, '/');
    return s ? xstrndup(path, (size_t)(s - path + 1)) : xstrdup("");
}

/* collapse runs of whitespace to one space and trim; takes ownership */
static char *squeeze(char *s)
{
    char *o = s, *p = s; int sp = 1;
    while (*p) {
        unsigned char c = (unsigned char)*p;
        if (c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\f') { if (!sp) *o++ = ' '; sp = 1; p++; continue; }
        if (c == 0xc2 && (unsigned char)p[1] == 0xa0) { if (!sp) *o++ = ' '; sp = 1; p += 2; continue; }  /* nbsp */
        *o++ = *p++; sp = 0;
    }
    if (o > s && o[-1] == ' ') o--;
    *o = 0;
    return s;
}

static char *text_between(const char *a, const char *b) { return squeeze(decode_entities(a, (size_t)(b - a))); }

/* ---------- chapters: XHTML to paragraphs ---------- */
static int is_block(const char *n)
{
    static const char *B[] = { "p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "li", "br", "blockquote", "tr",
                               "section", "article", "dt", "dd", "pre", "hr", "figcaption", "aside", "header",
                               "footer", "table", "ul", "ol", "dl", "body", "td", "th", "nav", "figure" };
    for (size_t i = 0; i < sizeof B / sizeof B[0]; i++) if (!strcmp(n, B[i])) return 1;
    return 0;
}

static void add_block(chapter *c, sbuf *cur, int heading)
{
    if (!cur->n) return;
    char *t = text_between(cur->s, cur->s + cur->n);
    sb_clear(cur);
    if (!*t) { free(t); return; }
    c->b = xrealloc(c->b, sizeof *c->b * (size_t)(c->nb + 1));
    c->b[c->nb++] = (block){ t, heading };
}

static void add_id(chapter *c, const char *id)
{
    sl_push(&c->ids, xstrdup(id));
    c->idblk = xrealloc(c->idblk, sizeof(int) * (size_t)c->ids.n);
    c->idblk[c->ids.n - 1] = c->nb;                        /* the paragraph being read (or the next one) */
}

static void parse_xhtml(chapter *c, const char *html)
{
    xs x = { html }; const char *t0, *t1; tag t;
    sbuf cur = { 0 }; int skip = 0, heading = 0, inbody = strstr(html, "<body") == NULL;
    while (1) {
        int more = next_tag(&x, &t0, &t1, &t);
        if (inbody && !skip && t1 > t0) sb_addn(&cur, t0, (size_t)(t1 - t0));
        if (!more) break;
        if (!strcmp(t.name, "body")) { inbody = !t.close; continue; }
        if (!strcmp(t.name, "head") || !strcmp(t.name, "script") || !strcmp(t.name, "style")) {
            if (!t.selfclose) skip += t.close ? -1 : 1;
            if (skip < 0) skip = 0;
            continue;
        }
        if (!inbody || skip) continue;
        if (!t.close) { char *id = attr(&t, "id"); if (id) { if (*id) add_id(c, id); free(id); } }
        int h = t.name[0] == 'h' && t.name[1] >= '1' && t.name[1] <= '6' && !t.name[2];
        if (is_block(t.name)) {
            add_block(c, &cur, heading);
            if (h) heading = !t.close;
        }
    }
    add_block(c, &cur, heading);
    free(cur.s);
}

/* ---------- the book ---------- */
static int find_chapter(const book *b, const char *path)
{
    for (int i = 0; i < b->nch; i++) if (!strcmp(b->ch[i].path, path)) return i;
    return -1;
}

static void add_toc(book *b, char *title, const char *dir, const char *href, int depth)
{
    char *frag = NULL, *path = join_path(dir, href, &frag);
    int ch = find_chapter(b, path);
    free(path);
    squeeze(title);
    if (ch < 0 || !*title) { free(title); free(frag); return; }
    b->toc = xrealloc(b->toc, sizeof *b->toc * (size_t)(b->ntoc + 1));
    b->toc[b->ntoc++] = (tocent){ title, frag, ch, 0, depth };
    if (!b->ch[ch].title) b->ch[ch].title = xstrdup(title);
}

static void parse_nav(book *b, const char *html, const char *dir)
{
    xs x = { html }; const char *t0, *t1; tag t;
    int innav = 0, depth = 0; char *href = NULL; sbuf txt = { 0 }; int ina = 0;
    while (next_tag(&x, &t0, &t1, &t)) {
        if (ina && t1 > t0) sb_addn(&txt, t0, (size_t)(t1 - t0));
        if (!strcmp(t.name, "nav")) {
            if (t.close) { if (innav) break; continue; }
            char *ty = attr(&t, "type");
            if (ty && strstr(ty, "toc")) innav = 1;
            free(ty); continue;
        }
        if (!innav) continue;
        if (!strcmp(t.name, "ol")) depth += t.close ? -1 : 1;
        else if (!strcmp(t.name, "a")) {
            if (!t.close) { free(href); href = attr(&t, "href"); ina = 1; sb_clear(&txt); }
            else if (ina) {
                ina = 0;
                if (href) add_toc(b, decode_entities(txt.s ? txt.s : "", txt.n), dir, href, depth > 0 ? depth - 1 : 0);
                free(href); href = NULL;
            }
        }
    }
    free(href); free(txt.s);
}

static void parse_ncx(book *b, const char *xml, const char *dir)
{
    xs x = { xml }; const char *t0, *t1; tag t;
    int depth = 0, intext = 0; char *label = NULL; sbuf txt = { 0 };
    while (next_tag(&x, &t0, &t1, &t)) {
        if (intext && t1 > t0) sb_addn(&txt, t0, (size_t)(t1 - t0));
        if (!strcasecmp(t.name, "navpoint")) { depth += t.close ? -1 : 1; if (!t.close) { free(label); label = NULL; } }
        else if (!strcmp(t.name, "text")) {
            if (!t.close) { intext = 1; sb_clear(&txt); }
            else if (intext) { intext = 0; free(label); label = decode_entities(txt.s ? txt.s : "", txt.n); }
        } else if (!strcmp(t.name, "content") && !t.close && label) {
            char *src = attr(&t, "src");
            if (src) add_toc(b, label, dir, src, depth > 0 ? depth - 1 : 0);
            else free(label);
            label = NULL; free(src);
        }
    }
    free(label); free(txt.s);
}

typedef struct { char *id, *href, *type, *props; } mitem;

book *book_open(const char *file, int metadata_only)
{
    book *b = xmalloc(sizeof *b);
    memset(b, 0, sizeof *b);
    b->file = xstrdup(file);
    b->zip = read_file(file, &b->zlen);
    if (!b->zip) { b->err = xstrdup("Could not read the file."); return b; }
    char *cont = zip_get(b, "META-INF/container.xml", NULL);
    char *opfpath = NULL;
    if (cont) {
        xs x = { cont }; const char *t0, *t1; tag t;
        while (next_tag(&x, &t0, &t1, &t)) if (!strcmp(t.name, "rootfile") && (opfpath = attr(&t, "full-path"))) break;
        free(cont);
    }
    char *opf = opfpath ? zip_get(b, opfpath, NULL) : NULL;
    if (!opf) { b->err = xstrdup("This does not look like an EPUB book."); free(opfpath); return b; }
    char *dir = dir_of(opfpath);

    mitem *m = NULL; int nm = 0; char *tocid = NULL; strlist spine = { 0 };
    xs x = { opf }; const char *t0, *t1; tag t; char *want = NULL;
    while (next_tag(&x, &t0, &t1, &t)) {
        if (want && t.close) {                             /* end of <dc:title> or <dc:creator> */
            char *v = text_between(t0, t1);
            char **dst = !strcmp(want, "title") ? &b->title : &b->author;
            if (!*dst && *v) *dst = v; else free(v);
            want = NULL; continue;
        }
        if (t.close) continue;
        if ((!strcmp(t.name, "title") || !strcmp(t.name, "creator")) && !t.selfclose) want = !strcmp(t.name, "title") ? "title" : "creator";
        else if (!strcmp(t.name, "item")) {
            m = xrealloc(m, sizeof *m * (size_t)(nm + 1));
            m[nm++] = (mitem){ attr(&t, "id"), attr(&t, "href"), attr(&t, "media-type"), attr(&t, "properties") };
        } else if (!strcmp(t.name, "spine")) { free(tocid); tocid = attr(&t, "toc"); }
        else if (!strcmp(t.name, "itemref")) { char *r = attr(&t, "idref"); if (r) sl_push(&spine, r); }
    }
    if (!b->title) b->title = xstrdup(base_name(file));

    if (!metadata_only) {
        for (int s = 0; s < spine.n; s++)
            for (int i = 0; i < nm; i++)
                if (m[i].id && m[i].href && !strcmp(m[i].id, spine.v[s])) {
                    b->ch = xrealloc(b->ch, sizeof *b->ch * (size_t)(b->nch + 1));
                    memset(&b->ch[b->nch], 0, sizeof b->ch[0]);
                    b->ch[b->nch++].path = join_path(dir, m[i].href, NULL);
                    break;
                }
        for (int i = 0; i < nm && !b->ntoc; i++)           /* EPUB 3 nav first */
            if (m[i].props && strstr(m[i].props, "nav") && m[i].href) {
                char *p = join_path(dir, m[i].href, NULL), *nav = zip_get(b, p, NULL), *ndir = dir_of(p);
                if (nav) parse_nav(b, nav, ndir);
                free(nav); free(p); free(ndir);
            }
        for (int i = 0; i < nm && !b->ntoc; i++)           /* then the EPUB 2 NCX */
            if (m[i].href && ((tocid && m[i].id && !strcmp(m[i].id, tocid)) || (m[i].type && !strcmp(m[i].type, "application/x-dtbncx+xml")))) {
                char *p = join_path(dir, m[i].href, NULL), *ncx = zip_get(b, p, NULL), *ndir = dir_of(p);
                if (ncx) parse_ncx(b, ncx, ndir);
                free(ncx); free(p); free(ndir);
            }
        if (!b->nch) b->err = xstrdup("This book has no chapters.");
    } else {
        int n = 0;
        for (int s = 0; s < spine.n; s++) for (int i = 0; i < nm; i++) if (m[i].id && !strcmp(m[i].id, spine.v[s])) { n++; break; }
        b->nch = n;                                        /* a count only; no chapter list */
        free(b->zip); b->zip = NULL; b->zlen = 0;
    }
    for (int i = 0; i < nm; i++) { free(m[i].id); free(m[i].href); free(m[i].type); free(m[i].props); }
    free(m); free(tocid); sl_free(&spine); free(opf); free(opfpath); free(dir);
    return b;
}

int book_load_chapter(book *b, int i)
{
    if (i < 0 || i >= b->nch || !b->ch) return -1;
    chapter *c = &b->ch[i];
    if (c->loaded) return 0;
    c->loaded = 1;
    if (b->zip) {
        char *html = zip_get(b, c->path, NULL);
        if (html) { parse_xhtml(c, html); free(html); }
    }
    if (!c->nb) {                                          /* keep every chapter at least one block long */
        c->b = xmalloc(sizeof *c->b);
        c->b[0] = (block){ xstrdup(c->path ? "(this part has no text)" : ""), 0 };
        c->nb = 1;
    }
    for (int t = 0; t < b->ntoc; t++)                      /* resolve #fragments now that ids are known */
        if (b->toc[t].chapter == i && b->toc[t].frag)
            for (int k = 0; k < c->ids.n; k++)
                if (!strcmp(c->ids.v[k], b->toc[t].frag)) { b->toc[t].blk = c->idblk[k] < c->nb ? c->idblk[k] : c->nb - 1; break; }
    return 0;
}

void book_free(book *b)
{
    if (!b) return;
    for (int i = 0; i < b->nch && b->ch; i++) {
        chapter *c = &b->ch[i];
        for (int k = 0; k < c->nb; k++) free(c->b[k].text);
        free(c->b); free(c->path); free(c->title); sl_free(&c->ids); free(c->idblk);
    }
    for (int i = 0; i < b->ntoc; i++) { free(b->toc[i].title); free(b->toc[i].frag); }
    free(b->toc); free(b->ch); free(b->file); free(b->title); free(b->author); free(b->err); free(b->zip);
    free(b);
}

/* ---------- .txt and .md files ---------- */
book *text_open(const char *file)
{
    book *b = xmalloc(sizeof *b);
    memset(b, 0, sizeof *b);
    b->file = xstrdup(file);
    b->title = xstrdup(base_name(file));
    size_t n;
    char *s = (char *)read_file(file, &n);
    if (!s) { b->err = xstrdup("Could not read the file."); return b; }
    const char *dot = strrchr(file, '.');
    int md = dot && !strcasecmp(dot, ".md");
    b->ch = xmalloc(sizeof *b->ch); memset(b->ch, 0, sizeof *b->ch);
    b->nch = 1;
    chapter *c = &b->ch[0];
    c->loaded = 1;
    sbuf cur = { 0 };
    char *save = NULL;
    /* paragraphs are separated by blank lines; in Markdown, headings and list items stand alone */
    for (char *line = s, *next; line; line = next) {
        next = strchr(line, '\n');
        if (next) *next++ = 0;
        size_t l = strlen(line); if (l && line[l - 1] == '\r') line[--l] = 0;
        char *p = line; while (*p == ' ' || *p == '\t') p++;
        if (!*p) { add_block(c, &cur, 0); continue; }
        if (md) {
            int hd = 0; while (p[hd] == '#') hd++;
            if (hd && hd <= 6 && (p[hd] == ' ' || !p[hd])) {
                add_block(c, &cur, 0);
                if (!b->toc || 1) {
                    char *ttl = squeeze(xstrdup(p + hd));
                    if (*ttl) {
                        b->toc = xrealloc(b->toc, sizeof *b->toc * (size_t)(b->ntoc + 1));
                        b->toc[b->ntoc++] = (tocent){ xstrdup(ttl), NULL, 0, c->nb, hd - 1 };
                    }
                    free(ttl);
                }
                sb_addn(&cur, p + hd, strlen(p + hd)); add_block(c, &cur, 1);
                continue;
            }
            int list = ((*p == '-' || *p == '*' || *p == '+') && p[1] == ' ');
            if (!list && isdigit((unsigned char)*p)) { char *q = p; while (isdigit((unsigned char)*q)) q++; list = (*q == '.' || *q == ')') && q[1] == ' '; }
            if (list) { add_block(c, &cur, 0); if (*p == '-' || *p == '*' || *p == '+') { sb_addn(&cur, "• ", strlen("• ")); p += 2; } }
        }
        if (cur.n) sb_addn(&cur, " ", 1);
        sb_addn(&cur, p, strlen(p));
    }
    add_block(c, &cur, 0);
    (void)save;
    free(cur.s); free(s);
    if (!c->nb) { c->b = xmalloc(sizeof *c->b); c->b[0] = (block){ xstrdup("(empty file)"), 0 }; c->nb = 1; }
    return b;
}
