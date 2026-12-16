/*
 * misc.h - one-line Linux convenience APIs (Phase 4, section 4.8).
 *
 * getrandom()  - crypto random bytes from /dev/urandom (cached fd).
 * accept4()    - accept() plus SOCK_NONBLOCK / SOCK_CLOEXEC flags.
 *                Known difference: the fcntl() calls are not atomic.
 * pipe2()      - QNX 8.0 libc already provides pipe2(), so this header
 *                declares nothing for it on QNX; use the native call.
 *                On other hosts the native pipe2() is used too.
 * send()/sendmsg() with MSG_NOSIGNAL - weak interposers block SIGPIPE
 *                in the calling thread (pthread_sigmask) for the call.
 * socket() with SOCK_NONBLOCK / SOCK_CLOEXEC type flags - weak
 *                interposer strips the flags, creates the socket,
 *                then applies O_NONBLOCK / FD_CLOEXEC with fcntl().
 *
 * Self-contained: include this header alone is enough.
 */
#ifndef QNXCOMPAT_MISC_H
#define QNXCOMPAT_MISC_H

#include <stddef.h>
#include <sys/socket.h>
#include <sys/types.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Linux-compatible flag values (same numbers as Linux). */
#ifndef GRND_NONBLOCK
#define GRND_NONBLOCK 0x0001u
#endif
#ifndef GRND_RANDOM
#define GRND_RANDOM 0x0002u
#endif
#ifndef MSG_NOSIGNAL
#define MSG_NOSIGNAL 0x4000
#endif
#ifndef SOCK_NONBLOCK
#define SOCK_NONBLOCK 0004000
#endif
#ifndef SOCK_CLOEXEC
#define SOCK_CLOEXEC 02000000
#endif

/*
 * getrandom - fill a buffer with cryptographically random bytes.
 * Parameters:
 *   buf    - output buffer (must be non-NULL when buflen > 0).
 *   buflen - number of bytes to fill (0 returns 0 at once).
 *   flags  - 0 or GRND_NONBLOCK; GRND_RANDOM and unknown bits are
 *            rejected with EINVAL (no silent fallback).
 * Returns (ssize_t)buflen on success, or -1 on error (errno set:
 * EFAULT for a NULL buffer, EINVAL for GRND_RANDOM/unknown flags,
 * EIO for an unexpected short read, or OS errors from open/read).
 * Known differences: reads /dev/urandom (QNX never blocks on it, so
 * EAGAIN is never returned; GRND_NONBLOCK is accepted and ignored).
 * Example: char key[32]; if (getrandom(key, sizeof(key), 0) < 0) ...
 */
ssize_t getrandom(void *buf, size_t buflen, unsigned int flags);

/*
 * accept4 - accept a connection and set fd flags on the new socket.
 * Parameters:
 *   sockfd  - listening socket.
 *   addr    - optional peer address output (same as accept()).
 *   addrlen - optional size of addr (same as accept()).
 *   flags   - 0 or SOCK_NONBLOCK, SOCK_CLOEXEC; other bits give
 *             EINVAL.
 * Returns a new socket fd on success, or -1 on error (errno set:
 * EINVAL for unknown flags, or errors from accept()/fcntl(); on
 * fcntl() failure the new fd is closed and the error kept).
 * Known difference: flag application is not atomic with accept().
 * Example: int fd = accept4(lfd, NULL, NULL, SOCK_CLOEXEC);
 */
int accept4(int sockfd, struct sockaddr *addr, socklen_t *addrlen,
	    int flags);

/*
 * libqnxcompat_close_internal - close an fd and free library state.
 * Parameters:
 *   fd - file descriptor to close.
 * Returns 0 on success, or -1 on error (errno set: EBADF for a bad
 * fd, or the error from the real close()).
 * Known difference: none. Applications that define their own close()
 * wrapper must call this to release epoll/eventfd/timerfd state.
 * Example: int rc = libqnxcompat_close_internal(fd);
 */
int libqnxcompat_close_internal(int fd);
/* send()/sendmsg()/socket() weak interposers are declared by
 * <sys/socket.h>. */

#ifdef __cplusplus
}
#endif

#endif /* QNXCOMPAT_MISC_H */
