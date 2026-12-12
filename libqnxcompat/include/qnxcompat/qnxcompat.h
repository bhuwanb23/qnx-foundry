/*
 * qnxcompat.h - Linux API compatibility helpers for QNX 8.0.
 *
 * Phase 0 skeleton: declarations only, no implementations yet.
 * Scope note: QNX already ships epoll (-lepoll) and eventfd (-leventfd),
 * so this library covers missing pieces only. Planned helpers (Phase 4),
 * each with a QNX test before it is claimed done:
 *   timerfd-style timers, signalfd-style signal delivery,
 *   memfd-style anonymous shared memory, getrandom.
 */
#ifndef QNXCOMPAT_H
#define QNXCOMPAT_H

#ifdef __cplusplus
extern "C" {
#endif

/* Library version string, defined in src/qnxcompat.c. */
extern const char *qnxcompat_version(void);

#ifdef __cplusplus
}
#endif

#endif /* QNXCOMPAT_H */
