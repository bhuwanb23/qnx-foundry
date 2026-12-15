/*
 * timerfd.h - timerfd declarations (Phase 4, sections 4.6 and 4.10).
 *
 * On non-QNX hosts: transparent passthrough to native
 * <sys/timerfd.h>. On QNX: Linux-identical constants/declarations.
 * STATUS: declarations only in this step. The pulse-thread design
 * (timer_create + ChannelCreate + pipe read end as the user fd)
 * lands in the timerfd sub-phase. Link fails until then.
 * Self-contained: include this header alone is enough.
 */
#ifndef QNXCOMPAT_TIMERFD_H
#define QNXCOMPAT_TIMERFD_H

#ifndef __QNX__
#include <sys/timerfd.h>
#else /* __QNX__ */

#include <time.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifndef TFD_NONBLOCK
#define TFD_NONBLOCK 0004000
#define TFD_CLOEXEC 02000000
#define TFD_TIMER_ABSTIME 1
#endif

int timerfd_create(int clockid, int flags);
int timerfd_settime(int fd, int flags, const struct itimerspec *new_value,
		    struct itimerspec *old_value);
int timerfd_gettime(int fd, struct itimerspec *curr_value);

#ifdef __cplusplus
}
#endif

#endif /* __QNX__ */
#endif /* QNXCOMPAT_TIMERFD_H */
