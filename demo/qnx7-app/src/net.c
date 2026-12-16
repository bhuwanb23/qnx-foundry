#include "sys/slog.h"

static const char *remote_device = "/net/remotenode/dev/ser1";

static void *load_libc(void) {
    return dlopen("libc.so.5", 1);
}

void announce(void) {
    slogf(SLOG_INFO, "net up");
    syslog(1, "via syslog");
}
