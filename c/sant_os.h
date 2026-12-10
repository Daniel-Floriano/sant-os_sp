/* sant_os.h: shared declarations for Sant OS, the text-first interface of the handheld. */
#ifndef SANT_OS_H
#define SANT_OS_H

#include <stddef.h>
#include <stdint.h>
#include "calendar.h"

#define SANT_VERSION "0.11.0"

/* ---- text (text.c): UTF-8, display width, clipping, wrapping ---- */
size_t utf8_decode(const char *s, uint32_t *cp);          /* bytes used (>= 1), U+FFFD on bad input */
int    utf8_encode(uint32_t cp, char *out);               /* bytes written (1..4) */
int    cp_width(uint32_t cp);                              /* 0, 1 or 2 cells */
int    str_width(const char *s);                           /* display width in cells */
int    str_chars(const char *s);                           /* number of code points */
char  *str_clip(const char *s, int max);                   /* malloc'd; ends in … when cut */
char  *xstrdup(const char *s);
char  *xstrndup(const char *s, size_t n);
void  *xmalloc(size_t n);
void  *xrealloc(void *p, size_t n);
char  *xasprintf(const char *fmt, ...) __attribute__((format(printf, 1, 2)));

typedef struct { char **v; int n, cap; } strlist;
void   sl_push(strlist *l, char *s);                       /* takes ownership */
void   sl_free(strlist *l);
void   wrap_text(const char *text, int width, strlist *out); /* '\n' starts a new paragraph */

typedef struct { char *s; size_t n, cap; } sbuf;           /* a growing string */
void   sb_addn(sbuf *b, const char *s, size_t n);
void   sb_add(sbuf *b, const char *s);
char  *sb_take(sbuf *b);                                   /* the string, malloc'd; the buffer is emptied */
void   sb_clear(sbuf *b);

/* ---- screen (term.c): a grid of cells, drawn with a diff renderer ---- */
enum { A_BOLD = 1, A_DIM = 2, A_REV = 4, A_UNDER = 8 };
extern int W, H;                                           /* screen size in cells */
int   term_init(void);                                     /* raw mode, alternate screen */
void  term_restore(void);
void  term_size(void);                                     /* re-read the size, resize the grid */
void  scr_clear(void);                                     /* start a new frame */
void  scr_put(int y, int x, const char *s, int attr);      /* clipped to the screen */
void  scr_putn(int y, int x, const char *s, int maxchars, int attr);
void  scr_fill(int y, int x, const char *ch, int count, int attr);
void  scr_color(uint32_t rgb);                             /* text colour (0xrrggbb) for the next puts; 0 = default */
void  scr_flush(void);                                     /* write only what changed */
void  scr_invalidate(void);                                /* next flush redraws everything */
int   term_fd(void);

/* ---- input (input.c): keys from the tty. The handheld's buttons arrive as keys too: sant-pad
 * turns each button into its own key on a virtual keyboard, with the kernel's key repeat:
 *   D-pad arrows   A Enter   B Backspace   X x   Y y   L1 PgUp   R1 PgDn   L2 [   R2 ]
 *   Start Home   Select Tab   Menu m ---- */
enum key {
    K_NONE = 0, K_UP, K_DOWN, K_LEFT, K_RIGHT, K_ENTER /* A */, K_BACK /* B */, K_X, K_Y,
    K_PGUP /* L1 */, K_PGDN /* R1 */, K_L2, K_R2 /* kept for the public/private switch */, K_START, K_SELECT, K_MENU, K_QUIT
};
void input_feed(const unsigned char *buf, int n);          /* parse bytes read from the tty */
int  input_next(void);                                     /* next queued key or K_NONE */
int  input_pending_esc(void);                              /* a lone ESC is waiting for its tail */
void input_flush_esc(void);                                /* give up waiting: drop the lone ESC */

/* ---- files (files.c) ---- */
enum ftype { F_VCF, F_ICS, F_CSV, F_MD, F_TXT, F_MKV, F_FLAC, F_FFV1, F_EPUB, F_IMG, F_SH /* ports, at the root only */, F_NTYPES };
typedef struct { strlist f[F_NTYPES]; char *root; char *err; } fileset;
void resolve_root(fileset *fs, const char *arg, const char *argv0);
void scan_files(fileset *fs);
const char *base_name(const char *path);

/* ---- contacts (vcard.c) ---- */
typedef struct { char *kind, *label, *value; } vfield;
typedef struct { char *name, *sub, *src; vfield *f; int nf; } contact;
typedef struct { contact *v; int n; } contacts;
void load_contacts(const strlist *files, contacts *out);

/* ---- books (epub.c) ---- */
typedef struct { char *text; int heading; } block;         /* one paragraph */
typedef struct { char *path; char *title; block *b; int nb; int loaded; strlist ids; int *idblk; } chapter;
typedef struct { char *title; char *frag; int chapter; int blk; int depth; } tocent;
typedef struct {
    char *file, *title, *author, *err;
    chapter *ch; int nch;
    tocent *toc; int ntoc;
    unsigned char *zip; size_t zlen;
} book;
book *book_open(const char *file, int metadata_only);
int   book_load_chapter(book *b, int i);                   /* parse a chapter's text on demand */
void  book_free(book *b);
book *text_open(const char *file);                         /* a .txt or .md file as a one-chapter book */

/* ---- saved places (state.c) ---- */
typedef struct { int chapter, blk, wpm; } place;
place state_get(const char *root, const char *file);
void  state_set(const char *root, const char *file, place p);

/* ---- images (image.c) ---- */
int  image_info(const char *file, int *w, int *h);         /* 1 if it decodes */
int  image_show(const char *file);                         /* 0 shown, -1 no framebuffer, -2 bad file */
void image_hide(void);

/* ---- sound (sound.c): button sounds and background music; silent when there is no libasound ---- */
void sound_apply(int sfx_on, int music, int vol);          /* music: piece index or -1; vol 0..10 */
void sound_key(int k);                                     /* the sound of a button */
long sound_music_pos(void);                              /* samples into the piece playing, or -1 */
void sound_music_seek(long pos);                         /* the next sound_apply starts its piece there */
void sound_pause(int on);                                  /* let go of the device while a game runs */
int  sound_pieces(void);
const char *sound_piece_key(int i);
const char *sound_piece_title(int i);
int  sound_test(const char *path, int piece, int secs);    /* render to a WAV file, no device */

/* ---- time ---- */
long long now_ms(void);

/* ---- the screens of Sant OS (views.c, reader.c, main.c) ---- */
enum view { V_DAY, V_MONTH, V_READER, V_CONTENTS, V_FOCUS, V_IMAGE, V_SETTINGS, V_LIBRARY,
            V_NETWORK, V_WIFI, V_KEYS, V_BT };
enum { T_BOOK, T_PICTURE, T_NOTE, T_PORT };

typedef struct {
    int kind; char *file;
    int dated; i64 day;               /* from a name that starts YYYY-MM-DD */
    int meta;                         /* details below have been read */
    char *title, *author, *err; int nch, w, h;
} thing;

extern fileset FS;
extern contacts PEOPLE_LIST;
extern thing *THINGS; extern int NTHINGS;
extern int VIEW, ITEM, LSEL[3];
extern i64 SELDAY, TODAY;
extern char MSG[512];
extern int HOME_VIEW;                 /* where B leaves a book or picture: V_DAY or V_LIBRARY */
extern int SHOW_HELP;                 /* footer help on or off (Select) */

void build_things(void);
int  shown_things(const int **v);
void list_select(int i);             /* select row i of that list */
void port_play(const char *file);    /* main.c: start a game through sant_play */    /* the things listed now: that day's in the day view, all in the library */
void thing_meta(thing *t);

/* views.c */
void update_today(void);
void draw_frame(void);                /* border, version stamp, header rule, header */
void draw_msg(const char *help, const char *right);
void draw_day(void);
void draw_month(void);
void day_key(int k);
void month_key(int k);

/* reader.c: books and notes, the contents list, focus mode */
int  reader_open(const char *file, int kind);   /* 0 ok, else MSG is set */
void reader_draw(void);
void reader_key(int k);
long reader_due_ms(void);             /* ms until focus mode shows the next word, or -1 */
void reader_tick(void);
void reader_close(void);

/* network.c: Menu > Network (Wi-Fi, VPN, ad blocking, Bluetooth, news sync) */
void network_open(void);
void network_draw(void);
void network_key(int k);
int  network_view(int v);
int  network_tick(void);              /* call often; 1 when a news sync has just ended */

/* pictures */
void picture_open(int thing_index);
void picture_key(int k);
#endif
