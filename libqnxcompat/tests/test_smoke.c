/*
 * test_smoke.c - minimal link-and-include smoke test (section 4.15).
 *
 * Proves the two public entry points a shim-mode application uses:
 * <qnxcompat/api.h> (the single include foundry port adds) and
 * <qnxcompat/qnxcompat.h>, linked against libqnxcompat.a. Exercises
 * one call per API group so a link error or a broken umbrella
 * header fails here first. Build with qcc; run on QNX/QEMU.
 * Exit code 0 means all pass.
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <sys/mman.h>

#include <qnxcompat/api.h>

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
	const char *version = qnxcompat_version();
	unsigned char bytes[16];
	uint64_t value = 0;
	int epfd, efd, tfd, mfd;

	printf("TAP version 13\n");

	check(version != NULL && version[0] != '\0',
	      "qnxcompat_version returns a version string");
	check(getrandom(bytes, sizeof(bytes), 0) ==
	      (ssize_t)sizeof(bytes),
	      "getrandom via api.h fills a buffer");

	epfd = epoll_create1(0);
	check(epfd >= 0, "epoll_create1 via api.h");
	if (epfd >= 0)
		check(close(epfd) == 0, "close epoll fd");

	efd = eventfd(0, EFD_NONBLOCK);
	check(efd >= 0, "eventfd via api.h");
	if (efd >= 0) {
		uint64_t one = 1;

		check(write(efd, &one, sizeof(one)) == 8 &&
		      read(efd, &value, sizeof(value)) == 8 && value == 1,
		      "eventfd write/read round trip");
		close(efd);
	}

	tfd = timerfd_create(CLOCK_MONOTONIC, 0);
	check(tfd >= 0, "timerfd_create via api.h");
	if (tfd >= 0)
		close(tfd);

	mfd = memfd_create("smoke", 0);
	check(mfd >= 0 && ftruncate(mfd, 4096) == 0,
	      "memfd_create + ftruncate via api.h");
	if (mfd >= 0) {
		void *mem = mmap(NULL, 4096, PROT_READ | PROT_WRITE,
				 MAP_SHARED, mfd, 0);

		check(mem != MAP_FAILED, "mmap of memfd succeeds");
		if (mem != MAP_FAILED)
			munmap(mem, 4096);
		close(mfd);
	}

	printf("1..%d\n", tests_run);
	printf("# %d/%d passed\n", tests_run - tests_failed, tests_run);
	return tests_failed ? 1 : 0;
}
