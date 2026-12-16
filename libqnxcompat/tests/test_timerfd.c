/*
 * test_timerfd.c - TAP tests for timerfd emulation (section 4.6).
 * Build with qcc; run on QNX/QEMU. Exit code is the verdict.
 *
 * Covers: clock and flag validation, EFD-style flags on the fd,
 * relative one-shot expiration, non-blocking empty read (EAGAIN),
 * blocking read wake-up, repeating interval counts, disarm reset,
 * TFD_TIMER_ABSTIME with a past time (fires at once), gettime
 * remaining time, TFD_TIMER_CANCEL_ON_SET rejection, write EINVAL,
 * wrong-kind and closed-fd errors, poll and emulated epoll
 * readability, CLOCK_REALTIME, two independent timerfds, and close.
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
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

static void ms(int n)
{
	usleep((useconds_t)n * 1000u);
}

int main(void)
{
	uint64_t out;
	struct itimerspec its, cur;

	printf("TAP version 13\n");

	check(TFD_NONBLOCK == 0004000 && TFD_CLOEXEC == 02000000 &&
	      TFD_TIMER_ABSTIME == 1 && TFD_TIMER_CANCEL_ON_SET == 2,
	      "timerfd constants match Linux values");

	/* --- creation validation --- */
	errno = 0;
	check(timerfd_create(12345, 0) == -1 && errno == EINVAL,
	      "unknown clockid gives EINVAL");
	errno = 0;
	check(timerfd_create(CLOCK_MONOTONIC, 0x40000) == -1 && errno == EINVAL,
	      "unknown flag gives EINVAL");

	/* --- flags on the fd --- */
	{
		int fd = timerfd_create(CLOCK_MONOTONIC,
					TFD_NONBLOCK | TFD_CLOEXEC);
		int fl, fdfl;

		check(fd >= 0, "timerfd_create(CLOCK_MONOTONIC) succeeds");
		if (fd < 0) {
			printf("1..1\n# fatal: no timerfd\n");
			return 1;
		}
		fl = fcntl(fd, F_GETFL, 0);
		fdfl = fcntl(fd, F_GETFD, 0);
		check((fl & O_NONBLOCK) != 0, "TFD_NONBLOCK sets O_NONBLOCK");
		check((fdfl & FD_CLOEXEC) != 0, "TFD_CLOEXEC sets FD_CLOEXEC");

		errno = 0;
		out = 0;
		check(read(fd, &out, sizeof(out)) == -1 && errno == EAGAIN,
		      "empty non-blocking read gives EAGAIN");

		out = 1;
		errno = 0;
		check(write(fd, &out, sizeof(out)) == -1 && errno == EINVAL,
		      "write on timerfd gives EINVAL");

		errno = 0;
		check(timerfd_gettime(fd, NULL) == -1 && errno == EFAULT,
		      "gettime NULL gives EFAULT");
		errno = 0;
		check(timerfd_settime(fd, 0, NULL, NULL) == -1 &&
		      errno == EFAULT, "settime NULL gives EFAULT");

		memset(&its, 0, sizeof(its));
		its.it_value.tv_nsec = 100000000L;
		errno = 0;
		check(timerfd_settime(fd, TFD_TIMER_CANCEL_ON_SET,
				      &its, NULL) == -1 && errno == EINVAL,
		      "TFD_TIMER_CANCEL_ON_SET gives EINVAL");

		/* relative one-shot */
		check(timerfd_settime(fd, 0, &its, NULL) == 0,
		      "settime 100ms one-shot succeeds");
		out = 0;
		errno = 0;
		check(read(fd, &out, sizeof(out)) == -1 && errno == EAGAIN,
		      "not expired yet gives EAGAIN");
		ms(250);
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 && out == 1,
		      "one-shot after expiry reads 1");
		errno = 0;
		out = 0;
		check(read(fd, &out, sizeof(out)) == -1 && errno == EAGAIN,
		      "one-shot does not fire twice");

		/* repeating interval accumulates */
		memset(&its, 0, sizeof(its));
		its.it_value.tv_nsec = 20000000L;
		its.it_interval.tv_nsec = 20000000L;
		check(timerfd_settime(fd, 0, &its, NULL) == 0,
		      "settime 20ms repeating succeeds");
		ms(200);
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 && out >= 2,
		      "repeating timer reads count >= 2");

		/* disarm clears pending count and token */
		memset(&its, 0, sizeof(its));
		check(timerfd_settime(fd, 0, &its, NULL) == 0,
		      "disarm succeeds");
		errno = 0;
		out = 0;
		check(read(fd, &out, sizeof(out)) == -1 && errno == EAGAIN,
		      "disarmed timer reads EAGAIN (count reset)");

		/* gettime reports remaining time and interval */
		memset(&its, 0, sizeof(its));
		its.it_value.tv_sec = 10;
		check(timerfd_settime(fd, 0, &its, NULL) == 0,
		      "settime 10s one-shot succeeds");
		memset(&cur, 0, sizeof(cur));
		check(timerfd_gettime(fd, &cur) == 0, "gettime succeeds");
		check(cur.it_value.tv_sec >= 8 && cur.it_value.tv_sec <= 10,
		      "gettime remaining is about 10s");
		check(cur.it_interval.tv_sec == 0 &&
		      cur.it_interval.tv_nsec == 0,
		      "gettime interval is zero for one-shot");
		check(timerfd_settime(fd, 0, &its, NULL) == 0,
		      "re-arm for old_value");
		memset(&cur, 0x5a, sizeof(cur));
		check(timerfd_settime(fd, 0, &its, &cur) == 0,
		      "settime with old_value succeeds");
		check(cur.it_value.tv_sec >= 8 && cur.it_value.tv_sec <= 10,
		      "old_value reports previous remaining time");

		/* invalid itimerspec values */
		memset(&its, 0, sizeof(its));
		its.it_value.tv_nsec = 2000000000L;
		errno = 0;
		check(timerfd_settime(fd, 0, &its, NULL) == -1 &&
		      errno == EINVAL, "tv_nsec >= 1e9 gives EINVAL");
		memset(&its, 0, sizeof(its));
		its.it_value.tv_sec = -1;
		errno = 0;
		check(timerfd_settime(fd, 0, &its, NULL) == -1 &&
		      errno == EINVAL, "negative it_value gives EINVAL");
		check(close(fd) == 0, "close timerfd succeeds");
		errno = 0;
		check(read(fd, &out, sizeof(out)) == -1 && errno == EBADF,
		      "read after close gives EBADF");
	}

	/* --- wrong kind and closed fd --- */
	{
		int pfd[2];
		int fd = timerfd_create(CLOCK_MONOTONIC, 0);
		int fdfl = fd >= 0 ? fcntl(fd, F_GETFD, 0) : -1;
		int fl = fd >= 0 ? fcntl(fd, F_GETFL, 0) : -1;

		check(fd >= 0 && fdfl >= 0 && (fdfl & FD_CLOEXEC) == 0 &&
		      fl >= 0 && (fl & O_NONBLOCK) == 0,
		      "timerfd without flags leaves FD_CLOEXEC and O_NONBLOCK clear");
		check(pipe(pfd) == 0, "pipe for kind checks");
		memset(&its, 0, sizeof(its));
		its.it_value.tv_sec = 5;
		errno = 0;
		check(timerfd_settime(pfd[0], 0, &its, NULL) == -1 &&
		      errno == EINVAL, "settime on non-timerfd gives EINVAL");
		errno = 0;
		check(timerfd_gettime(pfd[0], &cur) == -1 &&
		      errno == EINVAL, "gettime on non-timerfd gives EINVAL");
		close(pfd[0]);
		close(pfd[1]);
		errno = 0;
		check(timerfd_settime(fd, 0, &its, NULL) == 0,
		      "settime before close succeeds");
		close(fd);
		errno = 0;
		check(timerfd_settime(fd, 0, &its, NULL) == -1 &&
		      errno == EBADF, "settime on closed fd gives EBADF");
	}

	/* --- blocking read wakes on expiration --- */
	{
		int bfd = timerfd_create(CLOCK_MONOTONIC, 0);

		check(bfd >= 0, "blocking timerfd created");
		memset(&its, 0, sizeof(its));
		its.it_value.tv_nsec = 50000000L;
		check(timerfd_settime(bfd, 0, &its, NULL) == 0,
		      "arm 50ms one-shot on blocking fd");
		out = 0;
		check(read(bfd, &out, sizeof(out)) == 8 && out == 1,
		      "blocking read returns one-shot count 1");
		close(bfd);
	}

	/* --- TFD_TIMER_ABSTIME with a past time fires at once --- */
	{
		int rfd = timerfd_create(CLOCK_REALTIME, TFD_NONBLOCK);

		check(rfd >= 0, "CLOCK_REALTIME timerfd created");
		memset(&its, 0, sizeof(its));
		its.it_value.tv_sec = 1; /* 1 second after epoch: past */
		its.it_value.tv_nsec = 0;
		check(timerfd_settime(rfd, TFD_TIMER_ABSTIME, &its, NULL) == 0,
		      "settime ABSTIME past succeeds");
		ms(100);
		out = 0;
		check(read(rfd, &out, sizeof(out)) == 8 && out >= 1,
		      "ABSTIME in the past fires immediately");
		close(rfd);
	}

	/* --- poll and emulated epoll readability --- */
	{
		int pfd = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);
		int ep = epoll_create1(0);
		struct pollfd p;
		struct epoll_event ev, evs[2];
		int n;

		check(pfd >= 0 && ep >= 0, "timerfd + epoll for readiness");
		p.fd = pfd;
		p.events = POLLIN;
		p.revents = 0;
		check(poll(&p, 1, 0) == 0, "unarmed timerfd is not readable");
		memset(&ev, 0, sizeof(ev));
		ev.events = EPOLLIN;
		ev.data.fd = pfd;
		check(epoll_ctl(ep, EPOLL_CTL_ADD, pfd, &ev) == 0,
		      "epoll ADD timerfd");
		check(epoll_wait(ep, evs, 2, 0) == 0,
		      "epoll sees unarmed timerfd as not ready");
		memset(&its, 0, sizeof(its));
		its.it_value.tv_nsec = 50000000L;
		check(timerfd_settime(pfd, 0, &its, NULL) == 0,
		      "arm 50ms on epoll-test timerfd");
		n = epoll_wait(ep, evs, 2, 2000);
		check(n == 1 && evs[0].data.fd == pfd &&
		      (evs[0].events & EPOLLIN) != 0,
		      "epoll reports timerfd readable at expiry");
		out = 0;
		check(read(pfd, &out, sizeof(out)) == 8 && out >= 1,
		      "read after epoll wake returns count");
		p.revents = 0;
		check(poll(&p, 1, 0) == 0, "timerfd quiet after read");
		close(pfd);
		close(ep);
	}

	/* --- repeating 10ms timer over 50ms --- */
	{
		int fd = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);

		check(fd >= 0, "repeating 10ms timerfd created");
		memset(&its, 0, sizeof(its));
		its.it_value.tv_nsec = 10000000L;
		its.it_interval.tv_nsec = 10000000L;
		check(timerfd_settime(fd, 0, &its, NULL) == 0,
		      "arm 10ms repeating timer");
		ms(60);
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 &&
		      out >= 2 && out <= 20,
		      "10ms repeating timer over 50ms reads about 5");
		close(fd);
	}

	/* --- CLOCK_REALTIME relative timer fires --- */
	{
		int fd = timerfd_create(CLOCK_REALTIME, TFD_NONBLOCK);

		check(fd >= 0, "CLOCK_REALTIME relative timerfd created");
		memset(&its, 0, sizeof(its));
		its.it_value.tv_nsec = 20000000L;
		check(timerfd_settime(fd, 0, &its, NULL) == 0,
		      "CLOCK_REALTIME relative 20ms armed");
		ms(120);
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 && out >= 1,
		      "CLOCK_REALTIME relative timer fires");
		close(fd);
	}

	/* --- TFD_TIMER_ABSTIME 100ms in the future --- */
	{
		int fd = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);
		struct timespec now, t0, t1;
		long waited_ms;

		check(fd >= 0, "ABSTIME future timerfd created");
		clock_gettime(CLOCK_MONOTONIC, &now);
		memset(&its, 0, sizeof(its));
		its.it_value = now;
		its.it_value.tv_nsec += 100000000L;
		if (its.it_value.tv_nsec >= 1000000000L) {
			its.it_value.tv_nsec -= 1000000000L;
			its.it_value.tv_sec += 1;
		}
		clock_gettime(CLOCK_MONOTONIC, &t0);
		check(timerfd_settime(fd, TFD_TIMER_ABSTIME, &its, NULL) == 0,
		      "settime ABSTIME 100ms future succeeds");
		errno = 0;
		out = 0;
		check(read(fd, &out, sizeof(out)) == -1 && errno == EAGAIN,
		      "ABSTIME future not expired at once");
		ms(250);
		clock_gettime(CLOCK_MONOTONIC, &t1);
		waited_ms = (t1.tv_sec - t0.tv_sec) * 1000 +
			    (t1.tv_nsec - t0.tv_nsec) / 1000000;
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 && out >= 1 &&
		      waited_ms >= 80,
		      "ABSTIME future fires after about 100ms");
		close(fd);
	}

	/* --- disarm before fire: no expiration --- */
	{
		int fd = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);

		check(fd >= 0, "disarm timerfd created");
		memset(&its, 0, sizeof(its));
		its.it_value.tv_nsec = 50000000L;
		check(timerfd_settime(fd, 0, &its, NULL) == 0,
		      "arm 50ms before disarm");
		memset(&its, 0, sizeof(its));
		check(timerfd_settime(fd, 0, &its, NULL) == 0,
		      "disarm before expiry");
		ms(150);
		errno = 0;
		out = 0;
		check(read(fd, &out, sizeof(out)) == -1 && errno == EAGAIN,
		      "disarmed timer does not fire");
		close(fd);
	}

	/* --- re-arm after firing uses the new interval --- */
	{
		int fd = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);

		check(fd >= 0, "re-arm timerfd created");
		memset(&its, 0, sizeof(its));
		its.it_value.tv_nsec = 20000000L;
		check(timerfd_settime(fd, 0, &its, NULL) == 0,
		      "arm first 20ms one-shot");
		ms(120);
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 && out >= 1,
		      "first one-shot fired");
		memset(&its, 0, sizeof(its));
		its.it_value.tv_nsec = 30000000L;
		check(timerfd_settime(fd, 0, &its, NULL) == 0,
		      "re-arm with new 30ms one-shot");
		errno = 0;
		out = 0;
		check(read(fd, &out, sizeof(out)) == -1 && errno == EAGAIN,
		      "re-armed timer not expired yet");
		ms(150);
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 && out >= 1,
		      "re-armed timer fires with new interval");
		close(fd);
	}

	/* --- poll() readability at expiry --- */
	{
		int fd = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);
		struct pollfd p;

		check(fd >= 0, "poll timerfd created");
		p.fd = fd;
		p.events = POLLIN;
		p.revents = 0;
		memset(&its, 0, sizeof(its));
		its.it_value.tv_nsec = 30000000L;
		check(timerfd_settime(fd, 0, &its, NULL) == 0,
		      "arm 30ms for poll");
		check(poll(&p, 1, 1000) == 1 && (p.revents & POLLIN) != 0,
		      "poll reports timerfd readable at expiry");
		out = 0;
		check(read(fd, &out, sizeof(out)) == 8 && out >= 1,
		      "read after poll returns count");
		close(fd);
	}

	/* --- two independent timerfds --- */
	{
		int a = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);
		int b = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);

		check(a >= 0 && b >= 0, "two timerfds created");
		memset(&its, 0, sizeof(its));
		its.it_value.tv_nsec = 50000000L;
		check(timerfd_settime(a, 0, &its, NULL) == 0,
		      "arm only the first timerfd");
		ms(200);
		out = 0;
		check(read(a, &out, sizeof(out)) == 8 && out >= 1,
		      "armed timerfd fires");
		out = 0;
		errno = 0;
		check(read(b, &out, sizeof(out)) == -1 && errno == EAGAIN,
		      "unarmed timerfd is independent (EAGAIN)");
		close(a);
		close(b);
	}

	/* --- five independent timerfds --- */
	{
		static const long delays[5] = {
			20000000L, 30000000L, 40000000L,
			50000000L, 60000000L
		};
		int fds[5];
		int i, all, fired = 0;

		for (i = 0; i < 5; i++)
			fds[i] = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);
		all = 1;
		for (i = 0; i < 5; i++)
			if (fds[i] < 0)
				all = 0;
		check(all, "five timerfds created");
		if (all) {
			for (i = 0; i < 5; i++) {
				memset(&its, 0, sizeof(its));
				its.it_value.tv_nsec = delays[i];
				check(timerfd_settime(fds[i], 0, &its,
						      NULL) == 0,
				      "arm one of five timerfds");
			}
			ms(250);
			for (i = 0; i < 5; i++) {
				out = 0;
				if (read(fds[i], &out, sizeof(out)) == 8 &&
				    out >= 1)
					fired++;
			}
			check(fired == 5,
			      "five timerfds all fire independently");
			errno = 0;
			out = 0;
			check(read(fds[0], &out, sizeof(out)) == -1 &&
			      errno == EAGAIN,
			      "fired one-shot timerfd is quiet after read");
		}
		for (i = 0; i < 5; i++)
			if (fds[i] >= 0)
				close(fds[i]);
	}

	printf("1..%d\n", tests_run);
	printf("# %d/%d passed\n", tests_run - tests_failed, tests_run);
	return tests_failed ? 1 : 0;
}
