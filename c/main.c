/* Sant OS: a text-first interface for the handheld.
 *
 *   sant_os [folder]             the folder holds your files (.vcf .ics .csv .md .txt .epub
 *                                .png .jpg .gif .bmp .mkv .flac .ffv1). Without one it uses
 *                                $SANT_ROOT, then "sample" or "sample-files" next to the program,
 *                                then ~/sant-files.
 *   sant_os --contacts [folder]  print the parsed contacts and exit
 *   sant_os --selftest           check the date math and exit
 *   sant_os --version
 *
 * Day view    ←→ People / Places / Things   ↑↓ browse   Enter open   Delete up (month view)
 * Month view  arrows move by day and week   Enter open the day   Delete up
 * Things      books and notes open in the reader (f focus mode, c contents); pictures fill the screen
 * q quits.  Fully offline: no network connections of any kind. */
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <time.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
#include "sant_os.h"

fileset FS;
contacts PEOPLE_LIST;
thing *THINGS; int NTHINGS;
int VIEW = V_DAY, ITEM = 0, LSEL[3];
i64 SELDAY, TODAY;
char MSG[512];
int SHOW_HELP = 1, HOME_VIEW = V_DAY;

static volatile sig_atomic_t winch, quit;
static void on_winch(int s) { (void)s; winch = 1; }
static void on_quit(int s) { (void)s; quit = 1; }

/* ---------- things: books, then pictures, then notes, each sorted by name ---------- */
static void add_thing(int kind, const char *file)
{
    THINGS = xrealloc(THINGS, sizeof *THINGS * (size_t)(NTHINGS + 1));
    thing *t = &THINGS[NTHINGS++];
    memset(t, 0, sizeof *t);
    t->kind = kind; t->file = xstrdup(file); t->title = xstrdup(base_name(file));
    /* the day it belongs to: a name starting YYYY.MM.DD (Daniel's naming: "2026.12.24.18.00 - Dinner -
     * Mum.ics"), or YYYY-MM-DD; then the end, or '.', ' ', '-' or '_' */
    const char *b = t->title;
    int ok = strlen(b) >= 10 && (b[4] == '.' || b[4] == '-') && b[7] == b[4] && (!b[10] || strchr(". -_", b[10]));
    for (int i = 0; ok && i < 10; i++) if (i != 4 && i != 7 && (b[i] < '0' || b[i] > '9')) ok = 0;
    if (ok) {
        int y = atoi(b), m = atoi(b + 5), d = atoi(b + 8);
        if (m >= 1 && m <= 12 && d >= 1 && d <= month_len(y, m)) { t->dated = 1; t->day = days_from_civil(y, m, d); }
    }
    if (kind == T_PORT) { char *e = strrchr(t->title, '.'); if (e) *e = 0; }
}

static int by_base(const void *a, const void *b)
{
    const char *x = *(char *const *)a, *y = *(char *const *)b;
    int c = strcasecmp(base_name(x), base_name(y));
    return c ? c : strcmp(x, y);
}

void build_things(void)
{
    for (int i = 0; i < FS.f[F_EPUB].n; i++) add_thing(T_BOOK, FS.f[F_EPUB].v[i]);
    for (int i = 0; i < FS.f[F_IMG].n; i++) add_thing(T_PICTURE, FS.f[F_IMG].v[i]);
    strlist notes = { 0 };
    for (int i = 0; i < FS.f[F_MD].n; i++) sl_push(&notes, xstrdup(FS.f[F_MD].v[i]));
    for (int i = 0; i < FS.f[F_TXT].n; i++) sl_push(&notes, xstrdup(FS.f[F_TXT].v[i]));
    if (notes.n > 1) qsort(notes.v, (size_t)notes.n, sizeof(char *), by_base);
    for (int i = 0; i < notes.n; i++) add_thing(T_NOTE, notes.v[i]);
    sl_free(&notes);
    for (int i = 0; i < FS.f[F_SH].n; i++) add_thing(T_PORT, FS.f[F_SH].v[i]);
}

/* ---------- the files card: Sant OS follows it in and out ----------
 * SANT_CARD is where the files card mounts (the TF2 slot), SANT_HOME the system card's folder. */
static int mounted(const char *dir)
{
    FILE *f = fopen("/proc/self/mounts", "r");
    char line[1024], mp[512]; int yes = 0;
    while (f && !yes && fgets(line, sizeof line, f)) yes = sscanf(line, "%*s %511s", mp) == 1 && !strcmp(mp, dir);
    if (f) fclose(f);
    return yes;
}

static const char *pick_root(const char *arg)
{
    const char *c = getenv("SANT_CARD"), *h = getenv("SANT_HOME");
    if (arg) return arg;
    if (c && *c && mounted(c)) return c;
    return h && *h ? h : NULL;                             /* NULL: $SANT_ROOT, then the usual places */
}

static void load_all(const char *root, const char *argv0)
{
    for (int i = 0; i < NTHINGS; i++) { free(THINGS[i].file); free(THINGS[i].title); free(THINGS[i].author); free(THINGS[i].err); }
    NTHINGS = 0;
    free(FS.root); free(FS.err);
    resolve_root(&FS, root, argv0);
    scan_files(&FS);
    PEOPLE_LIST = (contacts){ 0 };                         /* the old list is left behind: a card swap is rare */
    load_contacts(&FS.f[F_VCF], &PEOPLE_LIST);
    build_things();
    memset(LSEL, 0, sizeof LSEL);
}

/* ---------- games: a port's .sh runs through sant_play, which pauses Sant OS until the game ends ---------- */
void port_play(const char *file)
{
    sound_pause(1);                                        /* the game gets the sound device */
    pid_t pid = fork();
    if (pid == 0) {
        int fd = open("/dev/null", O_RDWR);
        if (fd >= 0) { dup2(fd, 0); dup2(fd, 1); dup2(fd, 2); }
        execlp("sant_play", "sant_play", file, (char *)NULL);
        _exit(127);
    }
    int st = 0, w = pid > 0 ? waitpid(pid, &st, 0) : -1;
    sound_pause(0);
    if (pid < 0 || w < 0 || !WIFEXITED(st) || WEXITSTATUS(st))
        snprintf(MSG, sizeof MSG, pid > 0 && WIFEXITED(st) && WEXITSTATUS(st) == 127 ? "Games are not installed on this system." : "The game could not start.");
    else snprintf(MSG, sizeof MSG, "Starting %s…", base_name(file));
}

void thing_meta(thing *t)
{
    if (t->meta) return;
    t->meta = 1;
    if (t->kind == T_BOOK) {
        book *b = book_open(t->file, 1);
        if (b->err) t->err = xstrdup(b->err);
        else {
            free(t->title); t->title = xstrdup(b->title);
            if (b->author) t->author = xstrdup(b->author);
            t->nch = b->nch;
        }
        book_free(b);
    } else if (t->kind == T_PICTURE) {
        if (!image_info(t->file, &t->w, &t->h)) t->err = xstrdup("This picture could not be read.");
    }
}

/* ---------- pictures ---------- */
static int PIC;

void picture_open(int i)
{
    int r = image_show(THINGS[i].file);
    if (r == 0) { PIC = i; VIEW = V_IMAGE; return; }
    image_hide();
    VIEW = HOME_VIEW;
    if (r == -1) snprintf(MSG, sizeof MSG, "Pictures show on the handheld's own screen (no framebuffer here).");
    else snprintf(MSG, sizeof MSG, "This picture could not be read.");
}

void picture_key(int k)
{
    int step = k == K_RIGHT || k == K_DOWN || k == K_PGDN ? 1 : k == K_LEFT || k == K_UP || k == K_PGUP ? -1 : 0;
    if (step) {
        const int *v; int n = shown_things(&v), at = 0;      /* the next picture in the list on screen */
        while (at < n && v[at] != PIC) at++;
        for (int i = at + step; i >= 0 && i < n; i += step)
            if (THINGS[v[i]].kind == T_PICTURE) {
                if (image_show(THINGS[v[i]].file) == 0) { PIC = v[i]; list_select(i); }
                break;
            }
        return;
    }
    if (k == K_BACK || k == K_ENTER) { image_hide(); VIEW = HOME_VIEW; }
}

/* ---------- settings (the Menu button) ----------
 * Text size is foot's font size, so it only works on the kiosk display: the choice is saved in
 * $SANT_HOME/.sant_os/settings on the system card (whichever card holds the files), and Sant OS restarts in a new foot window with that size
 * (the kiosk's session script reads the file; see nixos/kiosk.nix). */
static const char *SIZES[] = { "small", "medium", "large" };
static const char *SIZE_NOTE[] = { "80 × 30 characters", "64 × 24 characters", "53 × 20 characters" };
static int SIZE_CUR, SIZE_SEL, RESTART;
/* Sound: button sounds on or off, the music (a piece or off) and one volume; these apply at once. */
static int SND_ON = 1, MUS = 0, VOLUME = 6, ROW;

static const char *settings_dir(void) { const char *h = getenv("SANT_HOME"); return h && *h ? h : FS.root; }
static char *settings_path(void) { return settings_dir() ? xasprintf("%s/.sant_os/settings", settings_dir()) : NULL; }

static void settings_load(void)
{
    char *p = settings_path(), line[128];
    FILE *f = p ? fopen(p, "r") : NULL;
    SIZE_CUR = 0;
    while (f && fgets(line, sizeof line, f)) {
        line[strcspn(line, "\r\n")] = 0;
        for (int i = 0; i < 3; i++)
            if (!strncmp(line, "text_size=", 10) && !strcmp(line + 10, SIZES[i])) SIZE_CUR = i;
        if (!strncmp(line, "sound=", 6)) SND_ON = strcmp(line + 6, "off") != 0;
        if (!strncmp(line, "volume=", 7)) { VOLUME = atoi(line + 7); if (VOLUME < 0) VOLUME = 0; if (VOLUME > 10) VOLUME = 10; }
        if (!strncmp(line, "music=", 6)) {
            MUS = -1;
            for (int i = 0; i < sound_pieces(); i++) if (!strcmp(line + 6, sound_piece_key(i))) MUS = i;
        }
    }
    if (f) fclose(f);
    free(p);
}

static int settings_save(int size)
{
    char *dir = xasprintf("%s/.sant_os", settings_dir() ? settings_dir() : "."), *p = settings_path();
    mkdir(dir, 0755);
    FILE *f = p ? fopen(p, "w") : NULL;
    if (f) {
        fprintf(f, "text_size=%s\nsound=%s\nmusic=%s\nvolume=%d\n", SIZES[size], SND_ON ? "on" : "off",
                MUS >= 0 ? sound_piece_key(MUS) : "off", VOLUME);
        fclose(f);
    }
    free(dir); free(p);
    return f != NULL;
}

/* ---------- a text-size change without a gap ----------
 * The kiosk's session (nixos/kiosk.nix) gives its process id in SANT_SESSION_PID. On a new size,
 * Sant OS notes where the music is in $XDG_RUNTIME_DIR/sant_os-handoff and tells the session
 * (SIGUSR1). The session opens a new foot window at the new size, with a new Sant OS that carries
 * on the music from that place and opens on Settings; once it has drawn its first screen (the
 * sant_os-ready file), the old window is closed. The new one waits for the sound device. */
static char *runtime_file(const char *name)
{
    const char *rt = getenv("XDG_RUNTIME_DIR");
    return xasprintf("%s/%s", rt && *rt ? rt : "/tmp", name);
}

static int handoff_send(void)
{
    const char *sp = getenv("SANT_SESSION_PID");
    int pid = sp ? atoi(sp) : 0;
    if (pid <= 1) return 0;
    char *p = runtime_file("sant_os-handoff");
    FILE *f = fopen(p, "w");
    if (f) { fprintf(f, "%d %ld %lld\n", MUS, sound_music_pos(), now_ms()); fclose(f); }
    free(p);
    return kill(pid, SIGUSR1) == 0;
}

static int handoff_take(void)                             /* 1: this Sant OS follows a size change */
{
    char *p = runtime_file("sant_os-handoff");
    FILE *f = fopen(p, "r");
    int mus = -1, got = 0; long pos = -1; long long t = 0;
    if (f) { got = fscanf(f, "%d %ld %lld", &mus, &pos, &t) == 3; fclose(f); unlink(p); }
    free(p);
    long long age = now_ms() - t;
    if (!got || age < 0 || age > 15000) return 0;
    if (mus == MUS && mus >= 0 && pos >= 0) sound_music_seek(pos + (long)(age * 22050 / 1000));
    return 1;
}

static void handoff_ready(void)                           /* the first screen is up: the old window can go */
{
    char *p = runtime_file("sant_os-ready");
    FILE *f = fopen(p, "w"); if (f) fclose(f);
    free(p);
}

static void settings_open(void) { settings_load(); SIZE_SEL = SIZE_CUR; ROW = 0; VIEW = V_SETTINGS; }

static void settings_row(int y, int row, const char *label, const char *value, const char *note)
{
    scr_put(y, 4, label, row == ROW ? A_BOLD : 0);
    char *t = xasprintf(row == ROW ? " ◄ %s ► " : "   %s   ", value);
    scr_put(y, 18, t, row == ROW ? A_REV | A_BOLD : 0);
    if (note) scr_put(y + 1, 21, note, A_DIM);
    free(t);
}

static void draw_settings(void)
{
    draw_frame();
    scr_put(3, 3, "Settings", A_BOLD);
    settings_row(5, 0, "Text size", SIZES[SIZE_SEL], SIZE_NOTE[SIZE_SEL]);
    settings_row(8, 1, "Button sounds", SND_ON ? "on" : "off", NULL);
    settings_row(10, 2, "Music", MUS >= 0 ? sound_piece_title(MUS) : "off", NULL);
    char bar[64] = ""; for (int i = 0; i < 10; i++) strcat(bar, i < VOLUME ? "■" : "□");
    char *v = xasprintf("%s %d", bar, VOLUME);
    settings_row(12, 3, "Volume", v, NULL);
    free(v);
    scr_put(14, 4, "Network", ROW == 4 ? A_BOLD : 0);
    scr_put(14, 18, ROW == 4 ? " Wi-Fi, VPN, Bluetooth, news ► " : "   Wi-Fi, VPN, Bluetooth, news   ", ROW == 4 ? A_REV | A_BOLD : 0);
    draw_msg(ROW == 0 ? "[↑↓] Choose  [←→] Change  [A] Apply  [B] Back" : ROW == 4 ? "[↑↓] Choose  [A] Open  [B] Back"
             : "[↑↓] Choose  [←→] Change  [B] Back", NULL);
}

static void settings_key(int k)
{
    int d = k == K_LEFT ? -1 : k == K_RIGHT ? 1 : 0;
    if (k == K_UP && ROW > 0) ROW--;
    else if (k == K_DOWN && ROW < 4) ROW++;
    else if (k == K_BACK || k == K_MENU) VIEW = V_DAY;
    else if (ROW == 4) { if (k == K_ENTER || k == K_RIGHT) network_open(); }
    else if (d && ROW == 0) { SIZE_SEL += d; if (SIZE_SEL < 0) SIZE_SEL = 0; if (SIZE_SEL > 2) SIZE_SEL = 2; }
    else if ((d || k == K_ENTER) && ROW > 0) {
        if (ROW == 1) SND_ON = !SND_ON;
        else if (ROW == 2) { int n = sound_pieces() + 1; MUS = ((MUS + 1 + (d ? d : 1)) % n + n) % n - 1; }  /* pieces, then off */
        else if (d) { VOLUME += d; if (VOLUME < 0) VOLUME = 0; if (VOLUME > 10) VOLUME = 10; }
        sound_apply(SND_ON, MUS, VOLUME);
        if (!settings_save(SIZE_CUR)) snprintf(MSG, sizeof MSG, "Could not save the setting.");
    }
    else if (k == K_ENTER && ROW == 0) {
        const char *s = getenv("SANT_SESSION");
        if (!s || strcmp(s, "kiosk")) { snprintf(MSG, sizeof MSG, "Text size only changes on the kiosk display."); return; }
        if (SIZE_SEL == SIZE_CUR) { VIEW = V_DAY; return; }
        int ok = settings_save(SIZE_SEL);
        if (!ok) { snprintf(MSG, sizeof MSG, "Could not save the setting."); return; }
        if (handoff_send()) { SIZE_CUR = SIZE_SEL; snprintf(MSG, sizeof MSG, "Changing the text size…"); return; }
        const char *rt = getenv("XDG_RUNTIME_DIR");     /* an older session: leave, and it starts Sant OS again */
        char *flag = xasprintf("%s/sant_os-restart", rt && *rt ? rt : "/tmp");
        FILE *g = fopen(flag, "w"); if (g) fclose(g);
        free(flag);
        RESTART = 1;                                       /* leave; the session starts Sant OS again */
    }
}

/* ---------- the modes that print and exit ---------- */
static int selftest(void)
{
    update_today();
    i64 y; int m, d;
    civil_from_days(TODAY, &y, &m, &d);
    time_t t = time(NULL); struct tm tm; localtime_r(&t, &tm);
    char ds[32], wd[8];
    strftime(ds, sizeof ds, "%Y-%m-%d", &tm); strftime(wd, sizeof wd, "%u", &tm);
    printf("date says:        %s\n", ds);
    printf("script computes:  %04lld-%02d-%02d\n", (long long)y, m, d);
    printf("weekday (Mon=1):  date says %s, script computes %d\n", wd, weekday_mon0(TODAY) + 1);
    /* the date math, against the C library, for every day 1900-2100 */
    long bad = 0;
    for (i64 z = days_from_civil(1900, 1, 1); z <= days_from_civil(2100, 12, 31); z++) {
        civil_from_days(z, &y, &m, &d);
        struct tm g = { 0 }; time_t s = (time_t)(z * 86400); gmtime_r(&s, &g);
        if (g.tm_year + 1900 != y || g.tm_mon + 1 != m || g.tm_mday != d || (g.tm_wday + 6) % 7 != weekday_mon0(z) ||
            days_from_civil(y, m, d) != z) bad++;
    }
    printf("date math 1900-2100: %s\n", bad ? "MISMATCH" : "ok");
    return bad ? 1 : 0;
}

static void print_contacts(void)
{
    printf("folder: %s%s%s%s\n", FS.root ? FS.root : "none", FS.err ? " (" : "", FS.err ? FS.err : "", FS.err ? ")" : "");
    printf("files:  vcf %d, ics %d, csv %d, md %d, txt %d, mkv %d, flac %d, ffv1 %d\n",
           FS.f[F_VCF].n, FS.f[F_ICS].n, FS.f[F_CSV].n, FS.f[F_MD].n, FS.f[F_TXT].n, FS.f[F_MKV].n, FS.f[F_FLAC].n, FS.f[F_FFV1].n);
    printf("contacts: %d\n", PEOPLE_LIST.n);
    for (int i = 0; i < PEOPLE_LIST.n; i++) {
        contact *c = &PEOPLE_LIST.v[i];
        printf("== %s | %s | %s\n", c->name, c->sub, c->src);
        for (int j = 0; j < c->nf; j++) {
            printf("   %s | %s | ", c->f[j].kind, c->f[j].label);
            for (const char *p = c->f[j].value; *p; p++) { if (*p == '\036') fputs(" / ", stdout); else putchar(*p); }
            putchar('\n');
        }
    }
}

/* ---------- the screen ---------- */
static void draw(void)
{
    if (VIEW == V_IMAGE) return;                           /* the picture owns the screen */
    scr_clear();
    if (VIEW == V_DAY || VIEW == V_LIBRARY) draw_day();
    else if (VIEW == V_MONTH) draw_month();
    else if (VIEW == V_SETTINGS) draw_settings();
    else if (network_view(VIEW)) network_draw();
    else reader_draw();
    scr_flush();
}

static void handle_key(int k)
{
    if (k == K_QUIT && VIEW != V_IMAGE) { quit = 1; return; }
    sound_key(k);
    MSG[0] = 0;
    if (k == K_SELECT) { SHOW_HELP = !SHOW_HELP; return; }
    if (k == K_MENU && VIEW != V_SETTINGS && VIEW != V_IMAGE) { reader_close(); settings_open(); return; }
    if (k == K_START && VIEW != V_KEYS) {                  /* home: today's day view, from anywhere (but Start types "done" on the keyboard) */
        if (VIEW == V_IMAGE) image_hide();
        reader_close();
        VIEW = V_DAY; update_today(); SELDAY = TODAY;
        return;
    }
    switch (VIEW) {
    case V_DAY: case V_LIBRARY: day_key(k); break;
    case V_MONTH: month_key(k); break;
    case V_IMAGE: picture_key(k == K_QUIT ? K_BACK : k); break;
    case V_SETTINGS: settings_key(k); if (RESTART) quit = 1; break;
    case V_NETWORK: case V_WIFI: case V_KEYS: case V_BT: network_key(k); break;
    default: reader_key(k);
    }
}

int main(int argc, char **argv)
{
    const char *mode = "ui", *root_arg = NULL;
    if (argc > 1) {
        if (!strcmp(argv[1], "--version") || !strcmp(argv[1], "-v")) {
            printf("Sant OS %s (C: sliding row, block-letter title, month view, XMB-style lists, reader, focus mode, pictures)\n", SANT_VERSION);
            return 0;
        }
        if (!strcmp(argv[1], "--selftest")) mode = "selftest";
        else if (!strcmp(argv[1], "--soundtest"))         /* --soundtest out.wav [piece] [seconds] */
            return sound_test(argc > 2 ? argv[2] : "sant_os_soundtest.wav", argc > 3 ? atoi(argv[3]) : 0, argc > 4 ? atoi(argv[4]) : 30);
        else if (!strcmp(argv[1], "--contacts")) { mode = "contacts"; root_arg = argc > 2 ? argv[2] : NULL; }
        else root_arg = argv[1];
    }
    if (!strcmp(mode, "selftest")) return selftest();

    load_all(pick_root(root_arg), argv[0]);
    if (!strcmp(mode, "contacts")) { print_contacts(); return 0; }
    int mfd = open("/proc/self/mounts", O_RDONLY);        /* tells poll() when a card comes or goes */

    if (!isatty(STDIN_FILENO)) { fprintf(stderr, "sant_os: needs a terminal\n"); return 1; }
    struct sigaction sa = { 0 };
    sa.sa_handler = on_winch; sigaction(SIGWINCH, &sa, NULL);
    sa.sa_handler = on_quit; sigaction(SIGINT, &sa, NULL); sigaction(SIGTERM, &sa, NULL); sigaction(SIGHUP, &sa, NULL);
    term_init();
    settings_load();
    int resumed = handoff_take();
    sound_apply(SND_ON, MUS, VOLUME);
    update_today();
    SELDAY = TODAY;
    if (resumed) settings_open();                          /* back where the size was changed */
    draw();
    handoff_ready();

    while (!quit) {
        long timeout = 1000;                               /* keep the clock current */
        long due = reader_due_ms();
        if (due >= 0 && due < timeout) timeout = due;
        if (input_pending_esc() && timeout > 50) timeout = 50;
        struct pollfd pfs[2] = { { STDIN_FILENO, POLLIN, 0 }, { mfd, POLLPRI, 0 } }, pf;
        int r = poll(pfs, mfd >= 0 ? 2 : 1, (int)timeout);
        pf = pfs[0];
        if (r > 0 && mfd >= 0 && (pfs[1].revents & (POLLPRI | POLLERR))) {
            const char *want = pick_root(root_arg); char buf[PATH_MAX];
            if (!root_arg && want && (!FS.root || !realpath(want, buf) || strcmp(buf, FS.root))) {
                if (VIEW == V_IMAGE) image_hide();
                reader_close();
                if (VIEW != V_MONTH) VIEW = V_DAY;
                load_all(want, argv[0]);
                const char *c = getenv("SANT_CARD");
                snprintf(MSG, sizeof MSG, c && !strcmp(want, c) ? "Files card in." : "Files card out: showing the system card's files.");
            }
            if (!(pfs[0].revents & POLLIN)) r = 0;
        }
        if (r < 0 && errno != EINTR) break;
        if (winch) { winch = 0; term_size(); }
        if (r > 0 && (pf.revents & (POLLHUP | POLLERR))) break;
        if (r > 0 && (pf.revents & POLLIN)) {
            unsigned char buf[256];
            ssize_t n = read(STDIN_FILENO, buf, sizeof buf);
            if (n == 0) break;
            if (n > 0) input_feed(buf, (int)n);
        } else if (input_pending_esc()) input_flush_esc();
        for (int k; (k = input_next()) != K_NONE && !quit; ) handle_key(k);
        reader_tick();
        if (network_tick()) load_all(pick_root(root_arg), argv[0]);   /* new books from a news sync */
        static long long touched;                          /* focus mode playing: tell sant-pad not to sleep */
        if (reader_due_ms() >= 0 && now_ms() - touched > 30000) {
            const char *rt = getenv("XDG_RUNTIME_DIR");
            char *aw = xasprintf("%s/sant_os-awake", rt && *rt ? rt : "/tmp");
            FILE *f = fopen(aw, "w"); if (f) fclose(f);
            free(aw); touched = now_ms();
        }
        draw();
    }
    if (VIEW == V_IMAGE) image_hide();
    reader_close();
    term_restore();
    return 0;
}
