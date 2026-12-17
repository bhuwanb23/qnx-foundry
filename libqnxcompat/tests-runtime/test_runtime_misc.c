/*
 * test_runtime_misc.c - Phase 16 section 16.2.2 misc module tests.
 * Build with qcc; run on QNX/QEMU. Exit code is the verdict.
 *
 * Scenarios: getrandom (32 B non-zero, successive calls differ),
 * accept4 SOCK_NONBLOCK, pipe2 O_CLOEXEC, MSG_NOSIGNAL suppresses
 * SIGPIPE.
 *
 * Documented shim differences (libqnxcompat README):
 *  - accept4 flag application is not atomic with accept()
 *    (separate fcntl() calls after the new socket exists).
 *  - MSG_NOSIGNAL is implemented by per-thread SIGPIPE masking
 *    around the real send(); other threads are unaffected.
 *  - pipe2 is native in QNX 8.0 libc (no wrapper).
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <string.h>
#include <unistd.h>
#include <arpa/inet.h>
#include <netinet/in.h>
#include <sys/socket.h>
#include <sys/types.h>

#include "qnxcompat/qnxcompat.h"
#include "runtime_harness.h"

static void test_getrandom(void)
{
	unsigned char b1[32];
	unsigned char b2[32];
	unsigned char zero[32];
	int allzero;
	int i;

	memset(zero, 0, sizeof(zero));
	RT_CHECK(getrandom(b1, sizeof(b1), 0) == (ssize_t)sizeof(b1),
		 "getrandom_returns_32");
	RT_CHECK(getrandom(b2, sizeof(b2), 0) == (ssize_t)sizeof(b2),
		 "getrandom_second_call_returns_32");
	allzero = 1;
	for (i = 0; i < 32; i++)
		if (b1[i] != 0)
			allzero = 0;
	RT_CHECK(!allzero, "getrandom_not_all_zero");
	RT_CHECK(memcmp(b1, b2, sizeof(b1)) != 0,
		 "getrandom_successive_calls_differ");
}

static void test_accept4_nonblock(void)
{
	int lfd;
	int cfd;
	int afd;
	struct sockaddr_in addr;
	socklen_t alen;
	int fl;

	lfd = socket(AF_INET, SOCK_STREAM, 0);
	RT_CHECK(lfd >= 0, "accept4_listener_socket");
	if (lfd < 0)
		return;
	memset(&addr, 0, sizeof(addr));
	addr.sin_family = AF_INET;
	addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
	addr.sin_port = 0;
	RT_CHECK(bind(lfd, (struct sockaddr *)&addr, sizeof(addr)) == 0,
		 "accept4_bind_loopback");
	RT_CHECK(listen(lfd, 4) == 0, "accept4_listen");
	alen = sizeof(addr);
	getsockname(lfd, (struct sockaddr *)&addr, &alen);
	cfd = socket(AF_INET, SOCK_STREAM, 0);
	RT_CHECK(connect(cfd, (struct sockaddr *)&addr, sizeof(addr)) == 0,
		 "accept4_client_connect");
	afd = accept4(lfd, NULL, NULL, SOCK_NONBLOCK);
	RT_CHECK(afd >= 0, "accept4_returns_fd");
	if (afd >= 0) {
		char c;
		fl = fcntl(afd, F_GETFL, 0);
		RT_CHECK(fl >= 0 && (fl & O_NONBLOCK),
			 "accept4_sock_nonblock_applied");
		errno = 0;
		RT_CHECK(recv(afd, &c, 1, 0) == -1 &&
			 (errno == EAGAIN || errno == EWOULDBLOCK),
			 "accept4_recv_empty_eagain");
		close(afd);
	}
	close(cfd);
	close(lfd);
}

static void test_pipe2_cloexec(void)
{
	int fds[2];

	RT_CHECK(pipe2(fds, O_CLOEXEC) == 0, "pipe2_cloexec_create");
	RT_CHECK((fcntl(fds[0], F_GETFD, 0) & FD_CLOEXEC) != 0,
		 "pipe2_read_end_cloexec");
	RT_CHECK((fcntl(fds[1], F_GETFD, 0) & FD_CLOEXEC) != 0,
		 "pipe2_write_end_cloexec");
	close(fds[0]);
	close(fds[1]);
}

static volatile sig_atomic_t got_sigpipe;

static void on_sigpipe(int sig)
{
	(void)sig;
	got_sigpipe = 1;
}

static void test_msg_nosignal(void)
{
	int sv[2];

	RT_CHECK(socketpair(AF_UNIX, SOCK_STREAM, 0, sv) == 0,
		 "msg_nosignal_socketpair");
	signal(SIGPIPE, on_sigpipe);
	close(sv[1]);
	got_sigpipe = 0;
	errno = 0;
	RT_CHECK(send(sv[0], "x", 1, MSG_NOSIGNAL) == -1 && errno == EPIPE,
		 "msg_nosignal_send_epipe");
	RT_CHECK(!got_sigpipe, "msg_nosignal_sigpipe_suppressed");
	close(sv[0]);
}

int main(void)
{
	test_getrandom();
	test_accept4_nonblock();
	test_pipe2_cloexec();
	test_msg_nosignal();
	return rt_summary("test_runtime_misc");
}
