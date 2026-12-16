/*
 * api.h - shim-mode umbrella header (Phase 4, section 4.13).
 *
 * Shim mode adds one include line to each file that uses an
 * emulated Linux API:
 *
 *     #include <qnxcompat/api.h>
 *
 * This header is an alias for <qnxcompat/qnxcompat.h> and includes
 * every emulated API (epoll, eventfd, timerfd, memfd_create,
 * getrandom, accept4, MSG_NOSIGNAL, socket flags and CPU affinity).
 * On Linux hosts the module headers pass through to the native
 * Linux headers, so the same include compiles on both platforms.
 * For fine-grained control include a module header directly:
 * <qnxcompat/epoll.h>, <qnxcompat/eventfd.h>, <qnxcompat/timerfd.h>,
 * <qnxcompat/memfd.h>, <qnxcompat/misc.h> or <qnxcompat/sched.h>.
 * Self-contained: include this header alone is enough.
 */
#ifndef QNXCOMPAT_API_H
#define QNXCOMPAT_API_H

#include <unistd.h> /* native pipe2() on QNX 8.0, read/write/close */
#include <qnxcompat/qnxcompat.h>

#endif /* QNXCOMPAT_API_H */
