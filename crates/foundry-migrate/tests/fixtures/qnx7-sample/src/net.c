#include "sys/slog.h"

static void *load_libc(void) {
    return dlopen("libc.so.5", 1);
}

void announce(void) {
    slogf(SLOG_INFO, "net up");
}
