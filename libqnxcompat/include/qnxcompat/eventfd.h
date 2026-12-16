/*
 * eventfd.h - eventfd declarations (Phase 4, sections 4.5 and 4.10).
 *
 * On non-QNX hosts: transparent passthrough to native <sys/eventfd.h>.
 * On QNX: Linux-identical eventfd_t (uint64_t), constants and
 * declarations. STATUS: implemented in src/eventfd.c (section 4.5).
 * The user fd is the read end of a pipe. Weak read()/write()
 * interposers apply the counter and semaphore rules; close() frees
 * the state through the FD state table (fd_table.c).
 *
 * Fidelity (section 4.2.2): counter mode and semaphore mode
 * (EFD_SEMAPHORE) must work; EFD_NONBLOCK must work. Overflow does
 * NOT wrap: the counter maximum is UINT64_MAX - 1. A write that
 * would pass the maximum blocks in blocking mode and returns
 * EAGAIN in non-blocking mode (section 4.5.6). EFD_CLOEXEC sets
 * FD_CLOEXEC; cross-exec semantics are not emulated.
 * Self-contained: include this header alone is enough.
 */
#ifndef QNXCOMPAT_EVENTFD_H
#define QNXCOMPAT_EVENTFD_H

#ifndef __QNX__
#include <sys/eventfd.h>
#else /* __QNX__ */

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef uint64_t eventfd_t;

#ifndef EFD_NONBLOCK
#define EFD_NONBLOCK 0004000
#define EFD_CLOEXEC 02000000
#define EFD_SEMAPHORE 0x0001
#endif

/*
 * eventfd - create an event notification fd with a 64-bit counter.
 * Parameters:
 *   initval - initial counter value (0 means not readable at start).
 *   flags   - 0 or EFD_NONBLOCK, EFD_CLOEXEC, EFD_SEMAPHORE.
 * Returns a new fd on success, or -1 on error (errno set: EINVAL
 * for unknown flags, EMFILE/ENFILE/ENOMEM from the OS).
 * Known differences: the fd is the read end of a pipe; overflow
 * blocks or returns EAGAIN and does not wrap; close() frees state.
 * Example: int efd = eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC);
 */
int eventfd(unsigned int initval, int flags);

/*
 * eventfd_read - read the counter value (glibc helper).
 * Parameters:
 *   fd    - eventfd file descriptor.
 *   value - output: counter value (8 bytes).
 * Returns 0 on success, -1 on error (errno set: EAGAIN when the
 * counter is zero and EFD_NONBLOCK is set, EBADF, EINVAL for a short
 * read, EFAULT for a NULL value).
 * Known difference: implemented with read(); same rules as read().
 * Example: eventfd_t v; if (eventfd_read(efd, &v) == 0) ...
 */
int eventfd_read(int fd, eventfd_t *value);

/*
 * eventfd_write - add a value to the counter (glibc helper).
 * Parameters:
 *   fd    - eventfd file descriptor.
 *   value - value to add (must not be 0 or UINT64_MAX).
 * Returns 0 on success, -1 on error (errno set: EAGAIN on overflow
 * in non-blocking mode, EINVAL for 0 or UINT64_MAX, EBADF).
 * Known difference: blocks on overflow in blocking mode; never wraps.
 * Example: if (eventfd_write(efd, 1) == 0) ...
 */
int eventfd_write(int fd, eventfd_t value);

#ifdef __cplusplus
}
#endif

#endif /* __QNX__ */
#endif /* QNXCOMPAT_EVENTFD_H */
