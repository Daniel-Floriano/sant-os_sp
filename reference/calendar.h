/*
 * calendar.h: the date math Sant OS needs, in plain C, no libraries, no time zones, no <time.h>.
 *
 * A "day number" is days since 1970-01-01 (the Unix epoch), so 0 = 1970-01-01 (a Thursday).
 * Everything is integer arithmetic. These are Howard Hinnant's days_from_civil / civil_from_days
 * algorithms; the shell prototype's versions were checked against Python for every date 1900-2100,
 * and these C versions were checked against Python for 1600-2400 (see calendar_test.c).
 *
 * Why not <time.h>? The UI moves around by whole days (SELDAY +/- 1, +/- 7) and needs month
 * lengths and weekdays for any month, with no dependence on the local time zone or on 32-bit time_t.
 */
#ifndef SANT_CALENDAR_H
#define SANT_CALENDAR_H

#include <stdint.h>

typedef int64_t i64;

/* y/m/d (m = 1..12, d = 1..31)  ->  day number */
static inline i64 days_from_civil(i64 y, int m, int d)
{
    if (m <= 2) y -= 1;                                    /* the year starts in March internally */
    i64 era = (y >= 0 ? y : y - 399) / 400;                /* 400-year cycles (146097 days each)  */
    i64 yoe = y - era * 400;                               /* year of era, 0..399                 */
    i64 mp  = (m > 2) ? m - 3 : m + 9;                     /* March = 0 ... February = 11         */
    i64 doy = (153 * mp + 2) / 5 + d - 1;                  /* day of year, 0..365                 */
    i64 doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;       /* day of era, 0..146096               */
    return era * 146097 + doe - 719468;                    /* 719468 = days from 0000-03-01 to 1970-01-01 */
}

/* day number  ->  y/m/d */
static inline void civil_from_days(i64 z, i64 *y, int *m, int *d)
{
    z += 719468;
    i64 era = (z >= 0 ? z : z - 146096) / 146097;
    i64 doe = z - era * 146097;
    i64 yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    i64 doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    i64 mp  = (5 * doy + 2) / 153;
    *d = (int)(doy - (153 * mp + 2) / 5 + 1);
    *m = (int)(mp < 10 ? mp + 3 : mp - 9);
    *y = yoe + era * 400 + (*m <= 2);
}

/* 0 = Monday ... 6 = Sunday (Sant OS's month grid starts on Monday). Day 0 was a Thursday = 3. */
static inline int weekday_mon0(i64 days)
{
    return (int)(((days + 3) % 7 + 7) % 7);
}

static inline int is_leap(i64 y) { return (y % 4 == 0 && y % 100 != 0) || y % 400 == 0; }

static inline int month_len(i64 y, int m)
{
    static const int len[12] = { 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31 };
    return (m == 2 && is_leap(y)) ? 29 : len[m - 1];
}

/*
 * Moon phase as 0..7: 0 new, 1 waxing crescent, 2 first quarter, 3 waxing gibbous, 4 full,
 * 5 waning gibbous, 6 last quarter, 7 waning crescent. Glyphs in that order: 🌑🌒🌓🌔🌕🌖🌗🌘
 * (the Linux text console cannot draw these; use an ASCII/own-font fallback there).
 *
 * Mean-lunation approximation: a reference new moon (2000-01-06 18:14 UTC = 947182440) and the
 * mean synodic month rounded to whole seconds (2551443 s = 29.530589 days). Accurate to roughly
 * a day, so it can be off near a phase boundary. Sant OS evaluates it at NOON UTC of the day
 * being viewed:  unix_time = day_number * 86400 + 43200.
 */
static inline int moon_phase8(i64 unix_time)
{
    const i64 ref = 947182440, syn = 2551443;
    i64 r = ((unix_time - ref) % syn + syn) % syn;         /* seconds into the current lunation */
    return (int)(((r * 8 + syn / 2) / syn) % 8);
}

#endif
