/*
 * eventfd.c - eventfd emulation (sections 4.5 and 4.2.2).
 *
 * Backing primitive: a pipe. The user fd is the pipe read end.
 * The write end is kept in the state and never given to the
 * user. The fd is a real POSIX fd: poll(), select() and the
 * emulated epoll see it as readable when a token is queued.
 *
 * Plain read() and write() on the user fd must follow eventfd
 * rules, so this file interposes read() and write() with weak
 * symbols, like close() in fd_table.c. For a registered eventfd
 * the interposer runs the counter rules; for any other fd the
 * call goes to the real read()/write() found with
 * dlsym(RTLD_NEXT) and cached once with pthread_once.
 *
 * The counter in the state is authoritative. The pipe carries
 * 8-byte tokens only to make the fd pollable:
 *  - counter mode (default): write(V) adds V to the counter and
 *    queues one token. read() returns the counter, resets it to
 *    zero, and drains every queued token.
 *  - semaphore mode (EFD_SEMAPHORE): write(V) adds V to the
 *    counter and queues one token if the counter was zero.
 *    read() returns 1, decrements the counter by 1, drains the
 *    token, and re-queues one token while the counter is above
 *    zero. The fd therefore stays readable until the count is 0.
 *
 * Overflow: the counter maximum is UINT64_MAX - 1. A write that
 * would pass the maximum returns EAGAIN in non-blocking mode,
 * and blocks on a condition variable in blocking mode (section
 * 4.5.6). It never wraps. A zero write returns EINVAL, as on
 * Linux. A buffer smaller than 8 bytes gives EINVAL.
 *
 * The internal write end is always O_NONBLOCK, so a full pipe
 * (already readable) never blocks a writer while it holds the
 * state mutex. On pipe-full (EAGAIN), queue_value() treats the
 * token as delivered because the fd is already readable.
 *
 * Teardown runs from the close() interposer (fd_table.c). The
 * destroy callback broadcasts the condition variable first, so
 * a writer blocked on overflow wakes and fails with EBADF.
 * Closing an eventfd while another thread is blocked reading it
 * is undefined behaviour, as with close() itself (fd_table.h).
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "internal/fd_io.h"
#include "internal/fd_table.h"
#include "qnxcompat/eventfd.h"

#ifndef EFD_SEMAPHORE
#define EFD_SEMAPHORE 0x0001
#endif
#ifndef EFD_NONBLOCK
#define EFD_NONBLOCK 0004000
#endif
#ifndef EFD_CLOEXEC
#define EFD_CLOEXEC 02000000
#endif

#define EVENTFD_MAX (UINT64_MAX - 1u)

struct eventfd_state {
	pthread_mutex_t mutex;
	pthread_cond_t can_write;	/* signalled when counter drops */
	int write_end;			/* pipe write end (internal) */
	uint64_t counter;		/* authoritative count */
	int semaphore;			/* EFD_SEMAPHORE mode */
	int nonblock;			/* EFD_NONBLOCK mode */
	int destroyed;			/* set by teardown */
};

/* ---------- real read/write resolution ---------- */

typedef ssize_t (*rw_fn)(int, const void *, size_t);
static rw_fn real_read_fn;
static rw_fn real_write_fn;
static pthread_once_t real_rw_once = PTHREAD_ONCE_INIT;

static void resolve_real_rw(void)
{
	real_read_fn = (rw_fn)dlsym(RTLD_NEXT, "read");
	real_write_fn = (rw_fn)dlsym(RTLD_NEXT, "write");
}

static int ensure_real_rw(void)
{
	if (pthread_once(&real_rw_once, resolve_real_rw) != 0 ||
	    !real_read_fn || !real_write_fn) {
		errno = ENOSYS;
		return -1;
	}
	return 0;
}

/* ---------- pipe token helpers ---------- */

/* Queue one 8-byte token on the internal write end. Uses the real
 * write() so the interposer below is never entered. A full pipe
 * means tokens are already queued and the fd is readable, so
 * EAGAIN counts as success. Caller resolved real_write_fn. */
static int queue_value(struct eventfd_state *st, uint64_t v)
{
	ssize_t n;

	if (!real_write_fn) {
		errno = ENOSYS;
		return -1;
	}
	n = real_write_fn(st->write_end, &v, sizeof(v));
	if (n == (ssize_t)sizeof(v))
		return 0;
	if (n < 0 && errno == EAGAIN)
		return 0; /* pipe full: already readable */
	if (n >= 0)
		errno = EIO; /* short atomic write: never silent */
	return -1;
}

/* Drain queued tokens from the user fd without blocking: make the
 * fd non-blocking for the loop, use the real read(), then restore
 * the original flags. max_records < 0 drains all tokens. */
static int drain_records(int fd, int max_records)
{
	int fl;
	int was_nonblock;
	int done = 0;

	if (!real_read_fn) {
		errno = ENOSYS;
		return -1;
	}
	fl = fcntl(fd, F_GETFL, 0);
	if (fl < 0)
		return -1;
	was_nonblock = (fl & O_NONBLOCK) != 0;
	if (!was_nonblock && fcntl(fd, F_SETFL, fl | O_NONBLOCK) < 0)
		return -1;
	for (;;) {
		uint64_t v;
		ssize_t n = real_read_fn(fd, &v, sizeof(v));

		if (n != (ssize_t)sizeof(v))
			break;
		done++;
		if (max_records > 0 && done >= max_records)
			break;
	}
	if (!was_nonblock)
		(void)fcntl(fd, F_SETFL, fl);
	return done;
}

/* ---------- destroy (called by close interposer) ---------- */

static void eventfd_destroy(void *state)
{
	struct eventfd_state *st = (struct eventfd_state *)state;

	pthread_mutex_lock(&st->mutex);
	st->destroyed = 1;
	pthread_cond_broadcast(&st->can_write);
	pthread_mutex_unlock(&st->mutex);

	close(st->write_end);
	/* The user read end is closed by the real close() that
	 * follows in libqnxcompat_close_internal(). */
	pthread_cond_destroy(&st->can_write);
	pthread_mutex_destroy(&st->mutex);
	free(st);
}

/* ---------- eventfd() ---------- */

int eventfd(unsigned int initval, int flags)
{
	struct eventfd_state *st;
	int fds[2] = { -1, -1 };
	int fd;
	int saved = EINVAL;

	if (flags & ~(EFD_SEMAPHORE | EFD_NONBLOCK | EFD_CLOEXEC)) {
		errno = EINVAL;
		return -1;
	}

	st = calloc(1, sizeof(*st));
	if (!st) {
		errno = ENOMEM;
		return -1;
	}
	st->write_end = -1;
	if (pthread_mutex_init(&st->mutex, NULL) != 0) {
		free(st);
		errno = ENOMEM;
		return -1;
	}
	if (pthread_cond_init(&st->can_write, NULL) != 0) {
		pthread_mutex_destroy(&st->mutex);
		free(st);
		errno = ENOMEM;
		return -1;
	}
	st->semaphore = (flags & EFD_SEMAPHORE) != 0;
	st->nonblock = (flags & EFD_NONBLOCK) != 0;
	st->counter = (uint64_t)initval;

	if (ensure_real_rw() < 0) {
		saved = errno;
		goto fail;
	}
	/* FD_CLOEXEC only when EFD_CLOEXEC was requested: without it
	 * the returned fd must not be close-on-exec (Linux semantics). */
	if (pipe2(fds, (flags & EFD_CLOEXEC) ? O_CLOEXEC : 0) != 0) {
		saved = errno;
		goto fail;
	}
	fd = fds[0];
	st->write_end = fds[1];

	/* Internal write end is always non-blocking: a full pipe must
	 * not block a writer while it holds the state mutex. */
	{
		int fl = fcntl(st->write_end, F_GETFL, 0);

		if (fl < 0 || fcntl(st->write_end, F_SETFL,
				    fl | O_NONBLOCK) < 0) {
			saved = errno;
			goto fail;
		}
	}

	/* The internal write end is never inherited across exec(),
	 * even when the user fd has no EFD_CLOEXEC. */
	{
		int fdfl = fcntl(st->write_end, F_GETFD, 0);

		if (fdfl < 0 || fcntl(st->write_end, F_SETFD,
				      fdfl | FD_CLOEXEC) < 0) {
			saved = errno;
			goto fail;
		}
	}

	/* Queue the initial token so the fd starts readable. */
	if (initval != 0 &&
	    queue_value(st, st->semaphore ? (uint64_t)1 : (uint64_t)initval)
		< 0) {
		saved = errno;
		goto fail;
	}

	if (st->nonblock) {
		int fl = fcntl(fd, F_GETFL, 0);

		if (fl < 0 || fcntl(fd, F_SETFL, fl | O_NONBLOCK) < 0) {
			saved = errno;
			goto fail;
		}
	}
	/* EFD_CLOEXEC was applied by pipe2() above when requested. */

	if (qnxcompat_fd_table_insert(fd, QNXCOMPAT_FD_EVENTFD, st,
				      eventfd_destroy) < 0) {
		saved = errno;
		goto fail;
	}
	return fd;

fail:
	if (fds[0] >= 0)
		close(fds[0]);
	if (fds[1] >= 0)
		close(fds[1]);
	pthread_cond_destroy(&st->can_write);
	pthread_mutex_destroy(&st->mutex);
	free(st);
	errno = saved;
	return -1;
}

/* ---------- eventfd_read / eventfd_write (glibc helpers) ---------- */

int eventfd_read(int fd, eventfd_t *value)
{
	ssize_t n;

	if (!value) {
		errno = EFAULT;
		return -1;
	}
	n = read(fd, value, sizeof(*value));
	if (n < 0)
		return -1;
	if (n != (ssize_t)sizeof(*value)) {
		errno = EINVAL;
		return -1;
	}
	return 0;
}

int eventfd_write(int fd, eventfd_t value)
{
	ssize_t n = write(fd, &value, sizeof(value));

	if (n < 0)
		return -1;
	if (n != (ssize_t)sizeof(value)) {
		errno = EINVAL;
		return -1;
	}
	return 0;
}

/* ---------- eventfd read handler (called by read interposer) ---------- */

ssize_t qnxcompat_eventfd_read(void *state, int fd, void *buf, size_t count)
{
	struct eventfd_state *st = (struct eventfd_state *)state;
	uint64_t result;

	if (count < sizeof(uint64_t)) {
		errno = EINVAL;
		return -1;
	}
	if (!buf) {
		errno = EFAULT;
		return -1;
	}
	if (ensure_real_rw() < 0)
		return -1;

	pthread_mutex_lock(&st->mutex);
	while (st->counter == 0 && !st->destroyed) {
		struct pollfd pfd;

		if (st->nonblock) {
			pthread_mutex_unlock(&st->mutex);
			errno = EAGAIN;
			return -1;
		}
		/* Blocking: wait for a token on the user fd without the
		 * mutex held, so writers and close() teardown proceed. */
		pthread_mutex_unlock(&st->mutex);
		pfd.fd = fd;
		pfd.events = POLLIN;
		pfd.revents = 0;
		if (poll(&pfd, 1, -1) < 0)
			return -1; /* EINTR or other; errno from poll */
		pthread_mutex_lock(&st->mutex);
	}
	if (st->destroyed) {
		pthread_mutex_unlock(&st->mutex);
		errno = EBADF;
		return -1;
	}
	if (st->counter == 0) {
		pthread_mutex_unlock(&st->mutex);
		errno = EAGAIN;
		return -1;
	}

	if (st->semaphore) {
		st->counter -= 1;
		result = 1;
		/* Keep exactly one token while the counter is above 0. */
		(void)drain_records(fd, -1);
		if (st->counter > 0 && queue_value(st, 1) < 0) {
			int saved = errno;

			st->counter += 1;
			pthread_mutex_unlock(&st->mutex);
			errno = saved;
			return -1;
		}
	} else {
		result = st->counter;
		st->counter = 0;
		(void)drain_records(fd, -1);
	}
	pthread_cond_broadcast(&st->can_write);
	pthread_mutex_unlock(&st->mutex);

	memcpy(buf, &result, sizeof(result));
	return (ssize_t)sizeof(result);
}

/* ---------- eventfd write handler (called by write interposer) ---------- */

ssize_t qnxcompat_eventfd_write(void *state, int fd, const void *buf,
				size_t count)
{
	struct eventfd_state *st = (struct eventfd_state *)state;
	uint64_t v;
	int was_zero;

	(void)fd;
	if (count != sizeof(uint64_t)) {
		errno = EINVAL;
		return -1;
	}
	if (!buf) {
		errno = EFAULT;
		return -1;
	}
	memcpy(&v, buf, sizeof(v));
	if (v == 0 || v == UINT64_MAX) {
		errno = EINVAL;
		return -1;
	}
	if (ensure_real_rw() < 0)
		return -1;

	pthread_mutex_lock(&st->mutex);
	while (v > EVENTFD_MAX - st->counter) {
		if (st->destroyed) {
			pthread_mutex_unlock(&st->mutex);
			errno = EBADF;
			return -1;
		}
		if (st->nonblock) {
			pthread_mutex_unlock(&st->mutex);
			errno = EAGAIN;
			return -1;
		}
		pthread_cond_wait(&st->can_write, &st->mutex);
	}
	if (st->destroyed) {
		pthread_mutex_unlock(&st->mutex);
		errno = EBADF;
		return -1;
	}
	was_zero = (st->counter == 0);
	st->counter += v;
	if (st->semaphore) {
		if (was_zero && queue_value(st, 1) < 0) {
			int saved = errno;

			st->counter -= v;
			pthread_mutex_unlock(&st->mutex);
			errno = saved;
			return -1;
		}
	} else {
		if (queue_value(st, v) < 0) {
			int saved = errno;

			st->counter -= v;
			pthread_mutex_unlock(&st->mutex);
			errno = saved;
			return -1;
		}
	}
	pthread_mutex_unlock(&st->mutex);
	return (ssize_t)sizeof(v);
}

/* ---------- weak read()/write() interposers ----------
 * Dispatch on the FD-table kind: eventfd and timerfd handlers for
 * their registered descriptors, real libc calls for all others. */

__attribute__((weak)) ssize_t read(int fd, void *buf, size_t count)
{
	enum qnxcompat_fd_kind kind;
	void *state;

	if (qnxcompat_fd_table_get(fd, &kind, &state, NULL) == 0) {
		if (kind == QNXCOMPAT_FD_EVENTFD)
			return qnxcompat_eventfd_read(state, fd, buf, count);
		if (kind == QNXCOMPAT_FD_TIMERFD)
			return qnxcompat_timerfd_read(state, fd, buf, count);
	}
	if (ensure_real_rw() < 0)
		return -1;
	return real_read_fn(fd, buf, count);
}

__attribute__((weak)) ssize_t write(int fd, const void *buf, size_t count)
{
	enum qnxcompat_fd_kind kind;
	void *state;

	if (qnxcompat_fd_table_get(fd, &kind, &state, NULL) == 0) {
		if (kind == QNXCOMPAT_FD_EVENTFD)
			return qnxcompat_eventfd_write(state, fd, buf, count);
		if (kind == QNXCOMPAT_FD_TIMERFD) {
			/* Linux: write() on a timerfd fails with EINVAL. */
			errno = EINVAL;
			return -1;
		}
	}
	if (ensure_real_rw() < 0)
		return -1;
	return real_write_fn(fd, buf, count);
}
