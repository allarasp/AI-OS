/* The C half of the kernel's minimal C library for QuickJS: strings,
 * formatting, number parsing, time conversion. memcpy/memmove/memset/
 * memcmp come from Rust's compiler_builtins; malloc, math, the clock and
 * the log from kernel/src/js/libc.rs. */
#include "aios_libc.h"
#include "quickjs/dtoa.h"

/* provided by Rust */
void aios_log_write(const char *s, size_t n);
void aios_abort_msg(const char *s, size_t n) __attribute__((noreturn));
long long aios_wall_us(void);
long long aios_mono_us(void);
int aios_tz_offset_min(void);

int errno;
struct AIOS_FILE { int fd; };
static struct AIOS_FILE out_file = { 1 }, err_file = { 2 };
FILE *stdout = &out_file;
FILE *stderr = &err_file;

/* ------------------------------------------------------------ strings */

void *memchr(const void *s, int c, size_t n)
{
    const unsigned char *p = s;
    for (size_t i = 0; i < n; i++)
        if (p[i] == (unsigned char)c)
            return (void *)(p + i);
    return NULL;
}

int strcmp(const char *a, const char *b)
{
    while (*a && *a == *b)
        a++, b++;
    return (unsigned char)*a - (unsigned char)*b;
}

int strncmp(const char *a, const char *b, size_t n)
{
    for (; n; n--, a++, b++) {
        if (*a != *b || !*a)
            return (unsigned char)*a - (unsigned char)*b;
    }
    return 0;
}

char *strchr(const char *s, int c)
{
    for (;; s++) {
        if (*s == (char)c)
            return (char *)s;
        if (!*s)
            return NULL;
    }
}

char *strrchr(const char *s, int c)
{
    const char *r = NULL;
    for (;; s++) {
        if (*s == (char)c)
            r = s;
        if (!*s)
            return (char *)r;
    }
}

char *strstr(const char *h, const char *n)
{
    size_t ln = strlen(n);
    if (!ln)
        return (char *)h;
    for (; *h; h++)
        if (*h == *n && !strncmp(h, n, ln))
            return (char *)h;
    return NULL;
}

char *strcpy(char *d, const char *s)
{
    char *r = d;
    while ((*d++ = *s++))
        ;
    return r;
}

char *strncpy(char *d, const char *s, size_t n)
{
    size_t i = 0;
    for (; i < n && s[i]; i++)
        d[i] = s[i];
    for (; i < n; i++)
        d[i] = 0;
    return d;
}

char *strcat(char *d, const char *s)
{
    strcpy(d + strlen(d), s);
    return d;
}

char *strdup(const char *s)
{
    size_t n = strlen(s) + 1;
    char *p = malloc(n);
    if (p)
        memcpy(p, s, n);
    return p;
}

int abs(int x) { return x < 0 ? -x : x; }
long labs(long x) { return x < 0 ? -x : x; }
long long llabs(long long x) { return x < 0 ? -x : x; }
char *getenv(const char *name) { (void)name; return NULL; }

/* ------------------------------------------------------------ numbers */

double strtod(const char *s, char **end)
{
    JSATODTempMem tmp;
    const char *p = s, *next;
    while (isspace((unsigned char)*p))
        p++;
    double d = js_atod(p, &next, 10, 0, &tmp);
    if (end)
        *end = (char *)(next == p ? s : next);
    return d;
}

unsigned long long strtoull(const char *s, char **end, int base)
{
    const char *p = s;
    int neg = 0;
    unsigned long long v = 0;
    while (isspace((unsigned char)*p))
        p++;
    if (*p == '+' || *p == '-')
        neg = *p++ == '-';
    if ((base == 0 || base == 16) && p[0] == '0' && (p[1] | 32) == 'x') {
        p += 2;
        base = 16;
    } else if (base == 0) {
        base = *p == '0' ? 8 : 10;
    }
    const char *start = p;
    for (;; p++) {
        int c = *p, d;
        if (isdigit(c))
            d = c - '0';
        else if (isalpha(c))
            d = (c | 32) - 'a' + 10;
        else
            break;
        if (d >= base)
            break;
        v = v * base + d;
    }
    if (end)
        *end = (char *)(p == start ? s : p);
    return neg ? -v : v;
}

long long strtoll(const char *s, char **end, int base) { return (long long)strtoull(s, end, base); }
long strtol(const char *s, char **end, int base) { return (long)strtoull(s, end, base); }
unsigned long strtoul(const char *s, char **end, int base) { return (unsigned long)strtoull(s, end, base); }
int atoi(const char *s) { return (int)strtol(s, NULL, 10); }

void qsort(void *base, size_t n, size_t size, int (*cmp)(const void *, const void *))
{
    /* insertion sort through a small buffer: only used on tiny arrays */
    unsigned char tmp[256], *b = base;
    if (size > sizeof(tmp))
        abort();
    for (size_t i = 1; i < n; i++) {
        size_t j = i;
        memcpy(tmp, b + i * size, size);
        while (j > 0 && cmp(b + (j - 1) * size, tmp) > 0) {
            memcpy(b + j * size, b + (j - 1) * size, size);
            j--;
        }
        memcpy(b + j * size, tmp, size);
    }
}

/* ---------------------------------------------------------- formatting */

struct out {
    char *buf;
    size_t cap, len;
};

static void put(struct out *o, char c)
{
    if (o->len + 1 < o->cap)
        o->buf[o->len] = c;
    o->len++;
}

static void pad(struct out *o, char c, int n)
{
    while (n-- > 0)
        put(o, c);
}

static void emit(struct out *o, const char *s, int n, int width, int left, char padc)
{
    if (!left)
        pad(o, padc, width - n);
    for (int i = 0; i < n; i++)
        put(o, s[i]);
    if (left)
        pad(o, ' ', width - n);
}

static int utoa_buf(char *tmp, unsigned long long v, int base, int upper)
{
    const char *digits = upper ? "0123456789ABCDEF" : "0123456789abcdef";
    int n = 0;
    do {
        tmp[n++] = digits[v % base];
        v /= base;
    } while (v);
    return n;
}

int vsnprintf(char *buf, size_t cap, const char *fmt, va_list ap)
{
    struct out o = { buf, cap, 0 };
    for (const char *p = fmt; *p; p++) {
        if (*p != '%') {
            put(&o, *p);
            continue;
        }
        p++;
        int left = 0, plus = 0, space = 0, zero = 0, alt = 0;
        for (;; p++) {
            if (*p == '-') left = 1;
            else if (*p == '+') plus = 1;
            else if (*p == ' ') space = 1;
            else if (*p == '0') zero = 1;
            else if (*p == '#') alt = 1;
            else break;
        }
        int width = 0, prec = -1;
        if (*p == '*') {
            width = va_arg(ap, int);
            if (width < 0) { left = 1; width = -width; }
            p++;
        } else {
            while (isdigit(*p)) width = width * 10 + (*p++ - '0');
        }
        if (*p == '.') {
            p++;
            prec = 0;
            if (*p == '*') { prec = va_arg(ap, int); p++; }
            else while (isdigit(*p)) prec = prec * 10 + (*p++ - '0');
        }
        int lng = 0; /* 0 int, 1 long (32-bit), 2 long long / size_t */
        for (;; p++) {
            if (*p == 'l') lng++;
            else if (*p == 'z' || *p == 'j' || *p == 't') lng = 2;
            else if (*p == 'h') {}
            else break;
        }
        char tmp[72];
        char c = *p;
        switch (c) {
        case 'd': case 'i': {
            long long v = lng >= 2 ? va_arg(ap, long long) : lng == 1 ? va_arg(ap, long) : va_arg(ap, int);
            unsigned long long u = v < 0 ? -(unsigned long long)v : (unsigned long long)v;
            int n = utoa_buf(tmp, u, 10, 0);
            while (prec > n) tmp[n++] = '0';
            char sign = v < 0 ? '-' : plus ? '+' : space ? ' ' : 0;
            char rev[72];
            int m = 0;
            if (sign && zero && !left) { put(&o, sign); width--; sign = 0; }
            if (sign) rev[m++] = sign;
            while (n) rev[m++] = tmp[--n];
            emit(&o, rev, m, width, left, zero && prec < 0 ? '0' : ' ');
            break;
        }
        case 'u': case 'x': case 'X': case 'o': case 'p': {
            unsigned long long v;
            int base = c == 'o' ? 8 : (c == 'u' ? 10 : 16);
            if (c == 'p') { v = (uintptr_t)va_arg(ap, void *); alt = 1; }
            else v = lng >= 2 ? va_arg(ap, unsigned long long) : lng == 1 ? va_arg(ap, unsigned long) : va_arg(ap, unsigned int);
            int n = utoa_buf(tmp, v, base, c == 'X');
            while (prec > n) tmp[n++] = '0';
            char rev[72];
            int m = 0;
            if (alt && base == 16 && (v || c == 'p')) { rev[m++] = '0'; rev[m++] = 'x'; }
            while (n) rev[m++] = tmp[--n];
            emit(&o, rev, m, width, left, zero && prec < 0 ? '0' : ' ');
            break;
        }
        case 'c': {
            char ch = (char)va_arg(ap, int);
            emit(&o, &ch, 1, width, left, ' ');
            break;
        }
        case 's': {
            const char *s = va_arg(ap, const char *);
            if (!s) s = "(null)";
            int n = 0;
            while ((prec < 0 || n < prec) && s[n]) n++;
            emit(&o, s, n, width, left, ' ');
            break;
        }
        case 'f': case 'F': case 'g': case 'G': case 'e': case 'E': {
            /* debug output only: shortest round-trip form from js_dtoa */
            double d = va_arg(ap, double);
            JSDTOATempMem dt;
            char nb[80];
            int n = js_dtoa(nb, d, 10, 0, JS_DTOA_FORMAT_FREE, &dt);
            emit(&o, nb, n, width, left, ' ');
            break;
        }
        case '%':
            put(&o, '%');
            break;
        default:
            put(&o, '%');
            if (c) put(&o, c); else p--;
        }
    }
    if (cap)
        buf[o.len < cap ? o.len : cap - 1] = 0;
    return (int)o.len;
}

int snprintf(char *buf, size_t n, const char *fmt, ...)
{
    va_list ap;
    va_start(ap, fmt);
    int r = vsnprintf(buf, n, fmt, ap);
    va_end(ap);
    return r;
}

int vfprintf(FILE *f, const char *fmt, va_list ap)
{
    (void)f;
    char buf[512];
    int n = vsnprintf(buf, sizeof(buf), fmt, ap);
    aios_log_write(buf, n < (int)sizeof(buf) ? (size_t)n : sizeof(buf) - 1);
    return n;
}

int fprintf(FILE *f, const char *fmt, ...)
{
    va_list ap;
    va_start(ap, fmt);
    int r = vfprintf(f, fmt, ap);
    va_end(ap);
    return r;
}

int printf(const char *fmt, ...)
{
    va_list ap;
    va_start(ap, fmt);
    int r = vfprintf(stdout, fmt, ap);
    va_end(ap);
    return r;
}

int putchar(int c)
{
    char ch = (char)c;
    aios_log_write(&ch, 1);
    return c;
}

int fputc(int c, FILE *f) { (void)f; return putchar(c); }
int fputs(const char *s, FILE *f) { (void)f; aios_log_write(s, strlen(s)); return 0; }
int puts(const char *s) { aios_log_write(s, strlen(s)); aios_log_write("\n", 1); return 0; }
size_t fwrite(const void *p, size_t size, size_t n, FILE *f) { (void)f; aios_log_write(p, size * n); return n; }
int fflush(FILE *f) { (void)f; return 0; }

/* -------------------------------------------------------------- errors */

void abort(void)
{
    aios_abort_msg("abort()", 7);
}

void aios_assert_fail(const char *expr, const char *file, int line)
{
    char buf[256];
    int n = snprintf(buf, sizeof(buf), "assertion failed: %s (%s:%d)", expr, file, line);
    aios_abort_msg(buf, n < (int)sizeof(buf) ? (size_t)n : sizeof(buf) - 1);
}

/* ---------------------------------------------------------------- time */

int gettimeofday(struct timeval *tv, void *tz)
{
    (void)tz;
    long long us = aios_wall_us();
    tv->tv_sec = us / 1000000;
    tv->tv_usec = us % 1000000;
    return 0;
}

int clock_gettime(clockid_t id, struct timespec *ts)
{
    long long us = id == CLOCK_MONOTONIC ? aios_mono_us() : aios_wall_us();
    ts->tv_sec = us / 1000000;
    ts->tv_nsec = (long)(us % 1000000) * 1000;
    return 0;
}

time_t time(time_t *t)
{
    time_t s = aios_wall_us() / 1000000;
    if (t)
        *t = s;
    return s;
}

static void civil(long long days, int *y, int *m, int *d)
{
    /* days since 1970-01-01 to a Gregorian date (Howard Hinnant) */
    days += 719468;
    long long era = (days >= 0 ? days : days - 146096) / 146097;
    long long doe = days - era * 146097;
    long long yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    long long doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    long long mp = (5 * doy + 2) / 153;
    *d = (int)(doy - (153 * mp + 2) / 5 + 1);
    *m = (int)(mp < 10 ? mp + 3 : mp - 9);
    *y = (int)(yoe + era * 400 + (*m <= 2));
}

static struct tm *to_tm(long long t, long off_s, struct tm *out)
{
    t += off_s;
    long long days = t >= 0 ? t / 86400 : (t - 86399) / 86400;
    long long rem = t - days * 86400;
    int y, m, d;
    civil(days, &y, &m, &d);
    out->tm_year = y - 1900;
    out->tm_mon = m - 1;
    out->tm_mday = d;
    out->tm_hour = (int)(rem / 3600);
    out->tm_min = (int)(rem / 60 % 60);
    out->tm_sec = (int)(rem % 60);
    out->tm_wday = (int)((days % 7 + 11) % 7); /* 1970-01-01 was a Thursday */
    static const int cum[] = { 0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334 };
    int leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    out->tm_yday = cum[m - 1] + d - 1 + (leap && m > 2);
    out->tm_isdst = 0;
    out->tm_gmtoff = off_s;
    out->tm_zone = off_s ? "LOCAL" : "UTC";
    return out;
}

struct tm *gmtime_r(const time_t *t, struct tm *out) { return to_tm(*t, 0, out); }
struct tm *localtime_r(const time_t *t, struct tm *out) { return to_tm(*t, (long)aios_tz_offset_min() * 60, out); }
