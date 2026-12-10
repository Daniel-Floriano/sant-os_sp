/*
 * sant-pad: turns the handheld's gamepad buttons into keyboard keys, so the Linux
 * console (and Sant OS) can be driven with the D-pad.
 *
 * It reads the button devices through evdev and replays them as a virtual
 * keyboard through uinput. The mapping is the table below; change it there.
 *
 *   D-pad -> arrow keys      A -> Enter        B -> Backspace
 *   X -> x    Y -> y         L1 -> Page Up     R1 -> Page Down
 *   L2 -> [   R2 -> ]        Start -> Home     Select -> Tab     Menu -> m
 *
 * Every button sends its own key, so Sant OS can give each one a job.
 * (Linux names the right-hand face button BTN_EAST and the bottom one BTN_SOUTH.
 * On the Anbernic layout A is the right one and B the bottom one.)
 *
 * Usage: sant-pad                 run (needs root, or access to /dev/uinput and /dev/input)
 *        sant-pad --log FILE      also record every button/switch event, and the list of input
 *                                 devices, in FILE, so the real button codes can be read later
 *        sant-pad --map           print the mapping and exit
 *        sant-pad --quit-combo    no keyboard: just wait until Select and Start are held together,
 *                                 then exit (sant_play uses it to end a game)
 *        sant-pad --idle-suspend SECS   also put the handheld to sleep after SECS with no button
 *                                 pressed, unless the file $SANT_AWAKE was touched in the last 90 s
 *                                 (Sant OS touches it while focus mode plays)
 *
 * In every mode the volume keys run "$SANT_VOLUME up" / "$SANT_VOLUME down", when it is set.
 *
 * Every press reaches the virtual keyboard as a whole tap (key down, key up), so nothing
 * downstream ever sees a key held: the terminal's own fast key repeat (25 a second under the
 * kiosk) never starts. Holding the D-pad, L1 or R1 repeats here instead, at a pace the screen keeps
 * up with: the first repeat after REPEAT_DELAY_MS, then one every REPEAT_EVERY_MS. Other buttons
 * never repeat.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/input.h>
#include <linux/uinput.h>
#include <poll.h>
#include <signal.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

struct map { int from; int to; const char *name; };

static const struct map MAP[] = {
    { BTN_DPAD_UP,    KEY_UP,        "D-pad up    -> Up" },
    { BTN_DPAD_DOWN,  KEY_DOWN,      "D-pad down  -> Down" },
    { BTN_DPAD_LEFT,  KEY_LEFT,      "D-pad left  -> Left" },
    { BTN_DPAD_RIGHT, KEY_RIGHT,     "D-pad right -> Right" },
    { BTN_EAST,       KEY_ENTER,     "A (east)    -> Enter" },
    { BTN_SOUTH,      KEY_BACKSPACE, "B (south)   -> Backspace" },
    { BTN_NORTH,      KEY_X,         "X (north)   -> x" },
    { BTN_WEST,       KEY_Y,         "Y (west)    -> y" },
    { BTN_TL,         KEY_PAGEUP,    "L1          -> Page Up" },
    { BTN_TR,         KEY_PAGEDOWN,  "R1          -> Page Down" },
    { BTN_TL2,        KEY_LEFTBRACE, "L2          -> [" },
    { BTN_TR2,        KEY_RIGHTBRACE,"R2          -> ]" },
    { BTN_START,      KEY_HOME,      "Start       -> Home" },
    { BTN_SELECT,     KEY_TAB,       "Select      -> Tab" },
    { BTN_MODE,       KEY_M,         "Menu        -> m" },
};
#define NMAP ((int)(sizeof MAP / sizeof MAP[0]))

#define MAXDEV 16
static char opened[MAXDEV][64];
static char names[MAXDEV][96];
static int  fds[MAXDEV];
static int  is_gamepad[MAXDEV];      /* 1 = translated to keys; 0 = only logged (volume keys, lid, ...) */
static int  ndev;
static int  ufd = -1;
static volatile sig_atomic_t stop;
static FILE *logfp;
static int  log_budget = 600;        /* keep the log small */

#define REPEAT_DELAY_MS 450
#define REPEAT_EVERY_MS 160
static int    held_key;                /* the repeating key being held (0: none) */
static double held_next;               /* when it repeats next (now_s() clock) */

static int bit_set(const unsigned char *bits, int bit) { return (bits[bit / 8] >> (bit % 8)) & 1; }

/* Write one line to the log file (if there is one) and force it to the card, so it survives a power-off. */
static void log_printf(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
static void log_printf(const char *fmt, ...)
{
    if (!logfp) return;
    va_list ap;
    va_start(ap, fmt);
    vfprintf(logfp, fmt, ap);
    va_end(ap);
    fflush(logfp);
    fsync(fileno(logfp));
}

static void log_event(int i, const struct input_event *ev)
{
    if (!logfp || log_budget <= 0) return;
    if (ev->type != EV_KEY && ev->type != EV_ABS && ev->type != EV_SW) return;
    log_printf("%s: type=%u code=%u (0x%x) value=%d\n", names[i], ev->type, ev->code, ev->code, ev->value);
    log_budget--;
}

static int map_code(int code)
{
    for (int i = 0; i < NMAP; i++)
        if (MAP[i].from == code) return MAP[i].to;
    return 0;
}

static void emit(int type, int code, int value)
{
    struct input_event ev;
    memset(&ev, 0, sizeof ev);
    ev.type = (unsigned short)type;
    ev.code = (unsigned short)code;
    ev.value = value;
    if (write(ufd, &ev, sizeof ev) < 0) perror("sant-pad: uinput write");
}

static void tap(int key)
{
    emit(EV_KEY, key, 1);
    emit(EV_SYN, SYN_REPORT, 0);
    emit(EV_KEY, key, 0);
    emit(EV_SYN, SYN_REPORT, 0);
}

static double now_s(void);
static int repeats(int key)
{
    return key == KEY_UP || key == KEY_DOWN || key == KEY_LEFT || key == KEY_RIGHT || key == KEY_PAGEUP || key == KEY_PAGEDOWN;
}

/* A button went down (value 1) or up (0): a tap on the way down, and the repeat follows the
 * latest repeating button held. */
static void press(int key, int value)
{
    if (value) {
        tap(key);
        if (repeats(key)) { held_key = key; held_next = now_s() + REPEAT_DELAY_MS / 1000.0; }
    } else if (key == held_key) {
        held_key = 0;
    }
}

static void repeat_check(void)
{
    if (!held_key || now_s() < held_next) return;
    tap(held_key);
    held_next = now_s() + REPEAT_EVERY_MS / 1000.0;
}

static int poll_timeout(void)          /* ms until the next repeat, or the idle check's 2 s */
{
    if (!held_key) return 2000;
    int ms = (int)((held_next - now_s()) * 1000) + 1;
    return ms < 1 ? 1 : ms > 2000 ? 2000 : ms;
}

static int setup_uinput(void)
{
    ufd = open("/dev/uinput", O_WRONLY | O_NONBLOCK);
    if (ufd < 0) ufd = open("/dev/input/uinput", O_WRONLY | O_NONBLOCK);
    if (ufd < 0) { perror("sant-pad: open uinput (is CONFIG_INPUT_UINPUT on?)"); return -1; }

    ioctl(ufd, UI_SET_EVBIT, EV_KEY);
    ioctl(ufd, UI_SET_EVBIT, EV_SYN);
    /* No EV_REP: held keys repeat in press()/repeat_check(), not in the kernel or the terminal. */
    for (int i = 0; i < NMAP; i++) ioctl(ufd, UI_SET_KEYBIT, MAP[i].to);

    struct uinput_setup us;
    memset(&us, 0, sizeof us);
    us.id.bustype = BUS_VIRTUAL;
    us.id.vendor  = 0x5a17;
    us.id.product = 0x0001;
    snprintf(us.name, UINPUT_MAX_NAME_SIZE, "sant-pad");
    if (ioctl(ufd, UI_DEV_SETUP, &us) < 0 || ioctl(ufd, UI_DEV_CREATE) < 0) {
        perror("sant-pad: create virtual keyboard");
        return -1;
    }
    return 0;
}

/* A button device: it can report BTN_DPAD_* / A / B / Start, or a D-pad "hat". */
static int is_pad(int fd)
{
    unsigned char keys[KEY_MAX / 8 + 1], abs[ABS_MAX / 8 + 1];
    memset(keys, 0, sizeof keys);
    memset(abs, 0, sizeof abs);
    ioctl(fd, EVIOCGBIT(EV_KEY, sizeof keys), keys);
    ioctl(fd, EVIOCGBIT(EV_ABS, sizeof abs), abs);
    return bit_set(keys, BTN_DPAD_UP) || bit_set(keys, BTN_EAST) || bit_set(keys, BTN_SOUTH) ||
           bit_set(keys, BTN_START)   || bit_set(abs, ABS_HAT0X);
}

static void scan(void)
{
    for (int n = 0; n < 32 && ndev < MAXDEV; n++) {
        char path[64];
        int known = 0;
        snprintf(path, sizeof path, "/dev/input/event%d", n);
        for (int i = 0; i < ndev; i++) if (strcmp(opened[i], path) == 0) known = 1;
        if (known) continue;
        int fd = open(path, O_RDONLY | O_NONBLOCK);
        if (fd < 0) continue;
        char name[128] = "";
        ioctl(fd, EVIOCGNAME(sizeof name), name);
        if (strcmp(name, "sant-pad") == 0) { close(fd); continue; }   /* never read our own output */
        int pad = is_pad(fd);
        if (pad || logfp) {                                            /* with a log, watch every device */
            fprintf(stderr, "sant-pad: %s %s (%s)\n", pad ? "using" : "watching", path, name);
            log_printf("device %s name=\"%s\" gamepad=%d\n", path, name, pad);
            snprintf(opened[ndev], sizeof opened[ndev], "%s", path);
            snprintf(names[ndev], sizeof names[ndev], "%s", name);
            is_gamepad[ndev] = pad;
            fds[ndev++] = fd;
        } else {
            close(fd);
        }
    }
}

static void on_signal(int sig) { (void)sig; stop = 1; }

/* ---- volume keys and sleeping when idle ---- */
static int idle_secs;                /* 0: never */
static double last_input;

static double now_s(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return (double)t.tv_sec + t.tv_nsec / 1e9; }

static void run(const char *cmd, const char *arg)            /* start it and carry on (SIGCHLD is ignored) */
{
    if (fork() == 0) { execlp(cmd, cmd, arg, (char *)NULL); _exit(127); }
}

static void common_event(const struct input_event *ev)       /* any device, any mode */
{
    if (ev->type != EV_KEY) return;
    last_input = now_s();
    const char *vol = getenv("SANT_VOLUME");
    if (vol && *vol && ev->value && (ev->code == KEY_VOLUMEUP || ev->code == KEY_VOLUMEDOWN))
        run(vol, ev->code == KEY_VOLUMEUP ? "up" : "down");
}

static void idle_check(void)
{
    if (!idle_secs || now_s() - last_input < idle_secs) return;
    const char *aw = getenv("SANT_AWAKE"); struct stat st;
    if (aw && *aw && stat(aw, &st) == 0 && time(NULL) - st.st_mtime < 90) { last_input = now_s(); return; }
    log_printf("idle for %d s: sleeping\n", idle_secs);
    run("systemctl", "suspend");
    last_input = now_s();
}

/* --quit-combo: read the buttons (without taking them from the game) and exit 0 once Select and
 * Start are down at the same time. Exits 1 if stopped first. */
static int quit_combo(void)
{
    int sel = 0, start = 0;
    while (!stop) {
        scan();
        struct pollfd pf[MAXDEV];
        for (int i = 0; i < ndev; i++) { pf[i].fd = fds[i]; pf[i].events = POLLIN; pf[i].revents = 0; }
        int r = poll(pf, (nfds_t)ndev, 2000);
        if (r < 0 && errno != EINTR) return 1;
        for (int i = 0; i < ndev && r > 0; i++) {
            if (!(pf[i].revents & POLLIN)) continue;
            struct input_event ev;
            while (read(fds[i], &ev, sizeof ev) == (ssize_t)sizeof ev) {
                common_event(&ev);
                if (!is_gamepad[i] || ev.type != EV_KEY || ev.value == 2) continue;
                if (ev.code == BTN_SELECT) sel = ev.value;
                if (ev.code == BTN_START)  start = ev.value;
                if (sel && start) return 0;
            }
        }
    }
    return 1;
}

int main(int argc, char **argv)
{
    if (argc > 1 && strcmp(argv[1], "--map") == 0) {
        for (int i = 0; i < NMAP; i++) printf("%s\n", MAP[i].name);
        return 0;
    }
    for (int a = 1; a + 1 < argc; a++) {
        if (strcmp(argv[a], "--log") == 0) {
            logfp = fopen(argv[a + 1], "a");
            if (!logfp) perror("sant-pad: cannot open the log file (continuing without it)");
        }
    }

    for (int a = 1; a + 1 < argc; a++) if (strcmp(argv[a], "--idle-suspend") == 0) idle_secs = atoi(argv[a + 1]);
    signal(SIGCHLD, SIG_IGN);
    last_input = now_s();
    signal(SIGTERM, on_signal);
    signal(SIGINT, on_signal);
    if (argc > 1 && strcmp(argv[1], "--quit-combo") == 0) return quit_combo();
    if (setup_uinput() < 0) return 1;
    log_printf("sant-pad started\n");

    int hat_x = 0, hat_y = 0;
    while (!stop) {
        scan();                                  /* devices can show up late; look again every pass */
        struct pollfd pf[MAXDEV];
        for (int i = 0; i < ndev; i++) { pf[i].fd = fds[i]; pf[i].events = POLLIN; pf[i].revents = 0; }
        int r = poll(pf, (nfds_t)ndev, poll_timeout());
        if (r < 0 && errno != EINTR) break;
        idle_check();
        repeat_check();
        for (int i = 0; i < ndev && r > 0; i++) {
            if (!(pf[i].revents & POLLIN)) continue;
            struct input_event ev;
            while (read(fds[i], &ev, sizeof ev) == (ssize_t)sizeof ev) {
                log_event(i, &ev);
                common_event(&ev);
                if (!is_gamepad[i]) continue;                            /* logged only */
                if (ev.type == EV_KEY && ev.value != 2) {               /* ignore the source's own repeats */
                    int key = map_code(ev.code);
                    if (key) press(key, ev.value);
                } else if (ev.type == EV_ABS && ev.code == ABS_HAT0X) {
                    int v = ev.value < 0 ? -1 : ev.value > 0 ? 1 : 0;
                    if (hat_x != v) {
                        if (hat_x) press(hat_x < 0 ? KEY_LEFT : KEY_RIGHT, 0);
                        if (v)     press(v < 0 ? KEY_LEFT : KEY_RIGHT, 1);
                        hat_x = v;
                    }
                } else if (ev.type == EV_ABS && ev.code == ABS_HAT0Y) {
                    int v = ev.value < 0 ? -1 : ev.value > 0 ? 1 : 0;
                    if (hat_y != v) {
                        if (hat_y) press(hat_y < 0 ? KEY_UP : KEY_DOWN, 0);
                        if (v)     press(v < 0 ? KEY_UP : KEY_DOWN, 1);
                        hat_y = v;
                    }
                }
            }
        }
    }
    ioctl(ufd, UI_DEV_DESTROY);
    close(ufd);
    return 0;
}
