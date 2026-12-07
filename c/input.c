/* input.c: turns the bytes the tty sends into keys: the prototype's keys (arrows, hjkl, Enter,
 * Backspace/Delete, q) plus the handheld's other buttons as sant-pad sends them (see sant_os.h). */
#include <string.h>
#include "sant_os.h"

static int q[64], qh, qt;
static unsigned char pend[16]; static int np;              /* an escape sequence still arriving */

static void push(int k) { if (k && (qt + 1) % 64 != qh) { q[qt] = k; qt = (qt + 1) % 64; } }

int input_next(void)
{
    if (qh == qt) return K_NONE;
    int k = q[qh]; qh = (qh + 1) % 64; return k;
}

int input_pending_esc(void) { return np > 0; }
void input_flush_esc(void) { np = 0; }

/* 1 = complete (key pushed or ignored), 0 = needs more bytes */
static int parse_esc(void)
{
    if (np < 2) return 0;
    if (pend[1] != '[' && pend[1] != 'O') return 1;        /* ESC + something else: ignore */
    if (np < 3) return 0;
    unsigned char c = pend[np - 1];
    if (pend[1] == 'O' || (c >= 'A' && c <= 'Z')) {
        switch (c) {
        case 'A': push(K_UP); break;    case 'B': push(K_DOWN); break;
        case 'C': push(K_RIGHT); break; case 'D': push(K_LEFT); break;
        case 'H': push(K_START); break;
        }
        return 1;
    }
    if (c == '~') {
        int n = 0;
        for (int i = 2; i < np - 1; i++) if (pend[i] >= '0' && pend[i] <= '9') n = n * 10 + (pend[i] - '0'); else break;
        switch (n) {
        case 3: push(K_BACK); break;                        /* forward Delete */
        case 5: push(K_PGUP); break;  case 6: push(K_PGDN); break;
        case 1: case 7: push(K_START); break;               /* Home = Start */
        }
        return 1;
    }
    if (np >= (int)sizeof pend) return 1;
    return 0;
}

void input_feed(const unsigned char *b, int n)
{
    for (int i = 0; i < n; i++) {
        unsigned char c = b[i];
        if (np) {
            if (c == 27) { np = 0; }                       /* a new ESC: the old one was alone */
            else { pend[np++] = c; if (parse_esc()) np = 0; continue; }
        }
        switch (c) {
        case 27: pend[0] = c; np = 1; break;
        case 'l': push(K_RIGHT); break; case 'h': push(K_LEFT); break;
        case 'k': push(K_UP); break;    case 'j': push(K_DOWN); break;
        case 'q': case 'Q': push(K_QUIT); break;
        case '\r': case '\n': case ' ': push(K_ENTER); break;
        case 127: case 8: push(K_BACK); break;
        case 'x': case 'f': push(K_X); break;               /* f(ocus) and c(ontents) for keyboards */
        case 'y': case 'c': push(K_Y); break;
        case '[': push(K_L2); break;    case ']': push(K_R2); break;
        case '\t': push(K_SELECT); break; case 'm': push(K_MENU); break;
        }
    }
}
