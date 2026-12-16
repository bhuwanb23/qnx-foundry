/*
 * test_epoll.c - TAP tests for epoll emulation (section 4.4).
 * Build with qcc; run on QNX/QEMU. Exit code is the verdict.
 *
 * Covers: create/close, ADD wrong-state errors, level-triggered
 * read/write, readiness cleared by reading, pipe EOF (HUP when
 * HUP requested), MOD re-arm of a one-shot fd, DEL then timeout,
 * edge-triggered (no second report, new data reports again),
 * validation errors (EINVAL/EEXIST/ENOENT/EBADF/EFAULT), and two
 * threads waiting on the same epfd at once.
 *
 * Note: the QNX 8.0 fact checked during the base step is that
 * epoll ships only as a separate port library (-lepoll), not in
 * libc. This test links libqnxcompat, so it exercises our
 * emulation regardless of that port library.
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#include "qnxcompat/qnxcompat.h"

static int tests_run;
static int tests_failed;

static void check(int cond, const char *msg)
{
	tests_run++;
	if (!cond)
		tests_failed++;
	printf("%s %d - %s\n", cond ? "ok" : "not ok", tests_run, msg);
}

static int find_ev(struct epoll_event *evs, int n, int fd)
{
	int i;

	for (i = 0; i < n; i++)
		if (evs[i].data.fd == fd)
			return i;
	return -1;
}

struct wait_arg {
	int epfd;
	int result;
	int err;
};

static void *wait_worker(void *arg)
{
	struct wait_arg *w = (struct wait_arg *)arg;
	struct epoll_event ev[4];
	int n;

	errno = 0;
	n = epoll_wait(w->epfd, ev, 4, 2000);
	w->result = n;
	w->err = errno;
	return NULL;
}

int main(void)
{
	int epfd, pfd[2], wfd[2];
	struct epoll_event ev, evs[8];
	struct epoll_event bad;
	int n, idx;

	printf("TAP version 13\n");

	check(EPOLLIN == 0x001 && EPOLLOUT == 0x004 &&
	      EPOLLET == 0x80000000u && EPOLLONESHOT == 0x40000000u,
	      "epoll constants match Linux values");
	check(offsetof(struct epoll_event, events) == 0 &&
	      offsetof(struct epoll_event, data) ==
#ifdef __x86_64__
	      4
#else
	      8
#endif
	      && sizeof(struct epoll_event) ==
#ifdef __x86_64__
	      12
#else
	      16
#endif
	      , "epoll_event layout matches Linux ABI");

	/* --- create, bad flags, close --- */
	errno = 0;
	check(epoll_create1(0x1) == -1 && errno == EINVAL,
	      "epoll_create1 bad flag gives EINVAL");
	epfd = epoll_create1(EPOLL_CLOEXEC);
	check(epfd >= 0, "epoll_create1 succeeds");
	if (epfd < 0) {
		printf("1..1\n# fatal: no epfd\n");
		return 1;
	}
	{
		int fl = fcntl(epfd, F_GETFD, 0);
		check(fl >= 0 && (fl & FD_CLOEXEC) != 0,
		      "EPOLL_CLOEXEC sets FD_CLOEXEC");
	}

	/* --- validation errors --- */
	errno = 0;
	check(epoll_ctl(epfd, 99, 0, &ev) == -1 && errno == EINVAL,
	      "epoll_ctl bad op gives EINVAL");
	n = epoll_wait(epfd, NULL, 4, 0);
	check(n == -1 && errno == EFAULT, "epoll_wait NULL events gives EFAULT");
	n = epoll_wait(epfd, evs, 0, 0);
	check(n == -1 && errno == EINVAL, "epoll_wait maxevents 0 gives EINVAL");
	n = epoll_wait(epfd, evs, 4, -2);
	check(n == -1 && errno == EINVAL, "epoll_wait timeout -2 gives EINVAL");
	n = epoll_wait(epfd, evs, 4, 0);
	check(n == 0, "epoll_wait on empty set times out cleanly");

	check(pipe(pfd) == 0 && pipe(wfd) == 0, "pipes for epoll tests");
	memset(&ev, 0, sizeof(ev));
	ev.events = EPOLLIN;
	ev.data.fd = pfd[0];
	check(epoll_ctl(epfd, EPOLL_CTL_ADD, pfd[0], &ev) == 0,
	      "ADD pipe read end");

	errno = 0;
	check(epoll_ctl(epfd, EPOLL_CTL_ADD, pfd[0], &ev) == -1 &&
	      errno == EEXIST, "second ADD gives EEXIST");

	memset(&bad, 0, sizeof(bad));
	bad.events = EPOLLIN | EPOLLEXCLUSIVE;
	bad.data.fd = wfd[0];
	errno = 0;
	check(epoll_ctl(epfd, EPOLL_CTL_ADD, wfd[0], &bad) == -1 &&
	      errno == EINVAL, "EPOLLEXCLUSIVE gives EINVAL");

	errno = 0;
	check(epoll_ctl(epfd, EPOLL_CTL_MOD, wfd[0], &ev) == -1 &&
	      errno == ENOENT, "MOD of unknown fd gives ENOENT");
	errno = 0;
	check(epoll_ctl(epfd, EPOLL_CTL_DEL, wfd[0], NULL) == -1 &&
	      errno == ENOENT, "DEL of unknown fd gives ENOENT");
	errno = 0;
	check(epoll_ctl(epfd, EPOLL_CTL_ADD, pfd[0], NULL) == -1 &&
	      errno == EFAULT, "ADD with NULL event gives EFAULT");

	close(wfd[0]);
	memset(&ev, 0, sizeof(ev));
	ev.events = EPOLLIN;
	ev.data.fd = wfd[0];
	errno = 0;
	check(epoll_ctl(epfd, EPOLL_CTL_ADD, wfd[0], &ev) == -1 &&
	      errno == EBADF, "ADD of closed fd gives EBADF");

	/* Nesting: monitoring an epoll fd is rejected. */
	memset(&ev, 0, sizeof(ev));
	ev.events = EPOLLIN;
	ev.data.fd = epfd;
	errno = 0;
	check(epoll_ctl(epfd, EPOLL_CTL_ADD, epfd, &ev) == -1 &&
	      errno == EINVAL, "epoll fd nesting gives EINVAL");

	/* --- level-triggered read --- */
	check(write(pfd[1], "hello", 5) == 5, "write to pipe");
	n = epoll_wait(epfd, evs, 8, 1000);
	idx = find_ev(evs, n, pfd[0]);
	check(n >= 1 && idx >= 0 && (evs[idx].events & EPOLLIN) != 0,
	      "level-triggered: data ready reports EPOLLIN");

	/* readiness persists until drained */
	n = epoll_wait(epfd, evs, 8, 0);
	idx = find_ev(evs, n, pfd[0]);
	check(idx >= 0, "level-triggered: still ready before read");

	{
		char buf[16];
		check(read(pfd[0], buf, sizeof(buf)) == 5, "drain pipe");
	}
	n = epoll_wait(epfd, evs, 8, 0);
	check(n == 0, "level-triggered: quiet after drain");

	/* --- write readiness --- */
	memset(&ev, 0, sizeof(ev));
	ev.events = EPOLLOUT;
	ev.data.fd = wfd[1];
	check(epoll_ctl(epfd, EPOLL_CTL_ADD, wfd[1], &ev) == 0,
	      "ADD pipe write end for EPOLLOUT");
	n = epoll_wait(epfd, evs, 8, 1000);
	idx = find_ev(evs, n, wfd[1]);
	check(idx >= 0 && (evs[idx].events & EPOLLOUT) != 0,
	      "EPOLLOUT reported when space is free");
	check(epoll_ctl(epfd, EPOLL_CTL_DEL, wfd[1], NULL) == 0,
	      "DEL write end");

	/* --- user data round trip --- */
	memset(&ev, 0, sizeof(ev));
	ev.events = EPOLLIN;
	ev.data.u64 = 0x1234deadbeefULL;
	check(epoll_ctl(epfd, EPOLL_CTL_MOD, pfd[0], &ev) == 0,
	      "MOD sets user data");
	check(write(pfd[1], "z", 1) == 1, "write one byte");
	n = epoll_wait(epfd, evs, 8, 1000);
	idx = find_ev(evs, n, pfd[0]);
	check(idx >= 0 && evs[idx].data.u64 == 0x1234deadbeefULL,
	      "user data returned unchanged");
	{
		char c;
		check(read(pfd[0], &c, 1) == 1, "drain one byte");
	}

	/* --- HUP when requested (EOF on pipe) --- */
	{
		int hfd[2];
		check(pipe(hfd) == 0, "pipe for HUP test");
		close(hfd[1]); /* no writers: read end is at EOF */
		memset(&ev, 0, sizeof(ev));
		ev.events = EPOLLIN | EPOLLHUP;
		ev.data.fd = hfd[0];
		int ep2 = epoll_create1(0);
		check(ep2 >= 0 &&
		      epoll_ctl(ep2, EPOLL_CTL_ADD, hfd[0], &ev) == 0,
		      "HUP setup");
		n = epoll_wait(ep2, evs, 8, 1000);
		idx = find_ev(evs, n, hfd[0]);
		check(idx >= 0 && (evs[idx].events & EPOLLHUP) != 0,
		      "EPOLLHUP reported at EOF");
		close(hfd[0]);
		close(ep2);
	}

	/* --- one-shot: fires once, needs MOD to re-arm --- */
	{
		int sfd[2];
		int sep;
		char c;

		check(pipe(sfd) == 0, "pipe for one-shot test");
		sep = epoll_create1(0);
		memset(&ev, 0, sizeof(ev));
		ev.events = EPOLLIN | EPOLLONESHOT;
		ev.data.fd = sfd[0];
		check(sep >= 0 &&
		      epoll_ctl(sep, EPOLL_CTL_ADD, sfd[0], &ev) == 0,
		      "one-shot ADD");
		check(write(sfd[1], "a", 1) == 1, "one-shot first write");
		n = epoll_wait(sep, evs, 8, 1000);
		idx = find_ev(evs, n, sfd[0]);
		check(idx >= 0, "one-shot fires once");
		n = epoll_wait(sep, evs, 8, 0);
		check(n == 0, "one-shot stays quiet until re-arm");
		check(read(sfd[0], &c, 1) == 1, "one-shot drain");
		memset(&ev, 0, sizeof(ev));
		ev.events = EPOLLIN | EPOLLONESHOT;
		ev.data.fd = sfd[0];
		check(epoll_ctl(sep, EPOLL_CTL_MOD, sfd[0], &ev) == 0,
		      "one-shot MOD re-arms");
		check(write(sfd[1], "b", 1) == 1, "one-shot second write");
		n = epoll_wait(sep, evs, 8, 1000);
		idx = find_ev(evs, n, sfd[0]);
		check(idx >= 0, "one-shot fires again after MOD");
		close(sfd[0]);
		close(sfd[1]);
		close(sep);
	}

	/* --- edge-triggered: no repeat, new edge after drain --- */
	{
		int efd[2];
		int eep;
		char buf[16];

		check(pipe(efd) == 0, "pipe for ET test");
		eep = epoll_create1(0);
		memset(&ev, 0, sizeof(ev));
		ev.events = EPOLLIN | EPOLLET;
		ev.data.fd = efd[0];
		check(eep >= 0 &&
		      epoll_ctl(eep, EPOLL_CTL_ADD, efd[0], &ev) == 0,
		      "ET ADD");
		check(write(efd[1], "ab", 2) == 2, "ET first write");
		n = epoll_wait(eep, evs, 8, 1000);
		idx = find_ev(evs, n, efd[0]);
		check(idx >= 0, "ET fires on first edge");
		n = epoll_wait(eep, evs, 8, 0);
		check(n == 0, "ET does not repeat while level stays high");
		check(read(efd[0], buf, sizeof(buf)) == 2, "ET drain");
		check(write(efd[1], "c", 1) == 1, "ET second write");
		n = epoll_wait(eep, evs, 8, 1000);
		idx = find_ev(evs, n, efd[0]);
		check(idx >= 0, "ET fires again on new edge");
		close(efd[0]);
		close(efd[1]);
		close(eep);
	}

	/* --- DEL removes interest --- */
	check(epoll_ctl(epfd, EPOLL_CTL_DEL, pfd[0], NULL) == 0,
	      "DEL main pipe");
	check(write(pfd[1], "q", 1) == 1, "write after DEL");
	n = epoll_wait(epfd, evs, 8, 0);
	check(n == 0, "no report after DEL");
	{
		char c;
		check(read(pfd[0], &c, 1) == 1, "drain after DEL test");
	}

	/* --- two threads wait on one epfd --- */
	{
		pthread_t th1, th2;
		struct wait_arg a1, a2;
		int made1, made2;
		char c;

		memset(&ev, 0, sizeof(ev));
		ev.events = EPOLLIN;
		ev.data.fd = pfd[0];
		check(epoll_ctl(epfd, EPOLL_CTL_ADD, pfd[0], &ev) == 0,
		      "re-ADD for thread test");
		a1.epfd = epfd;
		a1.result = -99;
		a1.err = 0;
		a2 = a1;
		made1 = pthread_create(&th1, NULL, wait_worker, &a1) == 0;
		made2 = pthread_create(&th2, NULL, wait_worker, &a2) == 0;
		check(made1 && made2, "two waiter threads started");
		usleep(50000);
		check(write(pfd[1], "t", 1) == 1, "write wakes waiters");
		pthread_join(th1, NULL);
		pthread_join(th2, NULL);
		check(a1.result >= 1 || a2.result >= 1,
		      "concurrent epoll_wait on one epfd reports ready");
		check(read(pfd[0], &c, 1) == 1, "drain after thread test");
		check(epoll_ctl(epfd, EPOLL_CTL_DEL, pfd[0], NULL) == 0,
		      "DEL after thread test");
	}

	/* --- teardown --- */
	close(pfd[0]);
	close(pfd[1]);
	close(wfd[1]);
	check(close(epfd) == 0, "close epfd succeeds (interposer teardown)");

	printf("1..%d\n", tests_run);
	printf("# %d/%d passed\n", tests_run - tests_failed, tests_run);
	return tests_failed ? 1 : 0;
}
