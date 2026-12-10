/* network.c: Menu > Network. Wi-Fi, the VPN, ad blocking, Bluetooth, airplane mode and the news
 * sync, on buttons. The work is done by the image's own tools (nixos/network.nix):
 *   sant_wifi   status | list | scan | on | off | connect <name> (passphrase on stdin) | forget <name>
 *   sant_sync   Wi-Fi on, wait for the network and the VPN, sant_news, Wi-Fi off
 *   bluetoothctl, and /run/sant_os/vpn_request (asks the root side to look for a VPN file on the card)
 * Slow things (connecting, scanning, syncing, pairing) run as one background job; the screen keeps
 * going and says when it ends. On an image without networking the screen says so and does nothing. */
#include <ctype.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
#include "sant_os.h"

typedef struct { char name[96], sec[16]; int bars, known, cur; } wnet;
typedef struct { char addr[24], name[80]; int paired, conn; } btdev;

static int NROW, WSEL, BSEL, HAVE_NET = -1;
static char WPOWER[8] = "off", WSTATE[32] = "", WNAME[96] = "", VPN[160] = "none";
static int BT_ON;
static wnet NETS[64]; static int NNETS;
static btdev BTS[32]; static int NBTS;
static long long LAST_STATUS;

/* the background job */
static pid_t JOB; static char JOB_WHAT[64], JOB_OUT[256]; static int JOB_REFRESH;

/* the on-screen keyboard */
static const char *KB[3][4] = {
    { "1234567890-=", "qwertyuiop[]", "asdfghjkl;'#", "zxcvbnm,./!?" },
    { "1234567890_+", "QWERTYUIOP{}", "ASDFGHJKL:\"~", "ZXCVBNM<>\\@$" },
    { "!@#$%^&*()_+", "`~|\\{}[]<>/?", "\"':;,.=-+*&%", "€£¥§°±·•…¿¡ " },
};
static const char *KB_ACT[] = { "shift", "space", "delete", "done" };
static int KSET, KR = 1, KC, KSHOW; static char KTEXT[128], KFOR[96];

/* ---------------------------------------------------------------- running the tools */
static int have_net(void)
{
    if (HAVE_NET < 0) HAVE_NET = system("command -v sant_wifi >/dev/null 2>&1") == 0;
    return HAVE_NET;
}

static char *run_out(const char *cmd)
{
    FILE *p = popen(cmd, "r"); sbuf b = { 0 }; char buf[512];
    while (p && fgets(buf, sizeof buf, p)) sb_add(&b, buf);
    if (p) pclose(p);
    return sb_take(&b);
}

static char *shq(const char *s)                           /* 'single-quoted' for sh -c */
{
    sbuf b = { 0 }; sb_add(&b, "'");
    for (; *s; s++) { if (*s == '\'') sb_add(&b, "'\\''"); else sb_addn(&b, s, 1); }
    sb_add(&b, "'"); return sb_take(&b);
}

static void job_start(const char *what, const char *cmd, const char *input, int refresh)
{
    if (JOB) { snprintf(MSG, sizeof MSG, "Still busy: %s", JOB_WHAT); return; }
    const char *rt = getenv("XDG_RUNTIME_DIR");
    snprintf(JOB_OUT, sizeof JOB_OUT, "%s/sant_os-net.%d", rt && *rt ? rt : "/tmp", (int)getpid());
    int in[2]; if (pipe(in)) return;
    pid_t p = fork();
    if (p < 0) { close(in[0]); close(in[1]); return; }
    if (p == 0) {
        setsid();
        int o = open(JOB_OUT, O_WRONLY | O_CREAT | O_TRUNC, 0600);
        dup2(in[0], 0); if (o >= 0) { dup2(o, 1); dup2(o, 2); }
        close(in[0]); close(in[1]);
        execl("/bin/sh", "sh", "-c", cmd, (char *)NULL);
        _exit(127);
    }
    close(in[0]);
    if (input) { ssize_t w = write(in[1], input, strlen(input)); (void)w; ssize_t n = write(in[1], "\n", 1); (void)n; }
    close(in[1]);
    JOB = p; JOB_REFRESH = refresh;
    snprintf(JOB_WHAT, sizeof JOB_WHAT, "%s", what);
    snprintf(MSG, sizeof MSG, "%s…", what);
}

static void wifi_list(void);
static void bt_list(void);
static void net_status(int force);

static int job_poll(void)                                  /* 1: a news sync just ended */
{
    int st;
    if (!JOB || waitpid(JOB, &st, WNOHANG) != JOB) return 0;
    JOB = 0;
    char line[256] = "", last[256] = "";
    FILE *f = fopen(JOB_OUT, "r");
    while (f && fgets(line, sizeof line, f)) if (line[strspn(line, " \t\r\n")]) snprintf(last, sizeof last, "%s", line);
    if (f) fclose(f);
    unlink(JOB_OUT);
    last[strcspn(last, "\r\n")] = 0;
    int ok = WIFEXITED(st) && WEXITSTATUS(st) == 0;
    snprintf(MSG, sizeof MSG, "%s: %s", JOB_WHAT, ok ? (*last ? last : "done") : (*last ? last : "did not work"));
    if (JOB_REFRESH == 1) wifi_list();
    if (JOB_REFRESH == 2) bt_list();
    if (JOB_REFRESH != 3) net_status(1);
    return JOB_REFRESH == 3;
}

static void net_status(int force)
{
    if (!have_net() || (!force && now_ms() - LAST_STATUS < 3000)) return;
    LAST_STATUS = now_ms();
    char *s = run_out("sant_wifi status 2>/dev/null"), *save = NULL;
    for (char *l = strtok_r(s, "\n", &save); l; l = strtok_r(NULL, "\n", &save)) {
        char *t = strchr(l, '\t'); if (!t) continue;
        *t++ = 0;
        if (!strcmp(l, "power")) snprintf(WPOWER, sizeof WPOWER, "%s", t);
        else if (!strcmp(l, "state")) snprintf(WSTATE, sizeof WSTATE, "%s", t);
        else if (!strcmp(l, "network")) snprintf(WNAME, sizeof WNAME, "%s", t);
        else if (!strcmp(l, "vpn")) { snprintf(VPN, sizeof VPN, "%s", t); for (char *q = VPN; *q; q++) if (*q == '\t') *q = ' '; }
    }
    free(s);
    s = run_out("bluetoothctl show 2>/dev/null | grep -c 'Powered: yes'");
    BT_ON = atoi(s) > 0; free(s);
}

static void wifi_list(void)
{
    char *s = run_out("sant_wifi list 2>/dev/null"), *save = NULL;
    NNETS = 0;
    for (char *l = strtok_r(s, "\n", &save); l && NNETS < 64; l = strtok_r(NULL, "\n", &save)) {
        wnet *n = &NETS[NNETS]; char *f[5] = { 0 }; int i = 0;
        for (char *p = l; i < 5; i++) { f[i] = p; p = strchr(p, '\t'); if (!p) { i++; break; } *p++ = 0; }
        if (i < 5 || !*f[0]) continue;
        snprintf(n->name, sizeof n->name, "%s", f[0]); snprintf(n->sec, sizeof n->sec, "%s", f[1]);
        n->bars = atoi(f[2]); n->known = atoi(f[3]); n->cur = atoi(f[4]);
        NNETS++;
    }
    free(s);
    if (WSEL >= NNETS) WSEL = NNETS ? NNETS - 1 : 0;
}

static void bt_list(void)
{
    char *s = run_out("bluetoothctl devices 2>/dev/null; echo ==; bluetoothctl devices Paired 2>/dev/null; echo ==; "
                      "bluetoothctl devices Connected 2>/dev/null"), *save = NULL;
    NBTS = 0; int part = 0;
    for (char *l = strtok_r(s, "\n", &save); l; l = strtok_r(NULL, "\n", &save)) {
        if (!strcmp(l, "==")) { part++; continue; }
        if (strncmp(l, "Device ", 7) || strlen(l) < 24) continue;
        char addr[24]; snprintf(addr, sizeof addr, "%.17s", l + 7);
        int i; for (i = 0; i < NBTS && strcmp(BTS[i].addr, addr); i++) ;
        if (i == NBTS) {
            if (part || NBTS >= 32) continue;
            snprintf(BTS[i].addr, sizeof BTS[i].addr, "%s", addr);
            snprintf(BTS[i].name, sizeof BTS[i].name, "%s", l + 25 <= l + strlen(l) ? l + 25 : "");
            BTS[i].paired = BTS[i].conn = 0; NBTS++;
        }
        if (part == 1) BTS[i].paired = 1;
        if (part == 2) BTS[i].conn = 1;
    }
    free(s);
    if (BSEL >= NBTS) BSEL = NBTS ? NBTS - 1 : 0;
}

/* ---------------------------------------------------------------- Menu > Network */
static const char *ROWS[] = { "Wi-Fi", "VPN", "Ad blocking", "Bluetooth", "Airplane mode", "News" };
enum { R_WIFI, R_VPN, R_ADS, R_BT, R_AIR, R_NEWS, NROWS };

void network_open(void) { NROW = 0; VIEW = V_NETWORK; net_status(1); }

static void row(int y, int r, const char *value, const char *note)
{
    scr_put(y, 4, ROWS[r], r == NROW ? A_BOLD : 0);
    char *t = xasprintf(r == NROW ? " %s " : " %s ", value);
    scr_put(y, 20, t, r == NROW ? A_REV | A_BOLD : 0);
    if (note && *note) scr_putn(y + 1, 21, note, W - 24, A_DIM);
    free(t);
}

static const char *vpn_word(void)
{
    if (!strncmp(VPN, "up", 2)) return "on, kill switch";
    if (!strncmp(VPN, "none", 4)) return "not set up";
    return "trouble";
}

static void draw_network(void)
{
    draw_frame();
    scr_put(3, 3, "Network", A_BOLD);
    if (!have_net()) {
        scr_put(5, 4, "This image has no networking (sant_os.network.enable is off).", A_DIM);
        draw_msg("[B] Back", NULL);
        return;
    }
    net_status(0);
    char *w = !strcmp(WPOWER, "on") ? xasprintf("on%s%s", *WNAME ? ", " : "", WNAME) : xstrdup("off");
    row(5, R_WIFI, w, !strcmp(WPOWER, "on") ? WSTATE : "Off until you turn it on. A news sync turns it on, then off.");
    free(w);
    row(7, R_VPN, vpn_word(), !strncmp(VPN, "up", 2) ? VPN + 3 : !strncmp(VPN, "none", 4)
        ? "Put your provider's WireGuard .conf at the root of the card, then press A." : VPN);
    row(9, R_ADS, "on", "Ads, trackers and malware blocked (built in).");
    row(11, R_BT, BT_ON ? "on" : "off", "Headphones, keyboards: A to pair.");
    row(13, R_AIR, "turn all off", "Wi-Fi and Bluetooth off.");
    row(15, R_NEWS, "sync now", "New posts from feeds.opml become books on their day.");
    if (JOB) scr_put(H - 4, 4, JOB_WHAT, A_DIM);
    static const char *help[] = {
        "[←→] On/off  [A] Networks  [B] Back", "[A] Look for a VPN file on the card  [B] Back",
        "[B] Back", "[←→] On/off  [A] Devices  [B] Back", "[A] All off  [B] Back", "[A] Sync now  [B] Back" };
    draw_msg(help[NROW], NULL);
}

static void menu_key(int k)
{
    if (k == K_BACK) { VIEW = V_SETTINGS; return; }
    if (!have_net()) return;
    int d = k == K_LEFT ? -1 : k == K_RIGHT ? 1 : 0;
    if (k == K_UP && NROW > 0) NROW--;
    else if (k == K_DOWN && NROW < NROWS - 1) NROW++;
    else if (d && NROW == R_WIFI) job_start(d > 0 ? "Wi-Fi on" : "Wi-Fi off", d > 0 ? "sant_wifi on" : "sant_wifi off", NULL, 0);
    else if (d && NROW == R_BT) job_start(d > 0 ? "Bluetooth on" : "Bluetooth off",
                                          d > 0 ? "bluetoothctl power on" : "bluetoothctl power off", NULL, 0);
    else if (k == K_ENTER) switch (NROW) {
        case R_WIFI:
            if (strcmp(WPOWER, "on")) job_start("Wi-Fi on", "sant_wifi on && sleep 2 && sant_wifi scan && sleep 3", NULL, 1);
            else wifi_list();
            VIEW = V_WIFI; break;
        case R_VPN: {
            FILE *f = fopen("/run/sant_os/vpn_request", "w");
            if (f) { fputs("look\n", f); fclose(f); snprintf(MSG, sizeof MSG, "Looking for a VPN file on the card…"); }
            else snprintf(MSG, sizeof MSG, "Could not ask for the VPN.");
            LAST_STATUS = 0; break; }
        case R_BT:
            job_start("Looking for devices", "bluetoothctl power on && bluetoothctl --timeout 8 scan on", NULL, 2);
            bt_list(); VIEW = V_BT; break;
        case R_AIR: job_start("Airplane mode", "sant_wifi off; bluetoothctl power off", NULL, 0); break;
        case R_NEWS: job_start("News sync", "sant_sync", NULL, 3); break;
    }
}

/* ---------------------------------------------------------------- the Wi-Fi list */
static void draw_wifi(void)
{
    draw_frame();
    scr_put(3, 3, "Wi-Fi", A_BOLD);
    scr_put(3, 20, !strncmp(VPN, "up", 2) ? "VPN on, kill switch on" : "VPN not on: nothing gets out", A_DIM);
    if (!NNETS) scr_put(5, 4, JOB ? "Looking for networks…" : "No networks found. Y looks again.", A_DIM);
    static const char *bars[] = { "▂___", "▂___", "▂▄__", "▂▄▆_", "▂▄▆█" };
    int top = WSEL > H - 12 ? WSEL - (H - 12) : 0;
    for (int i = top, y = 5; i < NNETS && y < H - 5; i++, y++) {
        wnet *n = &NETS[i];
        char *t = xasprintf("%s %-28.28s %s  %s", n->cur ? "●" : " ", n->name, bars[n->bars < 0 ? 0 : n->bars > 4 ? 4 : n->bars],
                            n->known ? "saved" : !strcmp(n->sec, "open") ? "open" : "locked");
        scr_put(y, 4, t, i == WSEL ? A_REV | A_BOLD : 0);
        free(t);
    }
    draw_msg("[A] Join  [X] Forget  [Y] Look again  [B] Back", NULL);
}

static void wifi_key(int k)
{
    if (k == K_BACK) { VIEW = V_NETWORK; return; }
    if (k == K_UP && WSEL > 0) WSEL--;
    else if (k == K_DOWN && WSEL < NNETS - 1) WSEL++;
    else if (k == K_Y) job_start("Looking for networks", "sant_wifi scan && sleep 3", NULL, 1);
    else if (k == K_X && NNETS && NETS[WSEL].known) {
        char *q = shq(NETS[WSEL].name), *c = xasprintf("sant_wifi forget %s", q);
        job_start("Forgetting", c, NULL, 1); free(q); free(c);
    } else if (k == K_ENTER && NNETS) {
        wnet *n = &NETS[WSEL];
        if (n->known || !strcmp(n->sec, "open")) {
            char *q = shq(n->name), *c = xasprintf("sant_wifi connect %s </dev/null", q);
            job_start("Joining", c, NULL, 1); free(q); free(c);
        } else {                                           /* a password, on the on-screen keyboard */
            snprintf(KFOR, sizeof KFOR, "%s", n->name); KTEXT[0] = 0; KSET = 0; KR = 1; KC = 0; KSHOW = 0;
            VIEW = V_KEYS;
        }
    }
}

/* ---------------------------------------------------------------- the on-screen keyboard */
static int utf8_len(const char *s) { int n = 0; for (; *s; s++) n += (*s & 0xC0) != 0x80; return n; }
static const char *utf8_at(const char *s, int i, int *len)  /* the i-th character */
{
    for (; *s; s++) if ((*s & 0xC0) != 0x80 && i-- == 0) { const char *e = s + 1; while ((*e & 0xC0) == 0x80) e++; *len = (int)(e - s); return s; }
    *len = 0; return s;
}

static void draw_keys(void)
{
    draw_frame();
    char *t = xasprintf("Password for %s", KFOR);
    scr_put(3, 4, t, A_BOLD); free(t);
    sbuf b = { 0 };
    sb_add(&b, "[ ");
    if (KSHOW) sb_add(&b, KTEXT); else for (int i = utf8_len(KTEXT); i > 0; i--) sb_add(&b, "•");
    sb_add(&b, "_");
    char *s = sb_take(&b); scr_put(5, 4, s, 0); free(s);
    scr_put(5, W - 6, "]", 0);
    scr_put(6, 4, KSHOW ? "Y hides the password" : "Y shows the password", A_DIM);
    int x0 = (W - 23) / 2;
    for (int r = 0; r < 4; r++)
        for (int c = 0; c < 12; c++) {
            int len; const char *ch = utf8_at(KB[KSET][r], c, &len);
            char cell[8] = { 0 }; memcpy(cell, ch, (size_t)len);
            scr_put(9 + r * 2, x0 + c * 2, cell, r == KR && c == KC ? A_REV | A_BOLD : 0);
        }
    for (int a = 0, x = x0 - 2; a < 4; a++) {
        char *l = xasprintf("[%s]", KB_ACT[a]);
        scr_put(17, x, l, KR == 4 && KC == a ? A_REV | A_BOLD : A_DIM);
        x += str_width(l) + 2; free(l);
    }
    draw_msg("[A] Type  [B] Delete  [L1] Shift  [Y] Show  [Start] Join", NULL);
}

static void keys_done(void)
{
    char *q = shq(KFOR), *c = xasprintf("sant_wifi connect %s", q);
    job_start("Joining", c, KTEXT, 1);
    free(q); free(c);
    memset(KTEXT, 0, sizeof KTEXT);                        /* the password does not stay in memory */
    VIEW = V_WIFI;
}

static void keys_key(int k)
{
    int cols = KR == 4 ? 4 : 12;
    if (k == K_LEFT) KC = (KC + cols - 1) % cols;
    else if (k == K_RIGHT) KC = (KC + 1) % cols;
    else if (k == K_UP) { KR = (KR + 4) % 5; if (KR == 4 && KC > 3) KC = 3; }
    else if (k == K_DOWN) { KR = (KR + 1) % 5; if (KR == 4 && KC > 3) KC = 3; }
    else if (k == K_PGUP) KSET = (KSET + 1) % 3;
    else if (k == K_Y) KSHOW = !KSHOW;
    else if (k == K_START) keys_done();
    else if (k == K_BACK) {
        size_t n = strlen(KTEXT);
        if (!n) { VIEW = V_WIFI; return; }
        while (n > 0 && (KTEXT[n - 1] & 0xC0) == 0x80) n--;
        KTEXT[n ? n - 1 : 0] = 0;
    } else if (k == K_ENTER) {
        if (KR == 4) {
            if (KC == 0) KSET = (KSET + 1) % 3;
            else if (KC == 1 && strlen(KTEXT) < sizeof KTEXT - 2) strcat(KTEXT, " ");
            else if (KC == 2) keys_key(K_BACK);
            else if (KC == 3) keys_done();
            return;
        }
        int len; const char *ch = utf8_at(KB[KSET][KR], KC, &len);
        if (len && strlen(KTEXT) + (size_t)len < sizeof KTEXT - 1) strncat(KTEXT, ch, (size_t)len);
    }
}

/* ---------------------------------------------------------------- Bluetooth devices */
static void draw_bt(void)
{
    draw_frame();
    scr_put(3, 3, "Bluetooth", A_BOLD);
    scr_put(3, 20, BT_ON ? "on" : "off", A_DIM);
    if (!NBTS) scr_put(5, 4, JOB ? "Looking for devices… put yours in pairing mode." : "Nothing found. Y looks again.", A_DIM);
    for (int i = 0, y = 5; i < NBTS && y < H - 5; i++, y++) {
        char *t = xasprintf("%s %-36.36s %s", BTS[i].conn ? "●" : " ", *BTS[i].name ? BTS[i].name : BTS[i].addr,
                            BTS[i].conn ? "connected" : BTS[i].paired ? "paired" : "");
        scr_put(y, 4, t, i == BSEL ? A_REV | A_BOLD : 0);
        free(t);
    }
    draw_msg("[A] Pair and connect  [X] Forget  [Y] Look again  [B] Back", NULL);
}

static void bt_key(int k)
{
    if (k == K_BACK) { VIEW = V_NETWORK; return; }
    if (k == K_UP && BSEL > 0) BSEL--;
    else if (k == K_DOWN && BSEL < NBTS - 1) BSEL++;
    else if (k == K_Y) job_start("Looking for devices", "bluetoothctl --timeout 8 scan on", NULL, 2);
    else if (k == K_X && NBTS) {
        char *c = xasprintf("bluetoothctl remove %s", BTS[BSEL].addr);
        job_start("Forgetting", c, NULL, 2); free(c);
    } else if (k == K_ENTER && NBTS) {
        const char *a = BTS[BSEL].addr;
        char *c = BTS[BSEL].paired ? xasprintf("bluetoothctl connect %s", a)
            : xasprintf("bluetoothctl --timeout 20 pair %s && bluetoothctl trust %s && bluetoothctl connect %s", a, a, a);
        job_start(BTS[BSEL].paired ? "Connecting" : "Pairing", c, NULL, 2); free(c);
    }
}

/* ---------------------------------------------------------------- entry points */
int network_tick(void) { return job_poll(); }

void network_draw(void)
{
    if (VIEW == V_NETWORK) draw_network();
    else if (VIEW == V_WIFI) draw_wifi();
    else if (VIEW == V_KEYS) draw_keys();
    else draw_bt();
}

void network_key(int k)
{
    if (VIEW == V_NETWORK) menu_key(k);
    else if (VIEW == V_WIFI) wifi_key(k);
    else if (VIEW == V_KEYS) keys_key(k);
    else bt_key(k);
}

int network_view(int v) { return v == V_NETWORK || v == V_WIFI || v == V_KEYS || v == V_BT; }
