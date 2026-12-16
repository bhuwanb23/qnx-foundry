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
#include <time.h>
#include <unistd.h>
#include <netinet/in.h>
#include <sys/socket.h>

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

struct blocking_wait_arg {
	int epfd;
	int result;
	int err;
};

static void *blocking_wait_worker(void *arg)
{
	struct blocking_wait_arg *w = (struct blocking_wait_arg *)arg;
	struct epoll_event ev[4];

	errno = 0;
	w->result = epoll_wait(w->epfd, ev, 4, -1);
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
	{
		int plain = epoll_create1(0);
		int fl = plain >= 0 ? fcntl(plain, F_GETFD, 0) : -1;

		check(plain >= 0 && fl >= 0 && (fl & FD_CLOEXEC) == 0,
		      "epoll_create1 without EPOLL_CLOEXEC leaves FD_CLOEXEC clear");
		if (plain >= 0)
			close(plain);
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

	memset(&bad, 0, sizeof(bad));
	bad.events = EPOLLIN | 0x20000000u; /* EPOLLWAKEUP: unsupported */
	bad.data.fd = wfd[0];
	errno = 0;
	check(epoll_ctl(epfd, EPOLL_CTL_ADD, wfd[0], &bad) == -1 &&
	      errno == EINVAL, "EPOLLWAKEUP gives EINVAL (no silent ignore)");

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
		ev.events = EPOLLIN; /* EPOLLHUP is always reported */
		ev.data.fd = hfd[0];
		int ep2 = epoll_create1(0);
		check(ep2 >= 0 &&
		      epoll_ctl(ep2, EPOLL_CTL_ADD, hfd[0], &ev) == 0,
		      "HUP setup");
		n = epoll_wait(ep2, evs, 8, 1000);
		idx = find_ev(evs, n, hfd[0]);
		check(idx >= 0 && (evs[idx].events & EPOLLHUP) != 0,
		      "EPOLLHUP reported at EOF without requesting it");
		close(hfd[0]);
		close(ep2);
	}

	/* --- EPOLLERR on an error condition (closed monitored fd) --- */
	{
		int xfd[2];
		int xep;
		struct epoll_event xev;

		check(pipe(xfd) == 0, "pipe for EPOLLERR test");
		xep = epoll_create1(0);
		memset(&xev, 0, sizeof(xev));
		xev.events = EPOLLIN; /* EPOLLERR is always reported */
		xev.data.fd = xfd[0];
		check(xep >= 0 &&
		      epoll_ctl(xep, EPOLL_CTL_ADD, xfd[0], &xev) == 0,
		      "EPOLLERR setup");
		close(xfd[0]); /* poll returns POLLNVAL -> EPOLLERR */
		n = epoll_wait(xep, evs, 8, 1000);
		idx = find_ev(evs, n, xfd[0]);
		check(idx >= 0 && (evs[idx].events & EPOLLERR) != 0,
		      "EPOLLERR reported without requesting it");
		close(xfd[1]);
		close(xep);
	}

	/* --- EPOLLERR on a socket with a refused connect --- */
	{
		struct sockaddr_in addr;
		socklen_t alen;
		int lfd, cfd, sep;
		struct epoll_event sev;
		int ok;

		lfd = socket(AF_INET, SOCK_STREAM, 0);
		memset(&addr, 0, sizeof(addr));
		addr.sin_family = AF_INET;
		addr.sin_addr.s_addr = htonl(0x7f000001);
		addr.sin_port = 0;
		ok = (lfd >= 0 &&
		      bind(lfd, (struct sockaddr *)&addr,
			   sizeof(addr)) == 0 &&
		      listen(lfd, 1) == 0);
		alen = sizeof(addr);
		if (ok)
			ok = getsockname(lfd, (struct sockaddr *)&addr,
					 &alen) == 0;
		check(ok, "EPOLLERR socket listener setup");
		if (lfd >= 0)
			close(lfd); /* port now has no listener */
		cfd = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0);
		if (ok && cfd >= 0)
			(void)connect(cfd, (struct sockaddr *)&addr,
				      sizeof(addr));
		sep = epoll_create1(0);
		memset(&sev, 0, sizeof(sev));
		sev.events = EPOLLOUT; /* EPOLLERR is always reported */
		sev.data.fd = cfd;
		check(ok && cfd >= 0 && sep >= 0 &&
		      epoll_ctl(sep, EPOLL_CTL_ADD, cfd, &sev) == 0,
		      "EPOLLERR socket epoll setup");
		n = (ok && cfd >= 0 && sep >= 0) ?
			epoll_wait(sep, evs, 8, 3000) : -1;
		idx = find_ev(evs, n, cfd);
		check(idx >= 0 && (evs[idx].events & EPOLLERR) != 0,
		      "EPOLLERR reported on refused socket connect");
		if (cfd >= 0)
			close(cfd);
		if (sep >= 0)
			close(sep);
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
		/* Observe the drained (not-ready) state: best-effort ET
		 * over poll() can only see transitions that a wait
		 * observes (section 4.4.5 documented limitation). A
		 * drain+rewrite with no wait in between is
		 * indistinguishable from "still ready". */
		n = epoll_wait(eep, evs, 8, 0);
		check(n == 0, "ET observes drained state");
		check(write(efd[1], "c", 1) == 1, "ET second write");
		n = epoll_wait(eep, evs, 8, 1000);
		idx = find_ev(evs, n, efd[0]);
		check(idx >= 0, "ET fires again on new edge");
		close(efd[0]);
		close(efd[1]);
		close(eep);
	}

	/* --- timeout: 0 non-blocking, positive waits, -1 blocks --- */
	{
		int tfd[2];
		int tep = -1;
		pthread_t th;
		struct blocking_wait_arg wa;
		struct timespec t0, t1;
		long waited_ms;
		int made;

		check(pipe(tfd) == 0 && (tep = epoll_create1(0)) >= 0,
		      "timeout test setup");
		memset(&ev, 0, sizeof(ev));
		ev.events = EPOLLIN;
		ev.data.fd = tfd[0];
		check(epoll_ctl(tep, EPOLL_CTL_ADD, tfd[0], &ev) == 0,
		      "timeout test ADD");
		n = epoll_wait(tep, evs, 8, 0);
		check(n == 0, "timeout 0 returns at once with no event");
		clock_gettime(CLOCK_MONOTONIC, &t0);
		n = epoll_wait(tep, evs, 8, 40);
		clock_gettime(CLOCK_MONOTONIC, &t1);
		waited_ms = (t1.tv_sec - t0.tv_sec) * 1000 +
			    (t1.tv_nsec - t0.tv_nsec) / 1000000;
		check(n == 0 && waited_ms >= 20,
		      "positive timeout waits then returns 0");
		wa.epfd = tep;
		wa.result = -99;
		wa.err = 0;
		made = pthread_create(&th, NULL, blocking_wait_worker,
				      &wa) == 0;
		check(made, "blocking waiter thread started");
		usleep(50000);
		check(write(tfd[1], "b", 1) == 1,
		      "write wakes -1 timeout waiter");
		pthread_join(th, NULL);
		check(wa.result >= 1, "-1 timeout blocks until ready");
		{
			char c;

			(void)read(tfd[0], &c, 1);
		}
		close(tfd[0]);
		close(tfd[1]);
		close(tep);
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

	/* --- maxevents limit and 100 fds (resize past capacity 64) --- */
	{
		int many_ep = epoll_create1(0);
		int fds[100][2];
		int made = 0, i;
		struct epoll_event many[100];

		check(many_ep >= 0, "epoll fd for 100-fd test");
		for (i = 0; i < 100; i++) {
			fds[i][0] = fds[i][1] = -1;
			if (pipe(fds[i]) != 0)
				continue;
			memset(&ev, 0, sizeof(ev));
			ev.events = EPOLLIN;
			ev.data.fd = fds[i][0];
			if (epoll_ctl(many_ep, EPOLL_CTL_ADD, fds[i][0],
				      &ev) == 0) {
				(void)write(fds[i][1], "x", 1);
				made++;
			}
		}
		check(made == 100, "100 fds added (resize beyond initial 64)");
		n = epoll_wait(many_ep, evs, 8, 1000);
		check(n == 8, "maxevents limit returns at most 8 ready events");
		n = epoll_wait(many_ep, many, 100, 1000);
		check(n == 100, "all 100 ready fds reported");
		for (i = 0; i < 100; i++) {
			if (fds[i][0] >= 0)
				close(fds[i][0]);
			if (fds[i][1] >= 0)
				close(fds[i][1]);
		}
		close(many_ep);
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
