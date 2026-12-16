/*
 * timerfd.h - timerfd declarations (Phase 4, sections 4.6 and 4.10).
 *
 * On non-QNX hosts: transparent passthrough to native
 * <sys/timerfd.h>. On QNX: Linux-identical constants/declarations.
 * STATUS: implemented in src/timerfd.c (section 4.6). QNX pulses
 * from timer_create() on a private channel wake a dedicated thread,
 * which queues readiness in a pipe; the user fd is the pipe read
 * end. read() returns the expiration count as 8 bytes. close()
 * frees the timer, channel, thread and pipe via the FD table.
 *
 * Fidelity (section 4.2.2): CLOCK_REALTIME and CLOCK_MONOTONIC
 * must work; relative and absolute time (TFD_TIMER_ABSTIME) must
 * work; read() must return the count of expirations since the
 * last read; the fd must work with select()/poll()/epoll.
 * NOT supported: TFD_TIMER_CANCEL_ON_SET. The emulation returns
 * EINVAL if an application sets it (defined below so such code
 * compiles and fails cleanly, never silently).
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
#define TFD_TIMER_CANCEL_ON_SET 8 /* defined, but emulation rejects it */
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
