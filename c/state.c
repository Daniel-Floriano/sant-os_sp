/* state.c: where you left off in each book. One plain text file, $SANT_ROOT/.sant_os/places,
 * one line per book, tab-separated: <path relative to the root> <chapter> <paragraph> <wpm>.
 * The Rust build of Sant OS reads and writes the same file. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include "sant_os.h"

static const char *rel(const char *root, const char *file)
{
    size_t n = strlen(root);
    if (!strncmp(file, root, n) && file[n] == '/') return file + n + 1;
    return file;
}

place state_get(const char *root, const char *file)
{
    place p = { 0, 0, 250 };
    if (!root) return p;
    char *path = xasprintf("%s/.sant_os/places", root);
    FILE *f = fopen(path, "r");
    free(path);
    if (!f) return p;
    const char *want = rel(root, file);
    char *line = NULL; size_t cap = 0;
    while (getline(&line, &cap, f) >= 0) {
        char *t = strchr(line, '\t');
        if (!t) continue;
        *t = 0;
        if (strcmp(line, want)) continue;
        int c, b, w;
        if (sscanf(t + 1, "%d\t%d\t%d", &c, &b, &w) == 3) { p.chapter = c < 0 ? 0 : c; p.blk = b < 0 ? 0 : b; p.wpm = w >= 50 && w <= 1500 ? w : 250; }
    }
    free(line); fclose(f);
    return p;
}

void state_set(const char *root, const char *file, place p)
{
    if (!root) return;
    char *dir = xasprintf("%s/.sant_os", root), *path = xasprintf("%s/places", dir), *tmp = xasprintf("%s/places.new", dir);
    mkdir(dir, 0755);
    const char *want = rel(root, file);
    FILE *in = fopen(path, "r"), *out = fopen(tmp, "w");
    if (out) {
        char *line = NULL; size_t cap = 0;
        while (in && getline(&line, &cap, in) >= 0) {
            char *t = strchr(line, '\t');
            if (!t || (size_t)(t - line) != strlen(want) || strncmp(line, want, strlen(want))) fputs(line, out);
        }
        free(line);
        fprintf(out, "%s\t%d\t%d\t%d\n", want, p.chapter, p.blk, p.wpm);
        if (fclose(out) == 0) rename(tmp, path);
    }
    if (in) fclose(in);
    free(dir); free(path); free(tmp);
}
