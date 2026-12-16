/*
 * test_misc.c - TAP tests for section 4.8 APIs: getrandom, accept4,
 * pipe2 (native on QNX 8.0), socket SOCK_* flags, send MSG_NOSIGNAL.
 * Build with qcc; run on QNX/QEMU. Exit code 0 means all pass.
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <sys/socket.h>
#include <sys/types.h>
#include <sys/uio.h>
#include <netinet/in.h>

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

struct gr_arg {
	int ok;
};

static void *getrandom_worker(void *arg)
{
	struct gr_arg *g = (struct gr_arg *)arg;
	unsigned char b[256];
	int i;

	g->ok = 1;
	for (i = 0; i < 50; i++) {
		if (getrandom(b, sizeof(b), 0) != (ssize_t)sizeof(b)) {
			g->ok = 0;
			break;
		}
	}
	return NULL;
}

int main(void)
{
	unsigned char buf[64];
	unsigned char buf2[64];
	ssize_t n;
	int i, allzero;
	int sv[2];

	printf("TAP version 13\n");

	check(GRND_NONBLOCK == 0x0001u && GRND_RANDOM == 0x0002u &&
	      MSG_NOSIGNAL == 0x4000 && SOCK_NONBLOCK == 0004000 &&
	      SOCK_CLOEXEC == 02000000,
	      "misc flags match Linux values");

	/* --- getrandom --- */
	memset(buf, 0, sizeof(buf));
	n = getrandom(buf, sizeof(buf), 0);
	check(n == (ssize_t)sizeof(buf), "getrandom 64 bytes returns 64");
	allzero = 1;
	for (i = 0; i < 64; i++)
		if (buf[i] != 0)
			allzero = 0;
	check(!allzero, "getrandom output is not all zero");

	n = getrandom(buf2, sizeof(buf2), 0);
	check(n == 64 && memcmp(buf, buf2, sizeof(buf)) != 0,
	      "two getrandom calls differ");

	n = getrandom(buf, 1, 0);
	check(n == 1, "getrandom 1 byte");

	errno = 0;
	n = getrandom(buf, 8, GRND_RANDOM);
	check(n == -1 && errno == EINVAL, "GRND_RANDOM rejected, no silent fallback");

	n = getrandom(buf, 16, GRND_NONBLOCK);
	check(n == 16, "GRND_NONBLOCK returns data (urandom never blocks)");

	errno = 0;
	n = getrandom(NULL, 8, 0);
	check(n == -1 && errno == EFAULT, "getrandom NULL buffer gives EFAULT");
	n = getrandom(NULL, 0, 0);
	check(n == 0, "getrandom zero length returns 0");
	errno = 0;
	n = getrandom(buf, 8, 0x8000u);
	check(n == -1 && errno == EINVAL, "getrandom unknown flag gives EINVAL");

	/* 1 MiB total in 4 KiB reads: all bytes filled, distribution sane */
	{
		unsigned char chunk[4096];
		long hist[256];
		long total = 0;
		int iter, j, read_ok = 1;
		double chi2 = 0.0, expected;

		memset(hist, 0, sizeof(hist));
		for (iter = 0; iter < 256; iter++) {
			n = getrandom(chunk, sizeof(chunk), 0);
			if (n != (ssize_t)sizeof(chunk)) {
				read_ok = 0;
				break;
			}
			for (j = 0; j < (int)sizeof(chunk); j++)
				hist[chunk[j]]++;
			total += (long)sizeof(chunk);
		}
		check(read_ok && total == 1024L * 1024L,
		      "getrandom 1 MiB in 4 KiB calls returns all bytes");
		if (read_ok) {
			expected = (double)total / 256.0;
			for (iter = 0; iter < 256; iter++) {
				double d = (double)hist[iter] - expected;
				chi2 += d * d / expected;
			}
			check(chi2 < 400.0,
			      "getrandom byte distribution passes chi-square");
		}
	}

	/* 4 threads share the cached /dev/urandom fd safely */
	{
		pthread_t th[4];
		struct gr_arg args[4];
		int started[4] = { 0, 0, 0, 0 };
		int t, all_ok = 1;

		for (t = 0; t < 4; t++) {
			args[t].ok = 0;
			if (pthread_create(&th[t], NULL, getrandom_worker,
					   &args[t]) == 0)
				started[t] = 1;
		}
		for (t = 0; t < 4; t++) {
			if (started[t]) {
				pthread_join(th[t], NULL);
				if (!args[t].ok)
					all_ok = 0;
			} else {
				all_ok = 0;
			}
		}
		check(all_ok, "4 threads call getrandom concurrently without error");
	}

	/* --- socket() SOCK_CLOEXEC / SOCK_NONBLOCK flags --- */
	sv[0] = sv[1] = -1;
	check(socketpair(AF_UNIX, SOCK_STREAM, 0, sv) == 0,
	      "socketpair works");
	if (sv[0] >= 0) {
		close(sv[0]);
		close(sv[1]);
	}

	{
		int s = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK |
				       SOCK_CLOEXEC, 0);
		check(s >= 0, "socket with SOCK_NONBLOCK|SOCK_CLOEXEC succeeds");
		if (s >= 0) {
			int fl = fcntl(s, F_GETFL, 0);
			int fdfl = fcntl(s, F_GETFD, 0);
			check((fl & O_NONBLOCK) != 0,
			      "SOCK_NONBLOCK sets O_NONBLOCK");
			check((fdfl & FD_CLOEXEC) != 0,
			      "SOCK_CLOEXEC sets FD_CLOEXEC");
			close(s);
		}
	}

	/* --- pipe2 (native on QNX 8.0): flags on both ends --- */
	{
		int pfd[2] = { -1, -1 };
		int ok = (pipe2(pfd, O_NONBLOCK | O_CLOEXEC) == 0);
		int fl0 = 0, fl1 = 0, fd0 = 0, fd1 = 0;

		check(ok, "pipe2(O_NONBLOCK|O_CLOEXEC) succeeds");
		if (ok) {
			fl0 = fcntl(pfd[0], F_GETFL, 0);
			fl1 = fcntl(pfd[1], F_GETFL, 0);
			fd0 = fcntl(pfd[0], F_GETFD, 0);
			fd1 = fcntl(pfd[1], F_GETFD, 0);
		}
		check(ok && (fl0 & O_NONBLOCK) != 0 &&
		      (fl1 & O_NONBLOCK) != 0,
		      "pipe2 O_NONBLOCK sets both ends");
		check(ok && (fd0 & FD_CLOEXEC) != 0 &&
		      (fd1 & FD_CLOEXEC) != 0,
		      "pipe2 O_CLOEXEC sets both ends");
		if (ok) {
			close(pfd[0]);
			close(pfd[1]);
		}
	}

	/* --- accept4 --- */
	{
		struct sockaddr_in addr;
		socklen_t alen;
		int listener, client, accepted, fl, fdfl;

		listener = socket(AF_INET, SOCK_STREAM, 0);
		check(listener >= 0, "accept4 setup listener socket");
		memset(&addr, 0, sizeof(addr));
		addr.sin_family = AF_INET;
		addr.sin_addr.s_addr = htonl(0x7f000001);
		addr.sin_port = 0; /* ephemeral */
		check(bind(listener, (struct sockaddr *)&addr,
			   sizeof(addr)) == 0, "bind listener");
		check(listen(listener, 1) == 0, "listen");
		alen = sizeof(addr);
		check(getsockname(listener, (struct sockaddr *)&addr,
				  &alen) == 0, "getsockname for port");

		client = socket(AF_INET, SOCK_STREAM, 0);
		check(client >= 0, "client socket");
		alen = sizeof(addr);
		check(connect(client, (struct sockaddr *)&addr,
			      sizeof(addr)) == 0, "connect client");

		accepted = accept4(listener, NULL, NULL,
				   SOCK_NONBLOCK | SOCK_CLOEXEC);
		check(accepted >= 0, "accept4 succeeds");
		if (accepted >= 0) {
			fl = fcntl(accepted, F_GETFL, 0);
			fdfl = fcntl(accepted, F_GETFD, 0);
			check((fl & O_NONBLOCK) != 0,
			      "accept4 SOCK_NONBLOCK sets O_NONBLOCK");
			check((fdfl & FD_CLOEXEC) != 0,
			      "accept4 SOCK_CLOEXEC sets FD_CLOEXEC");
			close(accepted);
		}
		close(client);
		close(listener);
	}
	errno = 0;
	check(accept4(-1, NULL, NULL, 0x40000) == -1 && errno == EINVAL,
	      "accept4 unknown flags gives EINVAL");

	/* --- send() MSG_NOSIGNAL: broken pipe must return EPIPE, not kill us --- */
	{
		int pair[2] = { -1, -1 };
		ssize_t sent;
		char byte = 'x';

		check(socketpair(AF_UNIX, SOCK_STREAM, 0, pair) == 0,
		      "send test socketpair");
		if (pair[0] >= 0) {
			close(pair[1]); /* peer gone: send gives EPIPE + SIGPIPE */
			errno = 0;
			sent = send(pair[0], &byte, 1, MSG_NOSIGNAL);
			check(sent == -1 && errno == EPIPE,
			      "send MSG_NOSIGNAL on broken socket returns EPIPE, process alive");
			close(pair[0]);
		}
	}

	/* --- sendmsg() MSG_NOSIGNAL: same EPIPE behaviour, process alive --- */
	{
		int pair[2] = { -1, -1 };
		ssize_t sent;
		char byte = 'y';
		struct iovec iov;
		struct msghdr msg;

		check(socketpair(AF_UNIX, SOCK_STREAM, 0, pair) == 0,
		      "sendmsg test socketpair");
		if (pair[0] >= 0) {
			close(pair[1]);
			memset(&msg, 0, sizeof(msg));
			iov.iov_base = &byte;
			iov.iov_len = 1;
			msg.msg_iov = &iov;
			msg.msg_iovlen = 1;
			errno = 0;
			sent = sendmsg(pair[0], &msg, MSG_NOSIGNAL);
			check(sent == -1 && errno == EPIPE,
			      "sendmsg MSG_NOSIGNAL on broken socket returns EPIPE, process alive");
			close(pair[0]);
		}
	}

	printf("1..%d\n", tests_run);
	printf("# %d/%d passed\n", tests_run - tests_failed, tests_run);
	return tests_failed ? 1 : 0;
}
