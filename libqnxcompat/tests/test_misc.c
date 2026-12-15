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
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <sys/socket.h>
#include <sys/types.h>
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

int main(void)
{
	unsigned char buf[64];
	unsigned char buf2[64];
	ssize_t n;
	int i, allzero;
	int sv[2];

	printf("TAP version 13\n");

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

	/* --- send() MSG_NOSIGNAL: broken pipe must return EPIPE, not kill us --- */
	{
		int pair[2];
		ssize_t sent;
		char byte = 'x';

		check(socketpair(AF_UNIX, SOCK_STREAM, 0, pair) == 0,
		      "send test socketpair");
		close(pair[1]); /* peer gone: first send may still succeed, second gets EPIPE */
		(void)send(pair[0], &byte, 1, 0);
		errno = 0;
		sent = send(pair[0], &byte, 1, MSG_NOSIGNAL);
		check(sent == -1 && errno == EPIPE,
		      "send MSG_NOSIGNAL on broken socket returns EPIPE, process alive");
		close(pair[0]);
	}

	printf("1..%d\n", tests_run);
	printf("# %d/%d passed\n", tests_run - tests_failed, tests_run);
	return tests_failed ? 1 : 0;
}
