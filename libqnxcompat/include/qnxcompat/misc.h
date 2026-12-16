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
 * Fill buf with buflen cryptographically random bytes.
 * Returns (ssize_t)buflen on success, -1 on error (errno set).
 * Errors: EINVAL for GRND_RANDOM or unknown flags (no silent
 * fallback), EAGAIN is never returned because /dev/urandom on QNX
 * does not block; GRND_NONBLOCK is accepted and ignored.
 * Example: char key[32]; if (getrandom(key, sizeof(key), 0) < 0) ...
 */
ssize_t getrandom(void *buf, size_t buflen, unsigned int flags);

/*
 * accept4: like accept(), then applies SOCK_NONBLOCK and/or
 * SOCK_CLOEXEC to the new socket with fcntl().
 * Returns the new fd on success, -1 on error (errno set).
 * Known difference: flag application is not atomic with accept().
 * Example: int fd = accept4(lfd, NULL, NULL, SOCK_CLOEXEC);
 */
int accept4(int sockfd, struct sockaddr *addr, socklen_t *addrlen,
	    int flags);

/* Defined in src/fd_table.c / src/misc.c as weak interposers.
 * Declared here so applications with their own wrapper can call them. */
int libqnxcompat_close_internal(int fd);
/* send()/sendmsg()/socket() weak interposers are declared by
 * <sys/socket.h>. */

#ifdef __cplusplus
}
#endif

#endif /* QNXCOMPAT_MISC_H */
