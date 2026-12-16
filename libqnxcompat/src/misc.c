/*
 * misc.c - section 4.8 one-line APIs: getrandom, accept4,
 * MSG_NOSIGNAL send()/sendmsg() interposers, socket() SOCK_*
 * flag interposer.
 *
 * pipe2(): QNX 8.0 libc already provides pipe2() natively, so no
 * wrapper is compiled here (a duplicate would clash). Applications
 * call the native pipe2() on QNX and Linux alike.
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <string.h>
#include <unistd.h>
#include <sys/socket.h>
#include <sys/types.h>

#include "qnxcompat/misc.h"

#ifndef MSG_NOSIGNAL
#define MSG_NOSIGNAL 0x4000
#endif
#ifndef SOCK_NONBLOCK
#define SOCK_NONBLOCK 0004000
#endif
#ifndef SOCK_CLOEXEC
#define SOCK_CLOEXEC 02000000
#endif

/* ---- getrandom (section 4.8.1) ---- */

static int urandom_fd = -1;
static pthread_once_t urandom_once = PTHREAD_ONCE_INIT;

static void open_urandom(void)
{
	urandom_fd = open("/dev/urandom", O_RDONLY | O_CLOEXEC);
#ifdef __linux__
	if (urandom_fd < 0)
		urandom_fd = open("/dev/urandom", O_RDONLY);
#endif
}

ssize_t getrandom(void *buf, size_t buflen, unsigned int flags)
{
	size_t done = 0;

	if (!buf && buflen > 0) {
		errno = EFAULT;
		return -1;
	}
	/* No silent fallback: GRND_RANDOM needs /dev/random semantics
	 * this emulation does not promise (plan section 4.2.2).
	 * GRND_NONBLOCK is accepted; QNX /dev/urandom never blocks,
	 * so EAGAIN for an unseeded pool is not returned. */
	if (flags & ~(unsigned int)GRND_NONBLOCK) {
		errno = EINVAL;
		return -1;
	}
	if (buflen == 0)
		return 0;

	if (pthread_once(&urandom_once, open_urandom) != 0) {
		errno = EINVAL;
		return -1;
	}
	if (urandom_fd < 0)
		return -1; /* errno left from open() */

	while (done < buflen) {
		ssize_t n = read(urandom_fd, (char *)buf + done,
				 buflen - done);
		if (n < 0) {
			if (errno == EINTR)
				continue;
			return -1;
		}
		if (n == 0) {
			errno = EIO;
			return -1;
		}
		done += (size_t)n;
	}
	return (ssize_t)done;
}

/* ---- shared fcntl helpers ---- */

static int set_nonblock(int fd)
{
	int fl = fcntl(fd, F_GETFL, 0);

	if (fl < 0)
		return -1;
	return fcntl(fd, F_SETFL, fl | O_NONBLOCK);
}

static int set_cloexec(int fd)
{
	int fl = fcntl(fd, F_GETFD, 0);

	if (fl < 0)
		return -1;
	return fcntl(fd, F_SETFD, fl | FD_CLOEXEC);
}

/* ---- accept4 (section 4.8.2) ---- */

int accept4(int sockfd, struct sockaddr *addr, socklen_t *addrlen,
	    int flags)
{
	int fd;

	if (flags & ~(SOCK_NONBLOCK | SOCK_CLOEXEC)) {
		errno = EINVAL;
		return -1;
	}
	fd = accept(sockfd, addr, addrlen);
	if (fd < 0)
		return -1;
	/* Known difference: not atomic with accept() (plan 4.8.2). */
	if ((flags & SOCK_NONBLOCK) && set_nonblock(fd) < 0)
		goto fail;
	if ((flags & SOCK_CLOEXEC) && set_cloexec(fd) < 0)
		goto fail;
	return fd;

fail:;
	int saved = errno;
	close(fd);
	errno = saved;
	return -1;
}

/* ---- send()/sendmsg() MSG_NOSIGNAL interposers (section 4.8.4) ----
 * Weak symbols, like close(). Linux passes MSG_NOSIGNAL to the
 * kernel; QNX has no such flag. We block SIGPIPE in the calling
 * thread only (pthread_sigmask), strip the flag, call the real
 * function via dlsym(RTLD_NEXT), then restore the mask. The real
 * result and errno are preserved. */
#if defined(__linux__) || defined(__QNX__)
#include <dlfcn.h>

typedef ssize_t (*send_fn)(int, const void *, size_t, int);
static send_fn real_send_fn;
static pthread_once_t real_send_once = PTHREAD_ONCE_INIT;

static void resolve_real_send(void)
{
	real_send_fn = (send_fn)dlsym(RTLD_NEXT, "send");
}

static ssize_t call_real_send(int fd, const void *buf, size_t len,
			      int flags)
{
	if (pthread_once(&real_send_once, resolve_real_send) != 0 ||
	    !real_send_fn) {
		errno = ENOSYS;
		return -1;
	}
	return real_send_fn(fd, buf, len, flags);
}

__attribute__((weak)) ssize_t send(int fd, const void *buf, size_t len,
				  int flags)
{
	sigset_t block_set, old_set;
	int saved_errno;

	if (!(flags & MSG_NOSIGNAL))
		return call_real_send(fd, buf, len, flags);

	sigemptyset(&block_set);
	sigaddset(&block_set, SIGPIPE);
	if (pthread_sigmask(SIG_BLOCK, &block_set, &old_set) != 0)
		return call_real_send(fd, buf, len, flags & ~MSG_NOSIGNAL);

	{
		ssize_t rc = call_real_send(fd, buf, len,
					    flags & ~MSG_NOSIGNAL);
		saved_errno = errno;
		pthread_sigmask(SIG_SETMASK, &old_set, NULL);
		errno = saved_errno;
		return rc;
	}
}

typedef ssize_t (*sendmsg_fn)(int, const struct msghdr *, int);
static sendmsg_fn real_sendmsg_fn;
static pthread_once_t real_sendmsg_once = PTHREAD_ONCE_INIT;

static void resolve_real_sendmsg(void)
{
	real_sendmsg_fn = (sendmsg_fn)dlsym(RTLD_NEXT, "sendmsg");
}

static ssize_t call_real_sendmsg(int fd, const struct msghdr *msg,
				 int flags)
{
	if (pthread_once(&real_sendmsg_once, resolve_real_sendmsg) != 0 ||
	    !real_sendmsg_fn) {
		errno = ENOSYS;
		return -1;
	}
	return real_sendmsg_fn(fd, msg, flags);
}

__attribute__((weak)) ssize_t sendmsg(int fd, const struct msghdr *msg,
				      int flags)
{
	sigset_t block_set, old_set;
	int saved_errno;

	if (!(flags & MSG_NOSIGNAL))
		return call_real_sendmsg(fd, msg, flags);

	sigemptyset(&block_set);
	sigaddset(&block_set, SIGPIPE);
	if (pthread_sigmask(SIG_BLOCK, &block_set, &old_set) != 0)
		return call_real_sendmsg(fd, msg, flags & ~MSG_NOSIGNAL);

	{
		ssize_t rc = call_real_sendmsg(fd, msg,
					       flags & ~MSG_NOSIGNAL);

		saved_errno = errno;
		pthread_sigmask(SIG_SETMASK, &old_set, NULL);
		errno = saved_errno;
		return rc;
	}
}

/* ---- socket() SOCK_NONBLOCK/SOCK_CLOEXEC interposer (4.8.5) ---- */

typedef int (*socket_fn)(int, int, int);
static socket_fn real_socket_fn;
static pthread_once_t real_socket_once = PTHREAD_ONCE_INIT;

static void resolve_real_socket(void)
{
	real_socket_fn = (socket_fn)dlsym(RTLD_NEXT, "socket");
}

static int call_real_socket(int domain, int type, int protocol)
{
	if (pthread_once(&real_socket_once, resolve_real_socket) != 0 ||
	    !real_socket_fn) {
		errno = ENOSYS;
		return -1;
	}
	return real_socket_fn(domain, type, protocol);
}

__attribute__((weak)) int socket(int domain, int type, int protocol)
{
	int want_nonblock = (type & SOCK_NONBLOCK) != 0;
	int want_cloexec = (type & SOCK_CLOEXEC) != 0;
	int fd = call_real_socket(domain,
				  type & ~(SOCK_NONBLOCK | SOCK_CLOEXEC),
				  protocol);

	if (fd < 0)
		return -1;
	if (want_nonblock && set_nonblock(fd) < 0)
		goto fail;
	if (want_cloexec && set_cloexec(fd) < 0)
		goto fail;
	return fd;

fail:;
	{
		int saved = errno;
		close(fd);
		errno = saved;
		return -1;
	}
}
#endif /* __linux__ || __QNX__ */
