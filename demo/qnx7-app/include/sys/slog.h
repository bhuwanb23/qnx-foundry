#ifndef LEGACY_SLOG_H
#define LEGACY_SLOG_H

/* Legacy slogger1 severity alias kept for 7.x call sites. */
static inline int legacy_severity(void) {
    return SLOG_DEBUG;
}

#endif
