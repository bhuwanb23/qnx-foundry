/*
 * epoll.c - epoll emulation (sections 4.4 and 4.2.2).
 *
 * Backbone: poll(). QNX poll() is available and is the base the
 * plan prescribes. epoll_wait() builds a pollfd array from a
 * snapshot of the interest list, calls poll(), then reports.
 * Building from a snapshot is the key design choice: epoll_ctl
 * (ADD/MOD/DEL) and a second epoll_wait can run while a wait is
 * blocked in poll(). poll() takes the fd array by value, so no
 * lock is held while blocked. After poll() returns, the interest
 * list is re-read under its mutex for user data and for the
 * edge-triggered and one-shot rules.
 *
 * Data: the interest list is a dynamic array (initial capacity
 * 64, doubled when full) protected by one mutex. Each entry
 * holds fd, event mask, user data, last-seen readiness for
 * edge-triggered mode, and the one-shot disarmed flag.
 *
 * Exclusions (section 4.2.2), each an error, never silent:
 * EPOLLEXCLUSIVE and EPOLLWAKEUP return EINVAL, and monitoring
 * an epoll fd (nesting) returns EINVAL. Edge-triggered mode is best effort:
 * poll() is level-triggered, so readiness is compared as a
 * whole mask; data that arrives between poll() and the check
 * can lose one edge (section 4.4.5 known limitation).
 *
 * Validation follows the Linux man pages where applications
 * rely on it: bad epfd or bad op gives EINVAL; ADD of a fd that
 * is already registered gives EEXIST; MOD/DEL of an unknown fd
 * gives ENOENT; a closed target fd gives EBADF; NULL event on
 * ADD/MOD gives EFAULT; maxevents <= 0 gives EINVAL; NULL
 * events gives EFAULT; size < 1 gives EINVAL. epoll_wait with
 * timeout -1 blocks in poll(). timeout 0 returns at once. Other
 * negative values return EINVAL (Linux times out at once).
 *
 * Teardown runs from the close() interposer (fd_table.c): the
 * destroy callback frees the interest list under the mutex.
 * The mutex is destroyed only after the list is freed. Close
 * while a wait is blocked in poll() is undefined behaviour,
 * as with close() itself (fd_table.h).
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "internal/fd_table.h"
#include "qnxcompat/epoll.h"

#ifndef EPOLLEXCLUSIVE
#define EPOLLEXCLUSIVE 0x10000000u
#endif
#ifndef EPOLL_CLOEXEC
#define EPOLL_CLOEXEC 02000000
#endif

struct epoll_entry {
	int fd;
	uint32_t events;		/* interest mask, as registered */
	struct epoll_event data;	/* user data, as registered */
	uint32_t last_ready;		/* ET: revents mask at last report */
	int armed;			/* one-shot: 0 means disarmed */
};

struct epoll_state {
	pthread_mutex_t mutex;
	struct epoll_entry *entries;
	size_t count;
	size_t capacity;
};

/* Snapshot row: everything one wait needs from the list. */
struct epoll_snap {
	int fd;
	uint32_t events;		/* interest mask (for POLL* filters) */
	struct epoll_event data;	/* user data at snapshot time */
	int is_et;
	int is_oneshot;
	int armed;
	uint32_t last_ready;		/* ET state at snapshot time */
};

/* ---------- fd validation helpers ---------- */

/* True when fd is a registered epoll instance. */
static int fd_is_epoll(int fd)
{
	enum qnxcompat_fd_kind kind;
	void *state;

	if (qnxcompat_fd_table_get(fd, &kind, &state, NULL) != 0)
		return 0;
	return kind == QNXCOMPAT_FD_EPOLL;
}

/* State for an epoll epfd, or NULL (errno already set by get). */
static struct epoll_state *epoll_state_of(int epfd)
{
	enum qnxcompat_fd_kind kind;
	void *state;

	if (qnxcompat_fd_table_get(epfd, &kind, &state, NULL) != 0)
		return NULL;
	if (kind != QNXCOMPAT_FD_EPOLL) {
		errno = EINVAL;
		return NULL;
	}
	return (struct epoll_state *)state;
}

/* True when target fd is open (F_GETFD succeeds). */
static int fd_is_open(int fd)
{
	return fcntl(fd, F_GETFD, 0) >= 0;
}

/* ---------- event mask translation ---------- */

static int event_bits_valid(uint32_t events)
{
	/* EPOLLERR and EPOLLHUP are always reported by Linux even
	 * when not requested; accepting them here is harmless.
	 * EPOLLWAKEUP (0x20000000) is not accepted: like
	 * EPOLLEXCLUSIVE it cannot be honoured by a poll()-based
	 * emulation, so it fails with EINVAL instead of being
	 * silently ignored. */
	const uint32_t known = EPOLLIN | EPOLLOUT | EPOLLERR | EPOLLHUP |
			       EPOLLET | EPOLLONESHOT;

	return (events & ~known) == 0;
}

static short poll_events_for(uint32_t events)
{
	short pe = 0;

	if (events & EPOLLIN)
		pe |= POLLIN;
	if (events & EPOLLOUT)
		pe |= POLLOUT;
	if (events & EPOLLERR)
		pe |= POLLERR;
	if (events & EPOLLHUP)
		pe |= POLLHUP;
	return pe;
}

static uint32_t epoll_events_for(short revents)
{
	uint32_t ee = 0;

	if (revents & POLLIN)
		ee |= EPOLLIN;
	if (revents & POLLOUT)
		ee |= EPOLLOUT;
	if (revents & POLLERR)
		ee |= EPOLLERR;
	if (revents & POLLHUP)
		ee |= EPOLLHUP;
	if (revents & POLLNVAL)
		ee |= EPOLLERR;	/* Linux reports bad fd as EPOLLERR */
	return ee;
}

/* ---------- interest list helpers (mutex held by caller) ---------- */

static struct epoll_entry *entry_find(struct epoll_state *st, int fd)
{
	size_t i;

	for (i = 0; i < st->count; i++)
		if (st->entries[i].fd == fd)
			return &st->entries[i];
	return NULL;
}

static int entries_reserve(struct epoll_state *st)
{
	struct epoll_entry *grown;
	size_t newcap;

	if (st->entries != NULL && st->count < st->capacity)
		return 0;
	newcap = st->capacity ? st->capacity * 2 : 64;
	grown = realloc(st->entries, newcap * sizeof(*grown));
	if (!grown) {
		errno = ENOMEM;
		return -1;
	}
	st->entries = grown;
	st->capacity = newcap;
	return 0;
}

/* ---------- destroy (called by close interposer) ---------- */

static void epoll_destroy(void *state)
{
	struct epoll_state *st = (struct epoll_state *)state;

	pthread_mutex_lock(&st->mutex);
	free(st->entries);
	st->entries = NULL;
	st->count = 0;
	st->capacity = 0;
	pthread_mutex_unlock(&st->mutex);
	pthread_mutex_destroy(&st->mutex);
	free(st);
}

/* ---------- epoll_create1 ---------- */

int epoll_create1(int flags)
{
	struct epoll_state *st;
	int fds[2];
	int fd;

	if (flags & ~EPOLL_CLOEXEC) {
		errno = EINVAL;
		return -1;
	}
	/* FD_CLOEXEC only when requested: without EPOLL_CLOEXEC the
	 * returned fd must not be close-on-exec (Linux semantics). */
	if (pipe2(fds, (flags & EPOLL_CLOEXEC) ? O_CLOEXEC : 0) != 0)
		return -1;
	fd = fds[0];

	st = calloc(1, sizeof(*st));
	if (!st) {
		errno = ENOMEM;
		close(fds[0]);
		close(fds[1]);
		return -1;
	}
	if (pthread_mutex_init(&st->mutex, NULL) != 0) {
		errno = ENOMEM;
		close(fds[0]);
		close(fds[1]);
		free(st);
		return -1;
	}
	/* The pipe write end is never used; keep its number out of
	 * the user fd namespace by closing it at once. */
	close(fds[1]);

	if (qnxcompat_fd_table_insert(fd, QNXCOMPAT_FD_EPOLL, st,
				      epoll_destroy) < 0) {
		int saved = errno;
		pthread_mutex_destroy(&st->mutex);
		free(st);
		close(fd);
		errno = saved;
		return -1;
	}
	return fd;
}

/* ---------- epoll_ctl ---------- */

int epoll_ctl(int epfd, int op, int fd, struct epoll_event *event)
{
	struct epoll_state *st;
	struct epoll_entry *e;
	int is_add, is_mod, is_del;

	if (op != EPOLL_CTL_ADD && op != EPOLL_CTL_MOD &&
	    op != EPOLL_CTL_DEL) {
		errno = EINVAL;
		return -1;
	}
	is_add = (op == EPOLL_CTL_ADD);
	is_mod = (op == EPOLL_CTL_MOD);
	is_del = (op == EPOLL_CTL_DEL);

	st = epoll_state_of(epfd);
	if (!st)
		return -1; /* ENOENT: unknown epfd; EINVAL: not epoll */

	if (is_del) {
		/* Linux ignores event on DEL; NULL is allowed. */
		pthread_mutex_lock(&st->mutex);
		e = entry_find(st, fd);
		if (!e) {
			pthread_mutex_unlock(&st->mutex);
			errno = ENOENT;
			return -1;
		}
		/* Compact the array by moving the last entry down. */
		*e = st->entries[st->count - 1];
		st->count--;
		pthread_mutex_unlock(&st->mutex);
		return 0;
	}

	if (!event) {
		errno = EFAULT;
		return -1;
	}
	if (event->events & EPOLLEXCLUSIVE) {
		errno = EINVAL;
		return -1;
	}
	if (!event_bits_valid(event->events)) {
		errno = EINVAL;
		return -1;
	}
	if (fd_is_epoll(fd)) {
		errno = EINVAL; /* epoll fd nesting is not supported */
		return -1;
	}
	if (!fd_is_open(fd)) {
		errno = EBADF;
		return -1;
	}
	/* A pipe fd being closed by another thread is the caller's
	 * problem, as with a direct fcntl() race. */

	pthread_mutex_lock(&st->mutex);

	if (is_add) {
		if (entry_find(st, fd)) {
			pthread_mutex_unlock(&st->mutex);
			errno = EEXIST;
			return -1;
		}
		if (entries_reserve(st) < 0) {
			pthread_mutex_unlock(&st->mutex);
			return -1; /* ENOMEM */
		}
		e = &st->entries[st->count++];
		e->fd = fd;
		e->events = event->events;
		e->data = *event;
		e->last_ready = 0; /* freshly armed: first edge fires */
		e->armed = 1;
		pthread_mutex_unlock(&st->mutex);
		return 0;
	}

	/* EPOLL_CTL_MOD */
	e = entry_find(st, fd);
	if (!e) {
		pthread_mutex_unlock(&st->mutex);
		errno = ENOENT;
		return -1;
	}
	e->events = event->events;
	e->data = *event;
	e->last_ready = 0; /* re-arm: next report is a fresh edge */
	e->armed = 1;	   /* MOD re-arms a one-shot fd (4.4.6) */
	pthread_mutex_unlock(&st->mutex);
	return 0;
}

/* ---------- epoll_wait ---------- */

/* Phase 5 update for one reported entry. */
static void apply_report(struct epoll_state *st, int fd, uint32_t ready,
			 int is_et, int is_oneshot)
{
	struct epoll_entry *e;

	pthread_mutex_lock(&st->mutex);
	e = entry_find(st, fd);
	if (e) {
		if (is_et)
			e->last_ready = ready;
		if (is_oneshot)
			e->armed = 0;	/* disarm until MOD (4.4.6) */
	}
	pthread_mutex_unlock(&st->mutex);
}

int epoll_wait(int epfd, struct epoll_event *events, int maxevents,
	       int timeout)
{
	struct epoll_state *st;
	struct epoll_snap *snap;
	struct pollfd *pfds;
	size_t n, i, armed_n, reported;
	int prc;

	/* Phase 1 - argument validation. */
	st = epoll_state_of(epfd);
	if (!st)
		return -1;
	if (!events) {
		errno = EFAULT;
		return -1;
	}
	if (maxevents <= 0) {
		errno = EINVAL;
		return -1;
	}
	if (timeout < -1) {
		errno = EINVAL;
		return -1;
	}

	/* Phase 2 - snapshot the armed interest list. */
	pthread_mutex_lock(&st->mutex);
	armed_n = 0;
	for (i = 0; i < st->count; i++)
		if (st->entries[i].armed)
			armed_n++;
	if (armed_n == 0) {
		pthread_mutex_unlock(&st->mutex);
		/* Nothing monitored: Linux blocks the full timeout,
		 * then returns 0. Match with poll() on no fds. */
		prc = poll(NULL, 0, timeout);
		if (prc < 0)
			return -1;
		return 0;
	}
	snap = malloc(armed_n * sizeof(*snap));
	pfds = malloc(armed_n * sizeof(*pfds));
	if (!snap || !pfds) {
		free(snap);
		free(pfds);
		pthread_mutex_unlock(&st->mutex);
		errno = ENOMEM;
		return -1;
	}
	n = 0;
	for (i = 0; i < st->count; i++) {
		struct epoll_entry *e = &st->entries[i];

		if (!e->armed)
			continue;
		snap[n].fd = e->fd;
		snap[n].events = e->events;
		snap[n].data = e->data;
		snap[n].is_et = (e->events & EPOLLET) != 0;
		snap[n].is_oneshot = (e->events & EPOLLONESHOT) != 0;
		snap[n].armed = 1;
		snap[n].last_ready = e->last_ready;
		pfds[n].fd = e->fd;
		pfds[n].events = poll_events_for(e->events);
		pfds[n].revents = 0;
		n++;
	}
	pthread_mutex_unlock(&st->mutex);

	/* Phase 3 - poll. No lock held: ctl and other waits run. */
	prc = poll(pfds, (nfds_t)n, timeout);
	if (prc <= 0) {
		int saved = errno;
		free(snap);
		free(pfds);
		if (prc < 0) {
			errno = saved;
			return -1;
		}
		return 0; /* timeout */
	}

	/* Phase 4 - collect ready events, then Phase 5 updates. */
	reported = 0;
	for (i = 0; i < n && reported < (size_t)maxevents; i++) {
		uint32_t ready;
		struct epoll_event ev;

		if (pfds[i].revents == 0) {
			/* Observable ready -> not-ready transition
			 * (section 4.4.5): record it so the next arrival
			 * is seen as a fresh edge. Without this a drain
			 * followed by new data would look identical to
			 * "still ready" and the edge would be lost. */
			if (snap[i].is_et)
				apply_report(st, snap[i].fd, 0, 1, 0);
			continue;
		}
		ready = epoll_events_for(pfds[i].revents);

		/* Edge-triggered filter: report only a change from
		 * the last reported mask. ERR and HUP always pass,
		 * as on Linux (they are level-shaped events). */
		if (snap[i].is_et &&
		    ((ready & ~(uint32_t)(EPOLLERR | EPOLLHUP)) &
		     ~snap[i].last_ready) == 0 &&
		    (ready & (EPOLLERR | EPOLLHUP)) == 0) {
			/* No fresh edge: still record the state so
			 * a later clear-and-set is seen. The fd was
			 * not reported, so a one-shot entry must not
			 * be disarmed here (section 4.4.6). */
			apply_report(st, snap[i].fd, ready, 1, 0);
			continue;
		}

		/* EPOLLERR and EPOLLHUP are always reported, even when
		 * the caller did not set them (Linux epoll_ctl man page). */
		ev.events = ready;
		ev.data = snap[i].data;
		events[reported++] = ev;

		/* Phase 5: record ET state and disarm one-shot. */
		apply_report(st, snap[i].fd, ready, snap[i].is_et,
			     snap[i].is_oneshot);
	}

	free(snap);
	free(pfds);
	return (int)reported;
}
