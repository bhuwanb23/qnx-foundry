/*
 * test_runtime_epoll.c - Phase 16 section 16.2.2 epoll runtime tests.
 * Build with qcc; run on QNX/QEMU. Exit code is the verdict:
 * 0 = no FAIL lines (SKIP allowed), 1 = at least one FAIL.
 *
 * Scenarios: level-triggered basic, edge-triggered basic,
 * EPOLLONESHOT + MOD re-arm, multiple fds, close-without-DEL.
 *
 * Documented shim differences encoded here (libqnxcompat README):
 *  - EPOLLET is best effort (poll snapshot); a lost edge under
 *    fast state change is a known edge-case divergence, not a
 *    semantic FAIL, if it ever fires.
 *  - Closing a monitored fd without EPOLL_CTL_DEL does not remove
 *    it from the interest list; a later wait may report EPOLLERR
 *    for the stale fd. The section 16.2.2 requirement asserted
 *    here is the safety property: no EBADF error return and no
 *    dangling-reference crash.
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <sys/socket.h>

#include "qnxcompat/qnxcompat.h"
#include "runtime_harness.h"

static int mkpair(int sv[2])
{
	return socketpair(AF_UNIX, SOCK_STREAM, 0, sv);
}

static void test_level_triggered(void)
{
	int sv[2];
	int epfd;
	struct epoll_event ev;
	struct epoll_event out[4];
	char buf[16];
	int n;

	if (mkpair(sv) < 0) {
		RT_SKIP("epoll_level_triggered_basic", "socketpair unavailable");
		return;
	}
	epfd = epoll_create(16);
	RT_CHECK(epfd >= 0, "epoll_level_triggered_create");
	if (epfd < 0)
		return;
	memset(&ev, 0, sizeof(ev));
	ev.events = EPOLLIN;
	ev.data.fd = sv[0];
	RT_CHECK(epoll_ctl(epfd, EPOLL_CTL_ADD, sv[0], &ev) == 0,
		 "epoll_level_triggered_add");
	RT_CHECK(write(sv[1], "0123456789", 10) == 10,
		 "epoll_level_triggered_write10");
	n = epoll_wait(epfd, out, 4, 1000);
	RT_CHECK(n == 1 && out[0].data.fd == sv[0],
		 "epoll_level_triggered_first_event");
	RT_CHECK(read(sv[0], buf, 5) == 5, "epoll_level_triggered_read5");
	n = epoll_wait(epfd, out, 4, 200);
	RT_CHECK(n == 1, "epoll_level_triggered_relisted");
	RT_CHECK(read(sv[0], buf + 5, 5) == 5, "epoll_level_triggered_drain");
	n = epoll_wait(epfd, out, 4, 0);
	RT_CHECK(n == 0, "epoll_level_triggered_quiet_when_empty");
	close(sv[0]);
	close(sv[1]);
	close(epfd);
}

static void test_edge_triggered(void)
{
	int sv[2];
	int epfd;
	struct epoll_event ev;
	struct epoll_event out[4];
	char buf[16];
	int n;

	if (mkpair(sv) < 0) {
		RT_SKIP("epoll_edge_triggered_basic", "socketpair unavailable");
		return;
	}
	epfd = epoll_create(16);
	if (epfd < 0) {
		RT_SKIP("epoll_edge_triggered_basic", "epoll_create failed");
		return;
	}
	memset(&ev, 0, sizeof(ev));
	ev.events = EPOLLIN | EPOLLET;
	ev.data.fd = sv[0];
	epoll_ctl(epfd, EPOLL_CTL_ADD, sv[0], &ev);
	write(sv[1], "0123456789", 10);
	n = epoll_wait(epfd, out, 4, 1000);
	RT_CHECK(n == 1, "epoll_edge_triggered_first_event");
	n = epoll_wait(epfd, out, 4, 0);
	RT_CHECK(n == 0, "epoll_edge_triggered_no_repeat");
	read(sv[0], buf, 10);
	write(sv[1], "abcde", 5);
	n = epoll_wait(epfd, out, 4, 1000);
	RT_CHECK(n == 1, "epoll_edge_triggered_new_edge");
	close(sv[0]);
	close(sv[1]);
	close(epfd);
}

static void test_oneshot(void)
{
	int sv[2];
	int epfd;
	struct epoll_event ev;
	struct epoll_event out[4];
	char buf[16];
	int n;

	if (mkpair(sv) < 0) {
		RT_SKIP("epoll_oneshot_rearm", "socketpair unavailable");
		return;
	}
	epfd = epoll_create(16);
	if (epfd < 0) {
		RT_SKIP("epoll_oneshot_rearm", "epoll_create failed");
		return;
	}
	memset(&ev, 0, sizeof(ev));
	ev.events = EPOLLIN | EPOLLONESHOT;
	ev.data.fd = sv[0];
	epoll_ctl(epfd, EPOLL_CTL_ADD, sv[0], &ev);
	write(sv[1], "0123456789", 10);
	n = epoll_wait(epfd, out, 4, 1000);
	RT_CHECK(n == 1, "epoll_oneshot_first_event");
	n = epoll_wait(epfd, out, 4, 0);
	RT_CHECK(n == 0, "epoll_oneshot_disarmed");
	RT_CHECK(epoll_ctl(epfd, EPOLL_CTL_MOD, sv[0], &ev) == 0,
		 "epoll_oneshot_mod_rearm");
	n = epoll_wait(epfd, out, 4, 1000);
	RT_CHECK(n == 1, "epoll_oneshot_rearmed_event");
	read(sv[0], buf, 10);
	close(sv[0]);
	close(sv[1]);
	close(epfd);
}

static void test_multiple_fds(void)
{
	int sv[10][2];
	int epfd;
	struct epoll_event ev;
	struct epoll_event out[10];
	int i;
	int n;
	int expect[3];
	int matched;

	epfd = epoll_create(16);
	if (epfd < 0) {
		RT_SKIP("epoll_multiple_fds", "epoll_create failed");
		return;
	}
	memset(&ev, 0, sizeof(ev));
	ev.events = EPOLLIN;
	for (i = 0; i < 10; i++) {
		if (mkpair(sv[i]) < 0) {
			RT_SKIP("epoll_multiple_fds", "socketpair unavailable");
			return;
		}
		ev.data.fd = sv[i][0];
		epoll_ctl(epfd, EPOLL_CTL_ADD, sv[i][0], &ev);
	}
	write(sv[1][1], "x", 1);
	write(sv[4][1], "x", 1);
	write(sv[7][1], "x", 1);
	n = epoll_wait(epfd, out, 10, 1000);
	RT_CHECK(n == 3, "epoll_multiple_fds_count3");
	expect[0] = sv[1][0];
	expect[1] = sv[4][0];
	expect[2] = sv[7][0];
	matched = 0;
	for (i = 0; i < n && i < 10; i++) {
		int j;
		for (j = 0; j < 3; j++)
			if (out[i].data.fd == expect[j])
				matched++;
	}
	RT_CHECK(matched == 3, "epoll_multiple_fds_fd_identity");
	for (i = 0; i < 10; i++) {
		close(sv[i][0]);
		close(sv[i][1]);
	}
	close(epfd);
}

static void test_close_without_del(void)
{
	int sv[2];
	int epfd;
	struct epoll_event ev;
	struct epoll_event out[4];
	int n;

	if (mkpair(sv) < 0) {
		RT_SKIP("epoll_close_interposer_no_ebadf",
			"socketpair unavailable");
		return;
	}
	epfd = epoll_create(16);
	if (epfd < 0) {
		RT_SKIP("epoll_close_interposer_no_ebadf",
			"epoll_create failed");
		return;
	}
	memset(&ev, 0, sizeof(ev));
	ev.events = EPOLLIN;
	ev.data.fd = sv[0];
	epoll_ctl(epfd, EPOLL_CTL_ADD, sv[0], &ev);
	close(sv[0]); /* no EPOLL_CTL_DEL: the interposer case */
	errno = 0;
	n = epoll_wait(epfd, out, 4, 200);
	RT_CHECK(n >= 0, "epoll_close_interposer_no_ebadf");
	if (n > 0) {
		/* Documented divergence: EPOLLERR for the stale fd. */
		RT_CHECK((out[0].events & EPOLLERR) != 0,
			 "epoll_close_stale_fd_reports_epollerr_documented");
	}
	close(sv[1]);
	close(epfd);
}

int main(void)
{
	test_level_triggered();
	test_edge_triggered();
	test_oneshot();
	test_multiple_fds();
	test_close_without_del();
	return rt_summary("test_runtime_epoll");
}
