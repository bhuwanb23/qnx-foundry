/*
 * test_fd_table.c - TAP tests for the section 4.3 FD state table and
 * the close() interposer. Uses memfd_create as the registered kind and
 * a plain pipe fd as the non-registered control case. The internal
 * header is used on purpose: this test proves table accounting and
 * that close() on a registered fd removes its entry (no leak).
 * Build with qcc; run on QNX/QEMU. Exit code 0 means all pass.
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <stdio.h>
#include <unistd.h>

#include "qnxcompat/qnxcompat.h"
#include "internal/fd_table.h"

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
	long before, after;
	int fd, pfd[2];
	enum qnxcompat_fd_kind kind;

	printf("TAP version 13\n");

	before = qnxcompat_fd_table_count();
	check(before == 0, "table starts empty");

	fd = memfd_create("table-test", 0);
	check(fd >= 0, "memfd_create for table test");
	check(qnxcompat_fd_table_count() == before + 1,
	      "create registers one entry");

	kind = QNXCOMPAT_FD_NONE;
	check(qnxcompat_fd_table_get(fd, &kind, NULL, NULL) == 0 &&
	      kind == QNXCOMPAT_FD_MEMFD,
	      "lookup returns MEMFD kind");

	check(close(fd) == 0, "close() on registered fd succeeds");
	after = qnxcompat_fd_table_count();
	check(after == before, "close interposer removes the entry (no leak)");

	errno = 0;
	check(qnxcompat_fd_table_get(fd, &kind, NULL, NULL) == -1 &&
	      errno == ENOENT,
	      "lookup after close gives ENOENT");

	/* Non-registered fd: table untouched, real close still runs. */
	check(pipe(pfd) == 0, "pipe for control case");
	check(close(pfd[0]) == 0, "close() on plain fd succeeds");
	check(qnxcompat_fd_table_count() == before,
	      "plain close leaves table unchanged");
	close(pfd[1]);

	/* Double close must fail through the real close. */
	fd = memfd_create("table-test2", 0);
	check(fd >= 0 && close(fd) == 0, "second cycle create+close");
	errno = 0;
	check(close(fd) == -1 && errno == EBADF,
	      "second close fails EBADF");

	printf("1..%d\n", tests_run);
	printf("# %d/%d passed\n", tests_run - tests_failed, tests_run);
	return tests_failed ? 1 : 0;
}
