/*
 * B6's movable clock for side B's window, without touching the app: loaded
 * with LD_PRELOAD into the app alone, it adds the seconds written in the file
 * named by AB_CLOCK_FILE to the wall clock (CLOCK_REALTIME, gettimeofday,
 * time). The monotonic clock, which timers use, is left alone. Side A moves
 * the page's clock the same way, through Playwright.
 *
 *   cc -shared -fPIC -O2 -o clock-shim.so clock-shim.c -ldl
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/time.h>
#include <time.h>

static int (*real_clock_gettime)(clockid_t, struct timespec *);

/* The offset in seconds, read again at most every 200 ms of monotonic time. */
static long offset(void) {
  static long cached;
  static struct timespec last;
  struct timespec now;
  if (!real_clock_gettime) real_clock_gettime = dlsym(RTLD_NEXT, "clock_gettime");
  real_clock_gettime(CLOCK_MONOTONIC, &now);
  long since = (now.tv_sec - last.tv_sec) * 1000 + (now.tv_nsec - last.tv_nsec) / 1000000;
  if (last.tv_sec != 0 && since < 200) return cached;
  last = now;
  const char *path = getenv("AB_CLOCK_FILE");
  if (!path) return cached = 0;
  FILE *file = fopen(path, "r");
  if (!file) return cached = 0;
  long seconds = 0;
  if (fscanf(file, "%ld", &seconds) != 1) seconds = 0;
  fclose(file);
  return cached = seconds;
}

int clock_gettime(clockid_t clock, struct timespec *tp) {
  if (!real_clock_gettime) real_clock_gettime = dlsym(RTLD_NEXT, "clock_gettime");
  int result = real_clock_gettime(clock, tp);
  if (result == 0 && (clock == CLOCK_REALTIME || clock == CLOCK_REALTIME_COARSE)) tp->tv_sec += offset();
  return result;
}

int gettimeofday(struct timeval *tv, void *tz) {
  struct timespec now;
  int result = clock_gettime(CLOCK_REALTIME, &now);
  if (tv) {
    tv->tv_sec = now.tv_sec;
    tv->tv_usec = now.tv_nsec / 1000;
  }
  (void)tz;
  return result;
}

time_t time(time_t *out) {
  struct timespec now;
  clock_gettime(CLOCK_REALTIME, &now);
  if (out) *out = now.tv_sec;
  return now.tv_sec;
}
