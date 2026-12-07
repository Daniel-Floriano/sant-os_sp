/* image.c: shows a picture full screen. The picture is decoded with stb_image and fitted to the
 * screen (an average of the source pixels under each screen pixel), then drawn one of two ways:
 *   sixel        in the foot terminal (the kiosk display): sixel graphics written to the terminal
 *   framebuffer  on the bare Linux console: the console is put in KD_GRAPHICS mode and the
 *                pixels go to /dev/fb0
 * image_hide() gives the screen back to the text. Where neither works (a terminal over SSH),
 * image_show() returns -1 and the caller says so instead. */
#include <fcntl.h>
#include <linux/fb.h>
#include <linux/kd.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>
#include "sant_os.h"

#define STB_IMAGE_IMPLEMENTATION
#define STBI_ONLY_PNG
#define STBI_ONLY_JPEG
#define STBI_ONLY_GIF
#define STBI_ONLY_BMP
#define STBI_FAILURE_USERMSG
#define STBI_NO_HDR
#define STBI_NO_LINEAR
#include "third_party/stb_image.h"

static int graphics_on, sixel_on;

/* Fit iw x ih into at most sw x sh, keeping the shape; the average colour of the source pixels
 * that land on each target pixel. Returns a malloc'd RGB buffer of *dw x *dh. */
static unsigned char *fit(const unsigned char *img, int iw, int ih, int sw, int sh, int *dw_, int *dh_)
{
    int dw = sw, dh = (int)((long)ih * sw / iw);
    if (dh > sh) { dh = sh; dw = (int)((long)iw * sh / ih); }
    if (dw > iw && dh > ih && iw * 4 < sw && ih * 4 < sh) { dw = iw * 4; dh = ih * 4; }   /* tiny pictures: at most 4x */
    if (dw < 1) dw = 1;
    if (dh < 1) dh = 1;
    unsigned char *out = xmalloc((size_t)dw * dh * 3);
    for (int y = 0; y < dh; y++) {
        int y0 = (int)((long)y * ih / dh), y1 = (int)((long)(y + 1) * ih / dh);
        if (y1 <= y0) y1 = y0 + 1;
        for (int x = 0; x < dw; x++) {
            int x0 = (int)((long)x * iw / dw), x1 = (int)((long)(x + 1) * iw / dw);
            if (x1 <= x0) x1 = x0 + 1;
            unsigned r = 0, g = 0, b = 0, n = 0;
            for (int yy = y0; yy < y1 && yy < ih; yy++)
                for (int xx = x0; xx < x1 && xx < iw; xx++) {
                    const unsigned char *p = img + ((size_t)yy * iw + xx) * 3;
                    r += p[0]; g += p[1]; b += p[2]; n++;
                }
            if (!n) n = 1;
            unsigned char *o = out + ((size_t)y * dw + x) * 3;
            o[0] = (unsigned char)(r / n); o[1] = (unsigned char)(g / n); o[2] = (unsigned char)(b / n);
        }
    }
    *dw_ = dw; *dh_ = dh;
    return out;
}

/* ---- sixel: a 6 x 7 x 6 colour cube (252 colours) with a 4x4 ordered dither ---- */
static int use_sixel(void)
{
    const char *g = getenv("SANT_GRAPHICS"), *t = getenv("TERM");
    if (g && *g) return !strcmp(g, "sixel");
    return t && !strncmp(t, "foot", 4);
}

static void wr(const char *s, size_t n) { while (n) { ssize_t k = write(STDOUT_FILENO, s, n); if (k <= 0) return; s += k; n -= (size_t)k; } }

static int sixel_show(const char *file)
{
    struct winsize ws;
    if (ioctl(STDOUT_FILENO, TIOCGWINSZ, &ws) < 0 || !ws.ws_xpixel || !ws.ws_ypixel || !ws.ws_col || !ws.ws_row) return -1;
    int cw = ws.ws_xpixel / ws.ws_col, ch = ws.ws_ypixel / ws.ws_row;
    int iw, ih, ic;
    unsigned char *img = stbi_load(file, &iw, &ih, &ic, 3);
    if (!img) return -2;
    int dw, dh;                                            /* leave the bottom row for the caption */
    unsigned char *px = fit(img, iw, ih, ws.ws_col * cw, (ws.ws_row - 1) * ch, &dw, &dh);
    stbi_image_free(img);
    static const int bayer[16] = { 0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5 };
    static const int lv[3] = { 6, 7, 6 };
    unsigned char *idx = xmalloc((size_t)dw * dh);
    for (int y = 0; y < dh; y++)
        for (int x = 0; x < dw; x++) {
            const unsigned char *p = px + ((size_t)y * dw + x) * 3;
            int q[3], t = bayer[(y & 3) * 4 + (x & 3)];
            for (int c = 0; c < 3; c++) {
                int v = p[c] * (lv[c] - 1) * 16 + t * 255;       /* scaled by 16*255 */
                q[c] = v / (255 * 16); if (q[c] > lv[c] - 1) q[c] = lv[c] - 1;
            }
            idx[(size_t)y * dw + x] = (unsigned char)((q[0] * 7 + q[1]) * 6 + q[2]);
        }
    free(px);
    sbuf o = { 0 };
    char t[64];
    int col = (ws.ws_col * cw - dw) / 2 / cw, row = ((ws.ws_row - 1) * ch - dh) / 2 / ch;
    snprintf(t, sizeof t, "\033[0m\033[2J\033[%d;%dH\033P0;1;0q\"1;1;%d;%d", row + 1, col + 1, dw, dh);
    sb_add(&o, t);
    for (int i = 0; i < 252; i++) {
        int r = i / 42, g = (i / 6) % 7, b = i % 6;
        snprintf(t, sizeof t, "#%d;2;%d;%d;%d", i, r * 100 / 5, g * 100 / 6, b * 100 / 5);
        sb_add(&o, t);
    }
    unsigned char *bits = xmalloc((size_t)dw);
    for (int y0 = 0; y0 < dh; y0 += 6) {
        char used[252] = { 0 };
        for (int y = y0; y < y0 + 6 && y < dh; y++) for (int x = 0; x < dw; x++) used[idx[(size_t)y * dw + x]] = 1;
        int first = 1;
        for (int c = 0; c < 252; c++) {
            if (!used[c]) continue;
            for (int x = 0; x < dw; x++) {
                int v = 0;
                for (int k = 0; k < 6 && y0 + k < dh; k++) if (idx[(size_t)(y0 + k) * dw + x] == c) v |= 1 << k;
                bits[x] = (unsigned char)v;
            }
            snprintf(t, sizeof t, "%s#%d", first ? "" : "$", c); sb_add(&o, t); first = 0;
            for (int x = 0; x < dw; ) {                    /* run-length: !<count><char> */
                int n = 1; while (x + n < dw && bits[x + n] == bits[x]) n++;
                char sc = (char)(63 + bits[x]);
                if (n > 3) { snprintf(t, sizeof t, "!%d%c", n, sc); sb_add(&o, t); }
                else for (int k = 0; k < n; k++) sb_addn(&o, &sc, 1);
                x += n;
            }
        }
        sb_add(&o, "-");
    }
    sb_add(&o, "\033\\");
    char *name = str_clip(base_name(file), ws.ws_col - 30 > 8 ? ws.ws_col - 30 : 8);
    snprintf(t, sizeof t, "\033[%d;3H\033[2m", ws.ws_row);
    sb_add(&o, t); sb_add(&o, name); sb_add(&o, "   [←→] Next   [B] Back\033[0m");
    free(name);
    wr(o.s, o.n);
    free(o.s); free(bits); free(idx);
    sixel_on = 1;
    return 0;
}

int image_info(const char *file, int *w, int *h)
{
    int c;
    return stbi_info(file, w, h, &c);
}

static void put_px(unsigned char *row, int x, const struct fb_var_screeninfo *v, int r, int g, int b)
{
    unsigned px = ((unsigned)(r >> (8 - v->red.length)) << v->red.offset) |
                  ((unsigned)(g >> (8 - v->green.length)) << v->green.offset) |
                  ((unsigned)(b >> (8 - v->blue.length)) << v->blue.offset);
    if (v->transp.length) px |= ((1u << v->transp.length) - 1) << v->transp.offset;
    switch (v->bits_per_pixel) {
    case 32: ((uint32_t *)row)[x] = px; break;
    case 16: ((uint16_t *)row)[x] = (uint16_t)px; break;
    case 24: row[x * 3] = (unsigned char)px; row[x * 3 + 1] = (unsigned char)(px >> 8); row[x * 3 + 2] = (unsigned char)(px >> 16); break;
    }
}

int image_show(const char *file)
{
    if (use_sixel()) return sixel_show(file);
    int fb = open("/dev/fb0", O_RDWR);
    if (fb < 0) return -1;
    struct fb_var_screeninfo v; struct fb_fix_screeninfo fx;
    if (ioctl(fb, FBIOGET_VSCREENINFO, &v) < 0 || ioctl(fb, FBIOGET_FSCREENINFO, &fx) < 0 ||
        (v.bits_per_pixel != 16 && v.bits_per_pixel != 24 && v.bits_per_pixel != 32)) { close(fb); return -1; }
    int sw = (int)v.xres, sh = (int)v.yres;
    int iw, ih, ic;
    unsigned char *img = stbi_load(file, &iw, &ih, &ic, 3);
    if (!img) { close(fb); return -2; }
    size_t len = (size_t)fx.line_length * v.yres_virtual;
    unsigned char *mem = mmap(NULL, len, PROT_READ | PROT_WRITE, MAP_SHARED, fb, 0);
    if (mem == MAP_FAILED) { stbi_image_free(img); close(fb); return -1; }
    if (ioctl(STDIN_FILENO, KDSETMODE, KD_GRAPHICS) == 0) graphics_on = 1;

    int dw, dh;
    unsigned char *px = fit(img, iw, ih, sw, sh, &dw, &dh);
    int ox = (sw - dw) / 2, oy = (sh - dh) / 2;
    unsigned char *base = mem + (size_t)v.yoffset * fx.line_length;
    for (int y = 0; y < sh; y++) {
        unsigned char *row = base + (size_t)y * fx.line_length + (size_t)v.xoffset * (v.bits_per_pixel / 8);
        for (int x = 0; x < sw; x++) {
            if (y < oy || y >= oy + dh || x < ox || x >= ox + dw) { put_px(row, x, &v, 0, 0, 0); continue; }
            const unsigned char *p = px + ((size_t)(y - oy) * dw + (x - ox)) * 3;
            put_px(row, x, &v, p[0], p[1], p[2]);
        }
    }
    free(px);
    munmap(mem, len);
    stbi_image_free(img);
    close(fb);
    return 0;
}

void image_hide(void)
{
    if (sixel_on) { wr("\033[0m\033[2J", strlen("\033[0m\033[2J")); sixel_on = 0; }
    if (graphics_on) { ioctl(STDIN_FILENO, KDSETMODE, KD_TEXT); graphics_on = 0; }
    scr_invalidate();                                      /* the console's text must be drawn again */
}
