/* views.c: the frame, the header, the day view (People / Places / Things) and the month view.
 * Same layout and formulas as the prototype (sant-os.sh v0.9.1). */
#include <dirent.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "sant_os.h"

static const char *TITLE_1 = "█▄ █ █▀█ █ █ █▀█ █▀";        /* "Nouns" in two rows of block letters */
static const char *TITLE_2 = "█ ▀█ █▄█ █▄█ █ █ ▄█";
enum { TITLE_ROW = 4, TITLE_COL = 4, GAP = 12, PEOPLE = 0, PLACES = 1, THINGS_ITEM = 2, LABW = 8, PW_MIN = 30, PW_MAX = 48 };
static const char *ITEMS[3] = { "People", "Places", "Things" };
static const char *MONTHS[12] = { "JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE", "JULY", "AUGUST",
                                  "SEPTEMBER", "OCTOBER", "NOVEMBER", "DECEMBER" };
static const char *DAYNAMES[7] = { "MONDAY", "TUESDAY", "WEDNESDAY", "THURSDAY", "FRIDAY", "SATURDAY", "SUNDAY" };
static const char *MOON[8] = { "🌑", "🌒", "🌓", "🌔", "🌕", "🌖", "🌗", "🌘" };

static int TH, TN;                                         /* the time now, hours and minutes */

/* ---------- colour: one per kind of noun (Nord palette, nordtheme.com) ----------
 * Text colour only; secondary text stays dim. Background and normal text come from the terminal. */
static const uint32_t HUE[3] = { 0xd08770, 0xa3be8c, 0x88c0d0 };   /* People nord12, Places nord14, Things nord8 */
#define hue_now(item) HUE[item]
#define LIBRARY_NAME "DATA"                               /* B from the calendar: every file */
#define LIBRARY_LABEL "Data"
static int block_text(int y, int x, const char *text, int draw);

void update_today(void)
{
    time_t t = time(NULL); struct tm tm;
    localtime_r(&t, &tm);
    TH = tm.tm_hour; TN = tm.tm_min;
    TODAY = days_from_civil(tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday);
}

static void center(int row, const char *s) { scr_put(row, (W - str_width(s)) / 2, s, 0); }

/* Battery as one heart that changes colour every 25%: 💚 💛 🧡 ❤. Empty when there is no battery.
 * SANT_BATTERY names a capacity file instead (for tests). */
static const char *battery_heart(void)
{
    static const char *H4[4] = { "❤", "🧡", "💛", "💚" };   /* ❤ is drawn with VS16 (term.c) */
    const char *env = getenv("SANT_BATTERY");
    int cap = -1;
    char p[300], t[32];
    FILE *f;
    if (env && *env) { if ((f = fopen(env, "r"))) { if (fscanf(f, "%d", &cap) != 1) cap = -1; fclose(f); } }
    else {
        DIR *d = opendir("/sys/class/power_supply"); struct dirent *de;
        while (d && cap < 0 && (de = readdir(d))) {
            if (de->d_name[0] == '.') continue;
            snprintf(p, sizeof p, "/sys/class/power_supply/%s/type", de->d_name);
            if (!(f = fopen(p, "r"))) continue;
            int bat = fgets(t, sizeof t, f) && !strncmp(t, "Battery", 7); fclose(f);
            snprintf(p, sizeof p, "/sys/class/power_supply/%s/capacity", de->d_name);
            if (bat && (f = fopen(p, "r"))) { if (fscanf(f, "%d", &cap) != 1) cap = -1; fclose(f); }
        }
        if (d) closedir(d);
    }
    if (cap < 0) return "";
    return H4[cap > 75 ? 3 : cap > 50 ? 2 : cap > 25 ? 1 : 0];
}

static void draw_header(void)
{
    char line[256];
    i64 y; int m, d;
    update_today();
    civil_from_days(SELDAY, &y, &m, &d);
    const char *moon = MOON[moon_phase8(SELDAY * 86400 + 43200)], *heart = battery_heart();
    if (SELDAY == TODAY) {
        char weather[200] = "";
        const char *wf = getenv("SANT_WEATHER_FILE");
        char *def = NULL;
        if (!wf || !*wf) {
            const char *xdg = getenv("XDG_DATA_HOME"), *home = getenv("HOME");
            def = xdg && *xdg ? xasprintf("%s/sant-os/weather", xdg) : xasprintf("%s/.local/share/sant-os/weather", home ? home : "");
            wf = def;
        }
        FILE *f = fopen(wf, "r");
        if (f) {
            char raw[400] = "";
            if (fgets(raw, sizeof raw, f)) {               /* first line, plain text only, at most 40 characters */
                size_t k = 0; int chars = 0; uint32_t c;
                for (const char *p = raw; *p && chars < 40; ) {
                    size_t n = utf8_decode(p, &c);
                    if (c >= 32 && c != 127 && k + n < sizeof weather) { memcpy(weather + k, p, n); k += n; chars++; }
                    p += n;
                }
                weather[k] = 0;
            }
            fclose(f);
        }
        free(def);
        snprintf(line, sizeof line, "%04lld.%02d.%02d  %02d:%02d  %s%s%s%s%s", (long long)y, m, d, TH, TN, moon,
                 *heart ? "  " : "", heart, *weather ? "  " : "", weather);
    } else {
        snprintf(line, sizeof line, "%04lld.%02d.%02d  %s%s%s", (long long)y, m, d, moon, *heart ? "  " : "", heart);
    }
    center(1, line);
}

void draw_frame(void)
{
    scr_put(0, 0, "┌", 0); scr_fill(0, 1, "─", W - 2, 0); scr_put(0, W - 1, "┐", 0);
    for (int y = 1; y < H - 1; y++) { scr_put(y, 0, "│", 0); scr_put(y, W - 1, "│", 0); }
    scr_put(H - 1, 0, "└", 0); scr_fill(H - 1, 1, "─", W - 2, 0); scr_put(H - 1, W - 1, "┘", 0);
    char v[32]; snprintf(v, sizeof v, " v%s ", SANT_VERSION);
    scr_put(H - 1, W - 2 - (int)strlen(v), v, 0);         /* ends two cells before the corner, like the prototype */
    scr_fill(2, 3, "─", W - 6, 0);
    draw_header();
}

void draw_msg(const char *help, const char *right)
{
    int maxw = W - 6;
    if (right && *right) {
        int rw = str_width(right);
        scr_put(H - 2, W - 3 - rw, right, A_DIM);
        maxw -= rw + 2;
    }
    if (!*MSG && !SHOW_HELP) return;
    char *s = str_clip(*MSG ? MSG : help, maxw > 2 ? maxw : 2);
    scr_put(H - 2, 3, s, A_DIM);
    free(s);
}

/* ---------- layout of the list and the pane ---------- */
static int Y0, Y1, Ltop, Lbot, IH, SLOTS, LX, LW, PX, PW;

static void compute_layout(void)
{
    Y0 = H * 3 / 10; if (Y0 < 5) Y0 = 5;
    Y1 = Y0 + 3; Ltop = Y1 + 2; Lbot = H - 4;
    int rows = Lbot - Ltop + 1;
    IH = rows >= 6 ? 2 : 1;
    SLOTS = rows / IH; if (SLOTS < 1) SLOTS = 1;
    static const int lws[3] = { 24, 20, 16 };
    for (int i = 0; i < 3; i++) {                          /* the list sits under the centred item */
        LW = lws[i]; LX = W / 2 - 4;
        PX = LX + LW + 3; PW = W - 3 - PX;
        if (PW >= PW_MIN) break;
    }
    if (PW < PW_MIN) {                                     /* narrow screen: slide the list left to make room */
        PW = PW_MIN; PX = W - 3 - PW; LX = PX - LW - 3;
        if (LX < 3) { LX = 3; LW = PX - 3 - LX; }
    }
    if (PW > PW_MAX) PW = PW_MAX;
}

/* ---------- the detail pane ---------- */
typedef struct { char *label; int indent; char *text; char style; } pline;   /* style: b bold, d dim, n normal, r rule */
static pline *PL; static int NPL;

static void pane_reset(void)
{
    for (int i = 0; i < NPL; i++) { free(PL[i].label); free(PL[i].text); }
    NPL = 0;
}
static void pane_add(const char *label, int indent, const char *text, char style)
{
    PL = xrealloc(PL, sizeof *PL * (size_t)(NPL + 1));
    PL[NPL++] = (pline){ xstrdup(label), indent, xstrdup(text), style };
}
static void pane_text(const char *label, int indent, const char *text, int width, char style)
{
    strlist w = { 0 };
    wrap_text(text, width, &w);
    for (int i = 0; i < w.n; i++) pane_add(i ? "" : label, indent, w.v[i], style);
    sl_free(&w);
}

static char *replace_all(const char *s, const char *from, const char *to)
{
    size_t fl = strlen(from), tl = strlen(to), n = 0;
    for (const char *p = s; (p = strstr(p, from)); p += fl) n++;
    char *o = xmalloc(strlen(s) + n * tl + 1), *q = o;
    for (const char *p = s; *p; ) {
        if (!strncmp(p, from, fl)) { memcpy(q, to, tl); q += tl; p += fl; } else *q++ = *p++;
    }
    *q = 0; return o;
}

static void build_person_pane(const contact *c, int w)
{
    int tw = w - LABW;
    const char *note = NULL;
    pane_reset();
    pane_text("", 0, c->name, w, 'b');
    pane_add("", 0, "", 'r');
    for (int i = 0; i < c->nf; i++) {
        const vfield *f = &c->f[i];
        if (!strcmp(f->kind, "note")) { note = f->value; continue; }
        char *v = replace_all(f->value, "\036", " / ");
        char *txt = *f->label ? xasprintf("%s (%s)", v, f->label) : xstrdup(v);
        const char *kind = !strcmp(f->kind, "nick") ? "aka" : !strcmp(f->kind, "rev") ? "updated" : f->kind;
        pane_text(kind, LABW, txt, tw, 'n');
        free(v); free(txt);
    }
    if (note) {
        pane_add("", 0, "", 'r');
        char *n = replace_all(note, "\036", "\n");
        pane_text("", 0, n, w, 'n');
        free(n);
    }
    pane_add("", 0, "", 'n');
    pane_text("file", LABW, c->src, tw, 'd');
}

static void file_summary(void)
{
    static const struct { const char *l; int t; const char *what; } S[] = {
        { "vcf", F_VCF, "contact files" }, { "ics", F_ICS, "calendar files" }, { "csv", F_CSV, "tables" },
        { "md", F_MD, "notes" }, { "txt", F_TXT, "text files" }, { "epub", F_EPUB, "books" },
        { "img", F_IMG, "pictures" }, { "mkv", F_MKV, "videos" }, { "flac", F_FLAC, "audio files" },
        { "ffv1", F_FFV1, "video files" },
    };
    for (size_t i = 0; i < sizeof S / sizeof S[0]; i++) {
        char *t = xasprintf("%d %s", FS.f[S[i].t].n, S[i].what);
        pane_add(S[i].l, LABW, t, 'd');
        free(t);
    }
}

static void build_info_pane(int w)
{
    pane_reset();
    pane_text("", 0, ITEMS[ITEM], w, 'b');
    pane_add("", 0, "", 'r');
    pane_text("", 0, "Not built yet.", w, 'n');
    pane_add("", 0, "", 'n');
    if (FS.root) {
        char *t = xasprintf("Looking in %s", FS.root);
        pane_text("", 0, t, w, 'd'); free(t);
        pane_add("", 0, "", 'n');
        file_summary();
    }
}

static void no_folder_text(int w, const char *what)
{
    if (FS.err) pane_text("", 0, FS.err, w, 'n');
    else if (!FS.root) pane_text("", 0, "No folder found. Make a folder named sample next to this program, or start with: sant_os /path/to/folder", w, 'n');
    else { char *t = xasprintf("No %s found in %s", what, FS.root); pane_text("", 0, t, w, 'n'); free(t); }
}

static void build_empty_pane(int w)
{
    pane_reset();
    if (ITEM == PEOPLE) { pane_text("", 0, "No contacts yet", w, 'b'); pane_add("", 0, "", 'r'); no_folder_text(w, ".vcf files"); }
    else { pane_text("", 0, "Nothing here yet", w, 'b'); pane_add("", 0, "", 'r'); no_folder_text(w, "books, pictures or notes"); }
}

static void build_thing_pane(thing *t, int w)
{
    int tw = w - LABW;
    thing_meta(t);
    pane_reset();
    pane_text("", 0, t->title, w, 'b');
    pane_add("", 0, "", 'r');
    if (t->err) pane_text("", 0, t->err, w, 'n');
    if (t->kind == T_BOOK) {
        if (t->author) pane_text("by", LABW, t->author, tw, 'n');
        if (t->nch) { char *s = xasprintf("%d %s", t->nch, t->nch == 1 ? "part" : "parts"); pane_text("length", LABW, s, tw, 'n'); free(s); }
    } else if (t->kind == T_PORT) {
        pane_text("type", LABW, "game", tw, 'n');
    } else if (t->kind == T_PICTURE) {
        if (t->w) { char *s = xasprintf("%d × %d pixels", t->w, t->h); pane_text("size", LABW, s, tw, 'n'); free(s); }
    } else {
        pane_text("type", LABW, strstr(t->file, ".md") || strstr(t->file, ".MD") ? "Markdown note" : "text", tw, 'n');
    }
    if (t->dated) {
        i64 y; int m, d; civil_from_days(t->day, &y, &m, &d);
        char *s = xasprintf("%d %s %lld", d, MONTHS[m - 1], (long long)y);
        pane_text("day", LABW, s, tw, 'n'); free(s);
    }
    if (t->kind != T_PICTURE && t->kind != T_PORT) {
        place p = state_get(FS.root, t->file);
        if (p.chapter || p.blk) {
            char *s = t->kind == T_BOOK && t->nch ? xasprintf("part %d of %d", p.chapter + 1, t->nch) : xasprintf("paragraph %d", p.blk + 1);
            pane_text("place", LABW, s, tw, 'n'); free(s);
        }
    }
    pane_add("", 0, "", 'n');
    pane_text("file", LABW, base_name(t->file), tw, 'd');
    pane_add("", 0, "", 'n');
    pane_text("", 0, t->kind == T_PICTURE ? "[A] to look" : t->kind == T_PORT ? "[A] to play" : "[A] to read", w, 'd');
}

static void draw_pane_lines(void)
{
    int avail = Lbot - Ltop + 1;
    for (int r = 0; r < NPL && r < avail; r++) {
        int y = Ltop + r;
        if (NPL > avail && r == avail - 1) {
            char t[48]; snprintf(t, sizeof t, "… %d more lines", NPL - r);
            scr_put(y, PX, t, A_DIM);
            break;
        }
        int x = PX;
        if (*PL[r].label) {
            char l[64]; snprintf(l, sizeof l, "%-7s ", PL[r].label);
            scr_put(y, x, l, A_DIM); x += str_width(l);
        } else x += PL[r].indent;
        switch (PL[r].style) {
        case 'b': scr_color(hue_now(ITEM)); scr_put(y, x, PL[r].text, A_BOLD); scr_color(0); break;
        case 'd': scr_put(y, x, PL[r].text, A_DIM); break;
        case 'r': scr_fill(y, x, "─", PW, A_DIM); break;
        default:  scr_put(y, x, PL[r].text, 0);
        }
    }
}

/* ---------- day view, and the library (B from the calendar) ----------
 * The day view lists the things whose names start with that day (YYYY-MM-DD_...); the library
 * lists every thing, undated ones and games included. */
static int *TV, NTV, LIBSEL;
#define LIB (VIEW == V_LIBRARY)

int shown_things(const int **v)
{
    TV = xrealloc(TV, sizeof *TV * (size_t)(NTHINGS + 1));
    NTV = 0;
    for (int i = 0; i < NTHINGS; i++)
        if (LIB || (THINGS[i].dated && THINGS[i].day == SELDAY)) TV[NTV++] = i;
    *v = TV;
    return NTV;
}

static int *selp(void) { return LIB ? &LIBSEL : &LSEL[ITEM]; }
void list_select(int i) { *selp() = i; }

static int list_count(void)
{
    const int *v;
    if (LIB || ITEM == THINGS_ITEM) return shown_things(&v);
    if (ITEM == PEOPLE) return PEOPLE_LIST.n;
    return 0;
}

static void draw_items(void)
{
    /* The row slides: the selected item is always in the middle, the others keep their order
     * on either side. Nothing wraps around. */
    for (int i = 0; i < 3; i++) {
        char text[32]; snprintf(text, sizeof text, " %s ", ITEMS[i]);
        int len = (int)strlen(text);
        int x = W / 2 + (i - ITEM) * GAP - len / 2;
        if (x < 1 || x + len > W - 1) continue;
        scr_color(hue_now(i));
        scr_put(Y1, x, text, i == ITEM ? A_REV | A_BOLD : 0);
        scr_color(0);
    }
}

static void row_text(int i, const char **name, char **sub)
{
    if (ITEM == PEOPLE && !LIB) { *name = PEOPLE_LIST.v[i].name; *sub = xstrdup(PEOPLE_LIST.v[i].sub); return; }
    thing *t = &THINGS[TV[i]];
    thing_meta(t);
    *name = t->title;
    if (t->kind == T_BOOK) *sub = xstrdup(t->author ? t->author : "book");
    else if (t->kind == T_PICTURE) *sub = t->w ? xasprintf("picture, %d × %d", t->w, t->h) : xstrdup("picture");
    else if (t->kind == T_PORT) *sub = xstrdup("game");
    else *sub = xstrdup("note");
}

static void draw_list(void)
{
    for (int y = Ltop; y <= Lbot; y++) scr_put(y, PX - 2, "│", A_DIM);
    int n = list_count(), sel = *selp();
    if (n > 0) {
        if (sel >= n) { sel = n - 1; *selp() = sel; }
        /* The selected row is always the top slot, so the list rises as you press Down. */
        for (int k = 0; k < SLOTS && sel + k < n; k++) {
            int i = sel + k, y = Ltop + k * IH;
            const char *nm; char *sub;
            row_text(i, &nm, &sub);
            char *name = str_clip(nm, LW - 2);
            char *t = xasprintf(k == 0 ? " %s " : " %s", name);
            scr_color(hue_now(ITEM));
            scr_put(y, LX, t, k == 0 ? A_REV | A_BOLD : 0);
            scr_color(0);
            if (IH == 2) {                                 /* dim, and fading with the day like the names */
                char *s = str_clip(sub, LW - 2);
                scr_put(y + 1, LX + 1, s, A_DIM);
                free(s);
            }
            free(t); free(name); free(sub);
        }
        char t[32];
        if (sel > 0) { snprintf(t, sizeof t, "▲ %d", sel); scr_put(Ltop - 1, LX, t, A_DIM); }
        int below = n - sel - SLOTS;
        if (below > 0) { snprintf(t, sizeof t, "▼ %d", below); scr_put(Lbot + 1, LX, t, A_DIM); }
        if (ITEM == PEOPLE && !LIB) build_person_pane(&PEOPLE_LIST.v[sel], PW);
        else build_thing_pane(&THINGS[TV[sel]], PW);
    } else if (ITEM == PEOPLE || ITEM == THINGS_ITEM || LIB) {
        scr_put(Ltop, LX, ITEM == PEOPLE && !LIB ? "(no contacts)" : LIB ? "(nothing yet)" : "(nothing this day)", A_DIM);
        build_empty_pane(PW);
    } else {
        build_info_pane(PW);
    }
    draw_pane_lines();
}

void draw_day(void)
{
    compute_layout();
    draw_frame();
    if (LIB) {
        int it = ITEM; ITEM = THINGS_ITEM;                 /* the library is all things, in Things' colour */
        block_text(TITLE_ROW, TITLE_COL, LIBRARY_NAME, 1);
        draw_list();
        ITEM = it;
        draw_msg("[A] Open  [B] Calendar  [Start] Today  [Menu] Settings", NULL);
        return;
    }
    scr_put(TITLE_ROW, TITLE_COL, TITLE_1, 0);
    scr_put(TITLE_ROW + 1, TITLE_COL, TITLE_2, 0);
    draw_items();
    draw_list();
    draw_msg("[A] Open  [B] Month  [L/R] Day  [Start] Today  [Menu] Settings", NULL);
}

/* L1/R1 move a day on the home and month screens (L2/R2 are kept for the public/private switch) */
static void day_step(int k)
{
    SELDAY += k == K_PGUP ? -1 : k == K_PGDN ? 1 : 0;
}

void day_key(int k)
{
    int n = list_count(), *s = selp();
    switch (k) {
    case K_LEFT:  if (!LIB && ITEM > 0) ITEM--; break;
    case K_RIGHT: if (!LIB && ITEM < 2) ITEM++; break;
    case K_DOWN:  if (*s < n - 1) (*s)++; break;
    case K_UP:    if (*s > 0) (*s)--; break;
    case K_ENTER:
        if (n > 0 && (LIB || ITEM == THINGS_ITEM)) {
            thing *t = &THINGS[TV[*s]];
            HOME_VIEW = VIEW;
            if (t->kind == T_PICTURE) picture_open(TV[*s]);
            else if (t->kind == T_PORT) port_play(t->file);
            else if (reader_open(t->file, t->kind) == 0) VIEW = V_READER;
        } else if (n > 0) snprintf(MSG, sizeof MSG, "%s: full view not built yet", PEOPLE_LIST.v[*s].name);
        else if (ITEM == PLACES) snprintf(MSG, sizeof MSG, "%s: not built yet", ITEMS[ITEM]);
        break;
    case K_BACK:  VIEW = V_MONTH; break;
    default:      if (!LIB) day_step(k);
    }
}

/* ---------- month view ---------- */
static void hline(int row, int gl, int cw, const char *l, const char *mid, const char *r)
{
    int x = gl;
    scr_put(row, x++, l, 0);
    for (int k = 0; k < 7; k++) {
        scr_fill(row, x, "─", cw, 0); x += cw;
        scr_put(row, x++, k < 6 ? mid : r, 0);
    }
}

/* Block letters, two rows tall, like the "Nouns" title. Each glyph is a 4-pixel-tall bitmap, one
 * string per pixel row ('#' on); two pixel rows make one text row of █ ▀ ▄. */
static const char *BLOCKS[] = {
    "A###|#.#|###|#.#", "B##.|###|#.#|###", "C###|#..|#..|###", "D##.|#.#|#.#|##.", "E###|##.|#..|###",
    "F###|##.|#..|#..", "G###|#..|#.#|###", "H#.#|###|#.#|#.#", "I###|.#.|.#.|###", "J..#|..#|#.#|###",
    "K#.#|##.|#.#|#.#", "L#..|#..|#..|###", "M#...#|##.##|#.#.#|#...#", "N#..#|##.#|#.##|#..#",
    "O###|#.#|#.#|###", "P###|#.#|###|#..", "Q###|#.#|###|..#", "R###|#.#|##.|#.#", "S###|#..|..#|###",
    "T###|.#.|.#.|.#.", "U#.#|#.#|#.#|###", "V#.#|#.#|#.#|.#.", "W#...#|#.#.#|##.##|#...#", "X#.#|.#.|.#.|#.#",
    "Y#.#|#.#|.#.|.#.", "Z###|..#|#..|###", "0###|#.#|#.#|###", "1.#.|##.|.#.|###", "2##.|..#|#..|###",
    "3###|.##|..#|###", "4#.#|#.#|###|..#", "5###|##.|..#|##.", "6#..|###|#.#|###", "7###|..#|.#.|.#.",
    "8###|###|#.#|###", "9###|#.#|###|..#", " ..|..|..|..",
};

/* Draws text in block letters at (y, x), or only measures it when draw is 0. Returns the width. */
static int block_text(int y, int x, const char *text, int draw)
{
    int w = 0;
    for (const char *c = text; *c; c++) {
        const char *g = NULL;
        for (size_t i = 0; i < sizeof BLOCKS / sizeof BLOCKS[0]; i++) if (BLOCKS[i][0] == *c) { g = BLOCKS[i] + 1; break; }
        if (!g) continue;
        const char *row[4]; row[0] = g;
        for (int r = 1; r < 4; r++) row[r] = strchr(row[r - 1], '|') + 1;
        int gw = (int)(strchr(g, '|') - g);
        for (int k = 0; draw && k < gw; k++)
            for (int half = 0; half < 2; half++) {
                int top = row[half * 2][k] == '#', bot = row[half * 2 + 1][k] == '#';
                scr_put(y + half, x + w + k, top && bot ? "█" : top ? "▀" : bot ? "▄" : " ", 0);
            }
        w += gw + 1;
    }
    return w > 0 ? w - 1 : 0;
}

void draw_month(void)
{
    draw_frame();
    update_today();
    i64 y; int m, d;
    civil_from_days(SELDAY, &y, &m, &d);
    int off = weekday_mon0(days_from_civil(y, m, 1));
    int mlen = month_len(y, m);
    int weeks = (off + mlen + 6) / 7;
    int cw = (W - 16) / 7; if (cw > 16) cw = 16; if (cw < 3) cw = 3;
    /* "Calendar" in block letters where the day view has "Nouns", then the month name and year,
     * the weekday names and the grid. On a short screen (large text) the block title is left out. */
    int title = H >= 24;
    int mrow = title ? 7 : 3, top = mrow + 2;
    int ch = (H - top - 3) / 6 - 1; if (ch < 1) ch = 1;   /* sized for 6 weeks so it never jumps */
    int gw = 7 * cw + 8, GL = (W - gw) / 2; if (GL < 1) GL = 1;
    char t[64];
    if (title) block_text(TITLE_ROW, TITLE_COL, "CALENDAR", 1);
    snprintf(t, sizeof t, "%s %lld", MONTHS[m - 1], (long long)y);
    scr_put(mrow, GL, t, A_BOLD);
    for (int i = 0; i < 7; i++) {                          /* full names if WEDNESDAY fits, else MON TUE ... */
        snprintf(t, sizeof t, "%.*s", cw < 10 ? 3 : 9, DAYNAMES[i]);
        scr_put(mrow + 1, GL + i * (cw + 1) + 2, t, 0);
    }
    for (int j = 0; j < weeks; j++) {
        int ry = top + j * (ch + 1);
        if (j == 0) hline(ry, GL, cw, "┌", "┬", "┐"); else hline(ry, GL, cw, "├", "┼", "┤");
        for (int r = 0; r < ch; r++) {
            int x = GL, yy = ry + 1 + r;
            scr_put(yy, x++, "│", 0);
            for (int c = 0; c < 7; c++) {
                int dnum = j * 7 + c - off + 1;
                if (r == 0 && dnum >= 1 && dnum <= mlen) {
                    snprintf(t, sizeof t, "%d", dnum);
                    i64 day = SELDAY - (d - 1) + (dnum - 1);
                    scr_put(yy, x + 1, t, day == TODAY ? A_UNDER : 0);
                    int nd = 0;                            /* how many things that day: "•3" */
                    for (int i = 0; i < NTHINGS; i++) nd += THINGS[i].dated && THINGS[i].day == day;
                    if (nd) {
                        char c[16]; snprintf(c, sizeof c, "•%d", nd);
                        int cx = x + 2 + (int)strlen(t);
                        if (cx + (int)strlen(c) - 2 <= x + cw) { scr_color(HUE[THINGS_ITEM]); scr_put(yy, cx, c, 0); scr_color(0); }
                    }
                }
                x += cw;
                scr_put(yy, x++, "│", 0);
            }
        }
    }
    hline(top + weeks * (ch + 1), GL, cw, "└", "┴", "┘");
    /* heavy border around the selected day */
    int sel = off + d - 1;
    int x0 = GL + (sel % 7) * (cw + 1), x1 = x0 + cw + 1;
    int y0 = top + (sel / 7) * (ch + 1), y1 = y0 + ch + 1;
    scr_put(y0, x0, "┏", 0); scr_fill(y0, x0 + 1, "━", cw, 0); scr_put(y0, x1, "┓", 0);
    for (int yy = y0 + 1; yy < y1; yy++) { scr_put(yy, x0, "┃", 0); scr_put(yy, x1, "┃", 0); }
    scr_put(y1, x0, "┗", 0); scr_fill(y1, x0 + 1, "━", cw, 0); scr_put(y1, x1, "┛", 0);
    snprintf(t, sizeof t, "%d", d);
    scr_put(y0 + 1, x0 + 2, t, A_BOLD);                    /* keep the selected number bold */
    draw_msg("[A] Open day  [←→] Day  [↑↓] Week  [B] " LIBRARY_LABEL, NULL);
}

void month_key(int k)
{
    switch (k) {
    case K_LEFT:  SELDAY -= 1; break;
    case K_RIGHT: SELDAY += 1; break;
    case K_UP:    SELDAY -= 7; break;
    case K_DOWN:  SELDAY += 7; break;
    case K_ENTER: VIEW = V_DAY; break;
    case K_BACK:  VIEW = V_LIBRARY; break;
    default:      day_step(k);
    }
}
