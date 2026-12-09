/* files.c: find the root folder and sort its files by type. */
#include <dirent.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/stat.h>
#include <unistd.h>
#include "sant_os.h"

const char *base_name(const char *p) { const char *s = strrchr(p, '/'); return s ? s + 1 : p; }

static int is_dir(const char *p) { struct stat st; return stat(p, &st) == 0 && S_ISDIR(st.st_mode); }

void resolve_root(fileset *fs, const char *arg, const char *argv0)
{
    const char *want = arg && *arg ? arg : getenv("SANT_ROOT");
    char buf[PATH_MAX];
    fs->root = NULL; fs->err = NULL;
    if (want && *want) {                                   /* asked for a folder: use exactly that one */
        if (is_dir(want) && realpath(want, buf)) fs->root = xstrdup(buf);
        else fs->err = xasprintf("Folder not found: %s", want);
        return;
    }
    char here[PATH_MAX] = "";
    ssize_t n = readlink("/proc/self/exe", here, sizeof here - 1);
    if (n > 0) here[n] = 0; else if (!realpath(argv0, here)) here[0] = 0;
    char *slash = strrchr(here, '/'); if (slash) *slash = 0;
    const char *home = getenv("HOME");
    char *cand[3] = { xasprintf("%s/sample", here), xasprintf("%s/sample-files", here),
                      xasprintf("%s/sant-files", home ? home : "") };
    for (int i = 0; i < 3; i++)
        if (!fs->root && is_dir(cand[i]) && realpath(cand[i], buf)) fs->root = xstrdup(buf);
    for (int i = 0; i < 3; i++) free(cand[i]);
}

static int ext_type(const char *name)
{
    const char *e = strrchr(name, '.');
    if (!e) return -1;
    e++;
    static const struct { const char *e; int t; } T[] = {
        { "vcf", F_VCF }, { "ics", F_ICS }, { "csv", F_CSV }, { "md", F_MD }, { "txt", F_TXT },
        { "mkv", F_MKV }, { "flac", F_FLAC }, { "ffv1", F_FFV1 }, { "epub", F_EPUB },
        { "png", F_IMG }, { "jpg", F_IMG }, { "jpeg", F_IMG }, { "gif", F_IMG }, { "bmp", F_IMG }, { "sh", F_SH },
    };
    for (size_t i = 0; i < sizeof T / sizeof T[0]; i++) if (strcasecmp(e, T[i].e) == 0) return T[i].t;
    return -1;
}

static int has_port(const char *dir, const char *name)    /* is there a <name>.sh beside it (any case) */
{
    DIR *d = opendir(dir); struct dirent *de; size_t n = strlen(name); int yes = 0;
    while (d && !yes && (de = readdir(d))) yes = !strncasecmp(de->d_name, name, n) && !strcasecmp(de->d_name + n, ".sh");
    if (d) closedir(d);
    return yes;
}

static void walk(fileset *fs, const char *dir, int depth)
{
    if (depth > 12) return;
    DIR *d = opendir(dir);
    if (!d) return;
    struct dirent *de;
    while ((de = readdir(d))) {
        if (de->d_name[0] == '.') continue;                /* ._junk, .DS_Store, .sant_os, .Trashes */
        char *p = xasprintf("%s/%s", dir, de->d_name);
        struct stat st;
        if (stat(p, &st) == 0) {
            if (S_ISDIR(st.st_mode)) {
                /* a port's own folder (beside its .sh) and PortMaster hold game data, not your files */
                if (strcasecmp(de->d_name, "PortMaster") && !has_port(dir, de->d_name)) walk(fs, p, depth + 1);
            } else if (S_ISREG(st.st_mode)) {
                int t = ext_type(de->d_name);
                if (t == F_SH && depth) t = -1;
                if (t >= 0) { sl_push(&fs->f[t], p); p = NULL; }
            }
        }
        free(p);
    }
    closedir(d);
}

static int by_name(const void *a, const void *b)
{
    const char *x = *(char *const *)a, *y = *(char *const *)b;
    int c = strcasecmp(base_name(x), base_name(y));
    return c ? c : strcmp(x, y);
}

void scan_files(fileset *fs)
{
    for (int t = 0; t < F_NTYPES; t++) sl_free(&fs->f[t]);
    if (!fs->root) return;
    walk(fs, fs->root, 0);
    for (int t = 0; t < F_NTYPES; t++)
        if (fs->f[t].n > 1) qsort(fs->f[t].v, (size_t)fs->f[t].n, sizeof(char *), by_name);
}
