/*
 * fd_io.h - internal read()/write() handlers for emulated descriptors
 * (Phase 4, sections 4.5, 4.6, 4.10).
 *
 * The weak read() and write() interposers live in eventfd.c. They
 * look the fd up in the FD state table and dispatch by kind:
 * EVENTFD -> eventfd handlers, TIMERFD -> timerfd handler, anything
 * else -> the real libc read()/write(). Each module implements its
 * own handler with its state pointer; the interposer never calls
 * these for an fd of another kind.
 *
 * This header is private to the library. Applications never include it.
 */
#ifndef QNXCOMPAT_INTERNAL_FD_IO_H
#define QNXCOMPAT_INTERNAL_FD_IO_H

#include <stddef.h>
#include <sys/types.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Implemented in src/eventfd.c. */
ssize_t qnxcompat_eventfd_read(void *state, int fd, void *buf,
			       size_t count);
ssize_t qnxcompat_eventfd_write(void *state, int fd, const void *buf,
				size_t count);

/* Implemented in src/timerfd.c (QNX targets); stub on other hosts. */
ssize_t qnxcompat_timerfd_read(void *state, int fd, void *buf,
			       size_t count);

#ifdef __cplusplus
}
#endif

#endif /* QNXCOMPAT_INTERNAL_FD_IO_H */
