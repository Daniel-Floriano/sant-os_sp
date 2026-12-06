/* Prints one line per date for Python to check: y m d day weekday monthlen y' m' d' */
#include <stdio.h>
#include "calendar.h"
int main(void)
{
    for (i64 y = 1600; y <= 2400; y++)
        for (int m = 1; m <= 12; m++) {
            int ml = month_len(y, m);
            for (int d = 1; d <= ml; d++) {
                i64 dn = days_from_civil(y, m, d), y2; int m2, d2;
                civil_from_days(dn, &y2, &m2, &d2);
                printf("%lld %d %d %lld %d %d %lld %d %d\n", (long long)y, m, d, (long long)dn, weekday_mon0(dn), ml, (long long)y2, m2, d2);
            }
        }
    /* moon phase for a few days (noon UTC), printed as: day-number phase */
    i64 probes[] = { days_from_civil(2026, 11, 18), days_from_civil(2026, 11, 24), days_from_civil(2000, 1, 6), days_from_civil(2026, 11, 9) };
    for (int i = 0; i < 4; i++) printf("MOON %lld %d\n", (long long)probes[i], moon_phase8(probes[i] * 86400 + 43200));
    return 0;
}
