/*
 * timerfd.c - timerfd emulation (sections 4.6 and 4.2.2).
 *
 * QNX-native backing (section 4.6.3):
 *  - timer_create() with a SIGEV_PULSE event delivers expirations as
 *    pulses on a private channel (ChannelCreate + ConnectAttach)
 *  - one dedicated thread blocks in MsgReceivePulse() on that channel,
 *    increments the expiration counter, and queues one 8-byte token
 *    in a pipe so the user fd becomes readable
 *  - the user fd is the read end of that pipe; the write end is
 *    internal and never given to the user
 *  - a shutdown pulse wakes the pulse thread during close() teardown
 *
 * read() on the user fd returns the number of expirations since the
 * last read as 8 bytes. The weak read() interposer in eventfd.c
 * dispatches TIMERFD fds to qnxcompat_timerfd_read() below. The
 * expiration counter in the state is authoritative; the pipe token
 * only makes the fd pollable by poll(), select() and emulated epoll.
 *
 * Clocks (section 4.6.6): CLOCK_REALTIME and CLOCK_MONOTONIC only;
 * other clock ids give EINVAL. TFD_TIMER_ABSTIME passes through as
 * TIMER_ABSTIME; an absolute time in the past fires at once. A
 * disarmed timer (it_value zero) resets the expiration count and
 * drains the pipe token (section 4.6.5). Stale timer pulses that
 * were queued before a disarm are ignored while the timer is not
 * armed.
 *
 * Exclusions (section 4.2.2): TFD_TIMER_CANCEL_ON_SET returns EINVAL.
 * write() on a timerfd gives EINVAL (the write interposer does this).
 *
 * Teardown (section 4.6.8) runs from the close() interposer through
 * the FD table: mark shutting down, send the shutdown pulse, join
 * the pulse thread, timer_delete, ConnectDetach, ChannelDestroy,
 * close the internal write end, free state. The user read end is
 * closed by the real close() that follows in
 * libqnxcompat_close_internal().
 *
 * Non-QNX hosts: this file compiles as a stub because the emulation
 * uses QNX-native pulse APIs. Linux uses its own native timerfd.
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
#include <time.h>
#include <unistd.h>

#include "internal/fd_io.h"
#include "internal/fd_table.h"
#include "qnxcompat/timerfd.h"

#ifdef __QNX__

#include <signal.h>
#include <sys/neutrino.h>

#ifndef TFD_TIMER_ABSTIME
#define TFD_TIMER_ABSTIME 1
#endif
#ifndef TFD_TIMER_CANCEL_ON_SET
#define TFD_TIMER_CANCEL_ON_SET 2
#endif
#ifndef TFD_NONBLOCK
#define TFD_NONBLOCK 0004000
#endif
#ifndef TFD_CLOEXEC
#define TFD_CLOEXEC 02000000
#endif

#define TIMERFD_PULSE_TIMER (_PULSE_CODE_MINAVAIL)
#define TIMERFD_PULSE_SHUTDOWN (_PULSE_CODE_MINAVAIL + 1)
#define TIMERFD_NSEC_MAX 1000000000L

struct timerfd_state {
	pthread_mutex_t mutex;
	int write_end;			/* pipe write end (internal) */
	int channel_id;			/* ChannelCreate result */
	int coid;			/* ConnectAttach result */
	timer_t timerid;		/* QNX timer */
	int timer_created;
	int nonblock;			/* TFD_NONBLOCK */
	int destroyed;			/* set by teardown */
	int armed;			/* timer has a non-zero it_value */
	uint64_t expirations;		/* count since last read */
	int token_queued;		/* readiness token is in the pipe */
	pthread_t thread;
	int thread_started;
};

/* ---------- real pipe read/write (bypass our interposer) ---------- */

typedef ssize_t (*io_fn)(int, const void *, size_t);
static io_fn tf_real_read;
static io_fn tf_real_write;
static pthread_once_t tf_io_once = PTHREAD_ONCE_INIT;

static void resolve_real_io(void)
{
	tf_real_read = (io_fn)dlsym(RTLD_NEXT, "read");
	tf_real_write = (io_fn)dlsym(RTLD_NEXT, "write");
}

static int ensure_real_io(void)
{
	if (pthread_once(&tf_io_once, resolve_real_io) != 0 ||
	    !tf_real_read || !tf_real_write) {
		errno = ENOSYS;
		return -1;
	}
	return 0;
}

/* Queue one 8-byte token on the internal write end (non-blocking).
 * A full pipe is already readable, so EAGAIN counts as queued. */
static void queue_token(struct timerfd_state *st)
{
	uint64_t token = 1;
	ssize_t n;

	n = tf_real_write(st->write_end, &token, sizeof(token));
	if (n == (ssize_t)sizeof(token) || (n < 0 && errno == EAGAIN))
		st->token_queued = 1;
}

/* Drain queued tokens from the user fd without blocking. Uses the
 * real read() with a temporary O_NONBLOCK. Caller holds st->mutex. */
static void drain_tokens(struct timerfd_state *st, int fd)
{
	int fl = fcntl(fd, F_GETFL, 0);
	int was_nonblock;

	if (fl < 0) {
		st->token_queued = 0;
		return;
	}
	was_nonblock = (fl & O_NONBLOCK) != 0;
	if (!was_nonblock && fcntl(fd, F_SETFL, fl | O_NONBLOCK) < 0) {
		st->token_queued = 0;
		return;
	}
	for (;;) {
		uint64_t v;
		ssize_t n = tf_real_read(fd, &v, sizeof(v));

		if (n != (ssize_t)sizeof(v))
			break;
	}
	if (!was_nonblock)
		(void)fcntl(fd, F_SETFL, fl);
	st->token_queued = 0;
}

/* ---------- pulse thread (section 4.6.4) ---------- */

static void *timerfd_thread(void *arg)
{
	struct timerfd_state *st = (struct timerfd_state *)arg;
	struct _pulse pulse;

	for (;;) {
		if (MsgReceivePulse(st->channel_id, &pulse, sizeof(pulse),
				    NULL) < 0) {
			if (errno == EINTR)
				continue;
			break;
		}
		if (pulse.code == TIMERFD_PULSE_SHUTDOWN)
			break;
		if (pulse.code != TIMERFD_PULSE_TIMER)
			continue;
		pthread_mutex_lock(&st->mutex);
		if (!st->destroyed && st->armed) {
			st->expirations++;
			if (!st->token_queued)
				queue_token(st);
		}
		pthread_mutex_unlock(&st->mutex);
	}
	return NULL;
}

/* ---------- teardown (called by close interposer) ---------- */

static void timerfd_destroy(void *state)
{
	struct timerfd_state *st = (struct timerfd_state *)state;

	pthread_mutex_lock(&st->mutex);
	st->destroyed = 1;
	pthread_mutex_unlock(&st->mutex);

	/* Wake the pulse thread from MsgReceivePulse(). */
	if (st->coid >= 0)
		(void)MsgSendPulse(st->coid, SIGEV_PULSE_PRIO_INHERIT,
				   TIMERFD_PULSE_SHUTDOWN, 0);
	if (st->thread_started)
		pthread_join(st->thread, NULL);
	if (st->timer_created)
		timer_delete(st->timerid);
	if (st->coid >= 0)
		ConnectDetach(st->coid);
	if (st->channel_id >= 0)
		ChannelDestroy(st->channel_id);
	if (st->write_end >= 0)
		close(st->write_end);
	/* The user read end is closed by the real close() in
	 * libqnxcompat_close_internal() after this callback. */
	pthread_mutex_destroy(&st->mutex);
	free(st);
}

/* ---------- timerfd_create ---------- */

int timerfd_create(int clockid, int flags)
{
	struct timerfd_state *st;
	int fds[2] = { -1, -1 };
	struct sigevent ev;
	int saved = EINVAL;
	int fd;

	if (clockid != CLOCK_REALTIME && clockid != CLOCK_MONOTONIC) {
		errno = EINVAL;
		return -1;
	}
	if (flags & ~(TFD_NONBLOCK | TFD_CLOEXEC)) {
		errno = EINVAL;
		return -1;
	}

	st = calloc(1, sizeof(*st));
	if (!st) {
		errno = ENOMEM;
		return -1;
	}
	st->write_end = -1;
	st->channel_id = -1;
	st->coid = -1;
	st->nonblock = (flags & TFD_NONBLOCK) != 0;

	if (pthread_mutex_init(&st->mutex, NULL) != 0) {
		free(st);
		errno = ENOMEM;
		return -1;
	}
	if (ensure_real_io() < 0) {
		saved = errno;
		goto fail;
	}
	/* FD_CLOEXEC only when TFD_CLOEXEC was requested: without it
	 * the returned fd must not be close-on-exec (Linux semantics). */
	if (pipe2(fds, (flags & TFD_CLOEXEC) ? O_CLOEXEC : 0) != 0) {
		saved = errno;
		goto fail;
	}
	fd = fds[0];
	st->write_end = fds[1];

	/* Internal write end is always non-blocking. */
	{
		int fl = fcntl(st->write_end, F_GETFL, 0);

		if (fl < 0 || fcntl(st->write_end, F_SETFL,
				    fl | O_NONBLOCK) < 0) {
			saved = errno;
			goto fail;
		}
	}

	/* The internal write end is never inherited across exec(),
	 * even when the user fd has no TFD_CLOEXEC. */
	{
		int fdfl = fcntl(st->write_end, F_GETFD, 0);

		if (fdfl < 0 || fcntl(st->write_end, F_SETFD,
				      fdfl | FD_CLOEXEC) < 0) {
			saved = errno;
			goto fail;
		}
	}

	st->channel_id = ChannelCreate(0);
	if (st->channel_id < 0) {
		saved = errno;
		goto fail;
	}
	st->coid = ConnectAttach(0, 0, st->channel_id, _NTO_SIDE_CHANNEL, 0);
	if (st->coid < 0) {
		saved = errno;
		goto fail;
	}

	SIGEV_PULSE_INIT(&ev, st->coid, SIGEV_PULSE_PRIO_INHERIT,
			 TIMERFD_PULSE_TIMER, 0);
	if (timer_create((clockid_t)clockid, &ev, &st->timerid) != 0) {
		saved = errno;
		goto fail;
	}
	st->timer_created = 1;

	if (pthread_create(&st->thread, NULL, timerfd_thread, st) != 0) {
		saved = (errno != 0) ? errno : ENOMEM;
		goto fail;
	}
	st->thread_started = 1;

	if (st->nonblock) {
		int fl = fcntl(fd, F_GETFL, 0);

		if (fl < 0 || fcntl(fd, F_SETFL, fl | O_NONBLOCK) < 0) {
			saved = errno;
			goto fail;
		}
	}
	/* TFD_CLOEXEC came from pipe2() when requested. */

	if (qnxcompat_fd_table_insert(fd, QNXCOMPAT_FD_TIMERFD, st,
				      timerfd_destroy) < 0) {
		saved = errno;
		goto fail;
	}
	return fd;

fail:
	if (st->thread_started) {
		/* The pulse thread reads destroyed under the mutex. */
		pthread_mutex_lock(&st->mutex);
		st->destroyed = 1;
		pthread_mutex_unlock(&st->mutex);
		if (st->coid >= 0)
			(void)MsgSendPulse(st->coid, SIGEV_PULSE_PRIO_INHERIT,
					   TIMERFD_PULSE_SHUTDOWN, 0);
		pthread_join(st->thread, NULL);
	}
	if (st->timer_created)
		timer_delete(st->timerid);
	if (st->coid >= 0)
		ConnectDetach(st->coid);
	if (st->channel_id >= 0)
		ChannelDestroy(st->channel_id);
	if (fds[0] >= 0)
		close(fds[0]);
	if (fds[1] >= 0)
		close(fds[1]);
	pthread_mutex_destroy(&st->mutex);
	free(st);
	errno = saved;
	return -1;
}

/* ---------- timerfd_settime ---------- */

int timerfd_settime(int fd, int flags, const struct itimerspec *new_value,
		    struct itimerspec *old_value)
{
	enum qnxcompat_fd_kind kind;
	void *state;
	struct timerfd_state *st;
	int qnx_flags;
	int disarmed;
	int rc;

	if (!new_value) {
		errno = EFAULT;
		return -1;
	}
	if (qnxcompat_fd_table_get(fd, &kind, &state, NULL) != 0) {
		errno = EBADF;
		return -1;
	}
	if (kind != QNXCOMPAT_FD_TIMERFD) {
		errno = EINVAL;
		return -1;
	}
	st = (struct timerfd_state *)state;

	if (flags & ~TFD_TIMER_ABSTIME) {
		errno = EINVAL; /* includes TFD_TIMER_CANCEL_ON_SET */
		return -1;
	}
	if (new_value->it_value.tv_sec < 0 ||
	    new_value->it_value.tv_nsec < 0 ||
	    new_value->it_value.tv_nsec >= TIMERFD_NSEC_MAX ||
	    new_value->it_interval.tv_sec < 0 ||
	    new_value->it_interval.tv_nsec < 0 ||
	    new_value->it_interval.tv_nsec >= TIMERFD_NSEC_MAX) {
		errno = EINVAL;
		return -1;
	}
	qnx_flags = (flags & TFD_TIMER_ABSTIME) ? TIMER_ABSTIME : 0;
	disarmed = (new_value->it_value.tv_sec == 0 &&
		    new_value->it_value.tv_nsec == 0);

	pthread_mutex_lock(&st->mutex);
	rc = timer_settime(st->timerid, qnx_flags, new_value, old_value);
	if (rc != 0) {
		int saved = errno;

		pthread_mutex_unlock(&st->mutex);
		errno = saved;
		return -1;
	}
	st->armed = !disarmed;
	if (disarmed) {
		/* Section 4.6.5: disarm drops pending expirations and
		 * the readiness token; stale queued pulses are ignored
		 * because armed is now 0. */
		st->expirations = 0;
		drain_tokens(st, fd);
	}
	pthread_mutex_unlock(&st->mutex);
	return 0;
}

/* ---------- timerfd_gettime ---------- */

int timerfd_gettime(int fd, struct itimerspec *curr_value)
{
	enum qnxcompat_fd_kind kind;
	void *state;
	struct timerfd_state *st;
	int rc;

	if (!curr_value) {
		errno = EFAULT;
		return -1;
	}
	if (qnxcompat_fd_table_get(fd, &kind, &state, NULL) != 0) {
		errno = EBADF;
		return -1;
	}
	if (kind != QNXCOMPAT_FD_TIMERFD) {
		errno = EINVAL;
		return -1;
	}
	st = (struct timerfd_state *)state;

	pthread_mutex_lock(&st->mutex);
	rc = timer_gettime(st->timerid, curr_value);
	if (rc != 0) {
		int saved = errno;

		pthread_mutex_unlock(&st->mutex);
		errno = saved;
		return -1;
	}
	pthread_mutex_unlock(&st->mutex);
	return 0;
}

/* ---------- read handler (called by read interposer) ---------- */

ssize_t qnxcompat_timerfd_read(void *state, int fd, void *buf, size_t count)
{
	struct timerfd_state *st = (struct timerfd_state *)state;
	uint64_t result;

	if (count < sizeof(uint64_t)) {
		errno = EINVAL;
		return -1;
	}
	if (!buf) {
		errno = EFAULT;
		return -1;
	}
	if (ensure_real_io() < 0)
		return -1;

	pthread_mutex_lock(&st->mutex);
	while (st->expirations == 0 && !st->destroyed) {
		struct pollfd pfd;

		if (st->nonblock) {
			pthread_mutex_unlock(&st->mutex);
			errno = EAGAIN;
			return -1;
		}
		/* Blocking: wait for the token on the user fd with the
		 * mutex released, so the pulse thread can deliver. */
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
	if (st->expirations == 0) {
		pthread_mutex_unlock(&st->mutex);
		errno = EAGAIN;
		return -1;
	}
	result = st->expirations;
	st->expirations = 0;
	drain_tokens(st, fd);
	pthread_mutex_unlock(&st->mutex);

	memcpy(buf, &result, sizeof(result));
	return (ssize_t)sizeof(result);
}

#else /* !__QNX__ */

/*
 * Non-QNX host: QNX pulse APIs do not exist here, so there is no
 * emulation. Linux uses its native <sys/timerfd.h>. The stub keeps
 * the shared interposer in eventfd.c linkable on host checks.
 */
ssize_t qnxcompat_timerfd_read(void *state, int fd, void *buf, size_t count)
{
	(void)state;
	(void)fd;
	(void)buf;
	(void)count;
	errno = ENOSYS;
	return -1;
}

#endif /* __QNX__ */
