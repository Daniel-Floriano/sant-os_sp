/* image.c: shows a picture on the handheld's screen. The text console is put in graphics mode
 * (KD_GRAPHICS, so the console stops drawing), the picture is decoded with stb_image, fitted to the
 * screen (box filter when shrinking, nearest pixel when growing) and written to /dev/fb0.
 * image_hide() gives the screen back to the console. Where there is no framebuffer (a terminal
 * over SSH, a desktop), image_show() returns -1 and the caller says so instead. */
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

static int graphics_on;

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

    /* fit inside the screen, keep the shape, centre it on black */
    int dw = sw, dh = (int)((long)ih * sw / iw);
    if (dh > sh) { dh = sh; dw = (int)((long)iw * sh / ih); }
    if (dw < 1) dw = 1;
    if (dh < 1) dh = 1;
    int ox = (sw - dw) / 2, oy = (sh - dh) / 2;
    unsigned char *base = mem + (size_t)v.yoffset * fx.line_length;
    for (int y = 0; y < sh; y++) {
        unsigned char *row = base + (size_t)y * fx.line_length + (size_t)v.xoffset * (v.bits_per_pixel / 8);
        int in_y = y >= oy && y < oy + dh;
        int y0 = (int)((long)(y - oy) * ih / dh), y1 = (int)((long)(y - oy + 1) * ih / dh);
        if (y1 <= y0) y1 = y0 + 1;
        for (int x = 0; x < sw; x++) {
            if (!in_y || x < ox || x >= ox + dw) { put_px(row, x, &v, 0, 0, 0); continue; }
            int x0 = (int)((long)(x - ox) * iw / dw), x1 = (int)((long)(x - ox + 1) * iw / dw);
            if (x1 <= x0) x1 = x0 + 1;
            unsigned r = 0, g = 0, b = 0, n = 0;
            for (int yy = y0; yy < y1 && yy < ih; yy++)
                for (int xx = x0; xx < x1 && xx < iw; xx++) {
                    const unsigned char *p = img + ((size_t)yy * iw + xx) * 3;
                    r += p[0]; g += p[1]; b += p[2]; n++;
                }
            if (!n) n = 1;
            put_px(row, x, &v, (int)(r / n), (int)(g / n), (int)(b / n));
        }
    }
    munmap(mem, len);
    stbi_image_free(img);
    close(fb);
    return 0;
}

void image_hide(void)
{
    if (graphics_on) { ioctl(STDIN_FILENO, KDSETMODE, KD_TEXT); graphics_on = 0; }
    scr_invalidate();                                      /* the console's text must be drawn again */
}
