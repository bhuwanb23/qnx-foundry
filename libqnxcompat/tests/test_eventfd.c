/*
 * test_eventfd.c - TAP tests for eventfd emulation (section 4.5).
 * Build with qcc; run on QNX/QEMU. Exit code is the verdict.
 *
 * Covers: flag validation, initial value, counter mode write/read,
 * accumulation, EFD_NONBLOCK empty read (EAGAIN), buffer size and
 * zero value errors (EINVAL), poll readability, semaphore mode
 * one-at-a-time reads, overflow rejection (EAGAIN, never wraps),
 * blocking read wake-up, emulated epoll readability, and close.
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <stdint.h>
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

struct block_arg {
	int fd;
	ssize_t result;
	int err;
};

struct ovf_arg {
	int fd;
	ssize_t result;
	int err;
	volatile int done;
};

static void *ovf_writer(void *arg)
{
	struct ovf_arg *o = (struct ovf_arg *)arg;
	uint64_t one = 1;

	errno = 0;
	o->result = write(o->fd, &one, sizeof(one));
	o->err = errno;
	o->done = 1;
	return NULL;
}

static void *block_reader(void *arg)
{
	struct block_arg *b = (struct block_arg *)arg;
	uint64_t v = 0;

	errno = 0;
	b->result = read(b->fd, &v, sizeof(v));
	b->err = errno;
	return NULL;
}

int main(void)
{
	uint64_t val, out;

	printf("TAP version 13\n");

	check(sizeof(eventfd_t) == 8 && EFD_NONBLOCK == 0004000 &&
	      EFD_CLOEXEC == 02000000 && EFD_SEMAPHORE == 1,
	      "eventfd_t and flags match Linux values");

	/* --- validation at creation --- */
	errno = 0;
	check(eventfd(0, 0x40000) == -1 && errno == EINVAL,
	      "eventfd unknown flag gives EINVAL");

	/* --- initial value and non-blocking empty read --- */
	{
		int fd = eventfd(5, EFD_NONBLOCK);

		check(fd >= 0, "eventfd(5, EFD_NONBLOCK) succeeds");
		if (fd < 0) {
			printf("1..1\n# fatal: no eventfd\n");
			return 1;
		}
		{
			int fl = fcntl(fd, F_GETFL, 0);
			check(fl >= 0 && (fl & O_NONBLOCK) != 0,
			      "EFD_NONBLOCK sets O_NONBLOCK");
		}
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 && out == 5,
		      "read returns initial value 5");
		errno = 0;
		check(read(fd, &out, sizeof(out)) == -1 && errno == EAGAIN,
		      "empty non-blocking read gives EAGAIN");
		close(fd);
	}

	/* --- EFD_CLOEXEC set only when requested --- */
	{
		int plain = eventfd(0, 0);
		int clo = eventfd(0, EFD_CLOEXEC);
		int fl_plain = plain >= 0 ? fcntl(plain, F_GETFD, 0) : -1;
		int fl_clo = clo >= 0 ? fcntl(clo, F_GETFD, 0) : -1;

		check(plain >= 0 && fl_plain >= 0 &&
		      (fl_plain & FD_CLOEXEC) == 0,
		      "eventfd without EFD_CLOEXEC leaves FD_CLOEXEC clear");
		check(clo >= 0 && fl_clo >= 0 &&
		      (fl_clo & FD_CLOEXEC) != 0,
		      "EFD_CLOEXEC sets FD_CLOEXEC");
		if (plain >= 0)
			close(plain);
		if (clo >= 0)
			close(clo);
	}

	/* --- counter mode write, accumulate, errors --- */
	{
		int fd = eventfd(0, EFD_NONBLOCK);

		check(fd >= 0, "eventfd(0, EFD_NONBLOCK) succeeds");
		val = 7;
		check(write(fd, &val, sizeof(val)) == 8, "write 7 returns 8");
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 && out == 7,
		      "read returns 7");

		val = 3;
		check(write(fd, &val, sizeof(val)) == 8, "write 3");
		val = 4;
		check(write(fd, &val, sizeof(val)) == 8, "write 4");
		val = 5;
		check(write(fd, &val, sizeof(val)) == 8, "write 5");
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 && out == 12,
		      "three writes accumulate: 3 + 4 + 5 = 12");

		{
			uint32_t small = 1;

			errno = 0;
			check(write(fd, &small, 4) == -1 && errno == EINVAL,
			      "write with 4-byte buffer gives EINVAL");
		}
		val = 0;
		errno = 0;
		check(write(fd, &val, sizeof(val)) == -1 && errno == EINVAL,
		      "write of zero gives EINVAL");
		errno = 0;
		check(read(fd, (void *)&out, 4) == -1 && errno == EINVAL,
		      "read with 4-byte buffer gives EINVAL");
		close(fd);
	}

	/* --- poll readability --- */
	{
		int fd = eventfd(0, EFD_NONBLOCK);
		struct pollfd pfd;

		check(fd >= 0, "eventfd for poll test");
		pfd.fd = fd;
		pfd.events = POLLIN;
		pfd.revents = 0;
		check(poll(&pfd, 1, 0) == 0, "empty eventfd is not readable");
		val = 1;
		check(write(fd, &val, sizeof(val)) == 8, "write for poll");
		pfd.revents = 0;
		check(poll(&pfd, 1, 0) == 1 && (pfd.revents & POLLIN) != 0,
		      "eventfd readable after write");
		out = 0;
		(void)read(fd, &out, sizeof(out));
		pfd.revents = 0;
		check(poll(&pfd, 1, 0) == 0,
		      "eventfd not readable after drain");
		close(fd);
	}

	/* --- semaphore mode --- */
	{
		int fd = eventfd(0, EFD_SEMAPHORE | EFD_NONBLOCK);
		struct pollfd pfd;
		int i, ok = 1;

		check(fd >= 0, "eventfd(EFD_SEMAPHORE|EFD_NONBLOCK) succeeds");
		val = 3;
		check(write(fd, &val, sizeof(val)) == 8,
		      "semaphore write 3");
		for (i = 0; i < 3; i++) {
			out = 0;
			if (read(fd, &out, sizeof(out)) != 8 || out != 1)
				ok = 0;
		}
		check(ok, "semaphore read returns 1 three times");
		errno = 0;
		out = 0;
		check(read(fd, &out, sizeof(out)) == -1 && errno == EAGAIN,
		      "semaphore empty read gives EAGAIN");

		pfd.fd = fd;
		pfd.events = POLLIN;
		pfd.revents = 0;
		val = 5;
		check(write(fd, &val, sizeof(val)) == 8,
		      "semaphore write 5");
		check(poll(&pfd, 1, 0) == 1 && (pfd.revents & POLLIN) != 0,
		      "semaphore readable with count above zero");
		ok = 1;
		for (i = 0; i < 5; i++) {
			out = 0;
			if (read(fd, &out, sizeof(out)) != 8 || out != 1)
				ok = 0;
		}
		check(ok, "semaphore write 5 gives five reads of 1");
		pfd.revents = 0;
		check(poll(&pfd, 1, 0) == 0,
		      "semaphore not readable at zero");
		close(fd);
	}

	/* --- eventfd_read / eventfd_write helpers and UINT64_MAX --- */
	{
		int fd = eventfd(0, EFD_NONBLOCK);
		eventfd_t v = 0;

		check(fd >= 0, "eventfd for helper test succeeds");
		if (fd >= 0) {
			check(eventfd_write(fd, 42) == 0,
			      "eventfd_write succeeds");
			check(eventfd_read(fd, &v) == 0 && v == 42,
			      "eventfd_read returns the written value");
			{
				uint64_t mx = UINT64_MAX;

				errno = 0;
				check(write(fd, &mx, sizeof(mx)) == -1 &&
				      errno == EINVAL,
				      "raw write UINT64_MAX gives EINVAL");
			}
			errno = 0;
			check(eventfd_write(fd, UINT64_MAX) == -1 &&
			      errno == EINVAL,
			      "eventfd_write UINT64_MAX gives EINVAL");
			close(fd);
		}
	}

	/* --- overflow: never wraps --- */
	{
		int fd = eventfd(0, EFD_NONBLOCK);
		uint64_t big = UINT64_MAX - 1u;
		uint64_t one = 1;

		check(fd >= 0, "eventfd for overflow test");
		check(write(fd, &big, sizeof(big)) == 8,
		      "write UINT64_MAX - 1 accepted");
		errno = 0;
		check(write(fd, &one, sizeof(one)) == -1 && errno == EAGAIN,
		      "write past maximum gives EAGAIN, no wrap");
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 && out == big,
		      "counter kept the maximum value");
		check(write(fd, &one, sizeof(one)) == 8,
		      "write works again after drain");
		close(fd);
	}

	/* --- blocking overflow: writer blocks until a read frees room --- */
	{
		int fd = eventfd(0, 0);
		uint64_t big = UINT64_MAX - 1u;
		struct ovf_arg o;
		pthread_t th;
		int made;

		check(fd >= 0, "eventfd for blocking overflow test");
		check(write(fd, &big, sizeof(big)) == 8,
		      "blocking fd filled to maximum");
		o.fd = fd;
		o.result = -99;
		o.err = 0;
		o.done = 0;
		made = pthread_create(&th, NULL, ovf_writer, &o) == 0;
		check(made, "blocking overflow writer thread started");
		usleep(100000);
		check(made && !o.done,
		      "blocking write past maximum waits");
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 && out == big,
		      "drain frees room for the blocked writer");
		if (made)
			pthread_join(th, NULL);
		check(made && o.done && o.result == 8,
		      "blocked writer completes after drain");
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 && out == 1,
		      "unblocked writer value is queued");
		close(fd);
	}

	/* --- blocking read wakes on write --- */
	{
		int fd = eventfd(0, 0);
		pthread_t th;
		struct block_arg b;
		int made;

		check(fd >= 0, "blocking eventfd succeeds");
		b.fd = fd;
		b.result = -99;
		b.err = 0;
		made = pthread_create(&th, NULL, block_reader, &b) == 0;
		check(made, "blocking reader thread started");
		usleep(50000);
		val = 9;
		check(write(fd, &val, sizeof(val)) == 8,
		      "write wakes the blocking reader");
		pthread_join(th, NULL);
		check(b.result == 8, "blocking read returned 8 bytes");
		close(fd);
	}

	/* --- emulated epoll sees an eventfd as readable --- */
	{
		int ep = epoll_create1(0);
		int fd = eventfd(0, EFD_NONBLOCK);
		struct epoll_event ev, evs[2];
		int n;

		check(ep >= 0 && fd >= 0, "epoll and eventfd for integration");
		memset(&ev, 0, sizeof(ev));
		ev.events = EPOLLIN;
		ev.data.fd = fd;
		check(epoll_ctl(ep, EPOLL_CTL_ADD, fd, &ev) == 0,
		      "epoll ADD eventfd");
		n = epoll_wait(ep, evs, 2, 0);
		check(n == 0, "epoll sees empty eventfd as not ready");
		val = 42;
		check(write(fd, &val, sizeof(val)) == 8, "write 42");
		n = epoll_wait(ep, evs, 2, 1000);
		check(n == 1 && evs[0].data.fd == fd &&
		      (evs[0].events & EPOLLIN) != 0,
		      "epoll sees eventfd readable");
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 && out == 42,
		      "read 42 from eventfd");
		n = epoll_wait(ep, evs, 2, 0);
		check(n == 0, "epoll quiet after drain");
		close(fd);
		close(ep);
	}

	/* --- close frees the fd --- */
	{
		int fd = eventfd(0, 0);

		check(fd >= 0, "eventfd for close test");
		check(close(fd) == 0, "close eventfd succeeds");
		errno = 0;
		check(read(fd, &out, sizeof(out)) == -1 && errno == EBADF,
		      "read after close gives EBADF");
	}

	printf("1..%d\n", tests_run);
	printf("# %d/%d passed\n", tests_run - tests_failed, tests_run);
	return tests_failed ? 1 : 0;
}
