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
#define TFD_TIMER_CANCEL_ON_SET 2 /* defined, but emulation rejects it */
#endif

/*
 * timerfd_create - create a timer that becomes readable on expiration.
 * Parameters:
 *   clockid - CLOCK_REALTIME or CLOCK_MONOTONIC.
 *   flags   - 0 or TFD_NONBLOCK, TFD_CLOEXEC.
 * Returns a new fd on success, or -1 on error (errno set: EINVAL
 * for a bad clockid or unknown flags, EMFILE/ENFILE/ENOMEM/EPERM
 * from the OS).
 * Known differences: backed by a QNX pulse thread and pipe;
 * TFD_CLOEXEC sets FD_CLOEXEC; read() returns the 8-byte count.
 * Example: int tfd = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);
 */
int timerfd_create(int clockid, int flags);

/*
 * timerfd_settime - arm, disarm or change a timerfd timer.
 * Parameters:
 *   fd        - timerfd file descriptor.
 *   flags     - 0 (relative) or TFD_TIMER_ABSTIME (absolute).
 *               TFD_TIMER_CANCEL_ON_SET is rejected with EINVAL.
 *   new_value - new it_value (0 disarms and resets the count) and
 *               it_interval (0 for one-shot).
 *   old_value - optional output of the previous setting; may be NULL.
 * Returns 0 on success, or -1 on error (errno set: EBADF, EINVAL for
 * bad flags or times, EFAULT for a NULL new_value).
 * Known difference: TFD_TIMER_CANCEL_ON_SET is not supported.
 * Example: struct itimerspec its = { .it_value = { 1, 0 } };
 *          timerfd_settime(tfd, 0, &its, NULL);
 */
int timerfd_settime(int fd, int flags, const struct itimerspec *new_value,
		    struct itimerspec *old_value);

/*
 * timerfd_gettime - read the current timer setting and time left.
 * Parameters:
 *   fd         - timerfd file descriptor.
 *   curr_value - output: it_value is the time remaining (0 if
 *                disarmed) and it_interval the reload interval.
 * Returns 0 on success, or -1 on error (errno set: EBADF for a bad
 * fd, EINVAL for a wrong-kind fd, EFAULT for a NULL curr_value).
 * Known difference: computed from the QNX timer; same fields.
 * Example: struct itimerspec cur; timerfd_gettime(tfd, &cur);
 */
int timerfd_gettime(int fd, struct itimerspec *curr_value);

#ifdef __cplusplus
}
#endif

#endif /* __QNX__ */
#endif /* QNXCOMPAT_TIMERFD_H */
