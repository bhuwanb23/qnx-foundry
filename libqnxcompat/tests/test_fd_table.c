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
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#include "qnxcompat/qnxcompat.h"
#include "internal/fd_table.h"

static int tests_run;
static int tests_failed;
static int dummy_state;
static int destroy_calls;
static void *destroy_seen;

#define THREAD_COUNT 4
#define THREAD_ITERS 200

static void dummy_destroy(void *state)
{
	destroy_calls++;
	destroy_seen = state;
}

static void *thread_worker(void *arg)
{
	int i;
	int slot = (int)(long)arg;

	(void)slot;
	for (i = 0; i < THREAD_ITERS; i++) {
		/* fd numbers are per-thread fake keys; real fds are not needed
		 * because the table only stores the mapping. */
		int fake_fd = 100000 + slot * 10000 + i;
		enum qnxcompat_fd_kind k;
		void *st;

		if (qnxcompat_fd_table_insert(fake_fd, QNXCOMPAT_FD_EPOLL,
					      &dummy_state, NULL) != 0)
			return (void *)1;
		if (qnxcompat_fd_table_get(fake_fd, &k, &st, NULL) != 0 ||
		    k != QNXCOMPAT_FD_EPOLL || st != &dummy_state)
			return (void *)1;
		if (qnxcompat_fd_table_remove(fake_fd) != 0)
			return (void *)1;
	}
	return NULL;
}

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

	/* --- direct table API (section 4.3.2) --- */
	{
		int fake_fd = 424242;
		enum qnxcompat_fd_kind k;
		void *st;
		qnxcompat_fd_destroy_fn df;
		long c0 = qnxcompat_fd_table_count();

		errno = 0;
		check(qnxcompat_fd_table_insert(-1, QNXCOMPAT_FD_EPOLL,
						&dummy_state, NULL) == -1 &&
		      errno == EINVAL, "insert negative fd gives EINVAL");
		errno = 0;
		check(qnxcompat_fd_table_insert(fake_fd, QNXCOMPAT_FD_NONE,
						&dummy_state, NULL) == -1 &&
		      errno == EINVAL, "insert kind NONE gives EINVAL");

		destroy_calls = 0;
		destroy_seen = NULL;
		check(qnxcompat_fd_table_insert(fake_fd, QNXCOMPAT_FD_EPOLL,
						&dummy_state,
						dummy_destroy) == 0,
		      "direct insert succeeds");
		check(qnxcompat_fd_table_count() == c0 + 1,
		      "direct insert grows count by one");

		errno = 0;
		check(qnxcompat_fd_table_insert(fake_fd, QNXCOMPAT_FD_EPOLL,
						&dummy_state, NULL) == -1 &&
		      errno == EEXIST, "duplicate insert gives EEXIST");

		check(qnxcompat_fd_table_get(fake_fd, &k, &st, &df) == 0 &&
		      k == QNXCOMPAT_FD_EPOLL && st == &dummy_state &&
		      df == dummy_destroy, "get returns kind, state, destroy");

		check(qnxcompat_fd_table_remove(fake_fd) == 0,
		      "direct remove succeeds");
		check(destroy_calls == 1 && destroy_seen == &dummy_state,
		      "remove runs destroy once with the state");
		check(qnxcompat_fd_table_count() == c0,
		      "remove restores the count");

		errno = 0;
		check(qnxcompat_fd_table_remove(fake_fd) == -1 &&
		      errno == ENOENT, "second remove gives ENOENT");
		errno = 0;
		check(qnxcompat_fd_table_get(fake_fd, NULL, NULL, NULL) == -1 &&
		      errno == ENOENT, "get after remove gives ENOENT");
	}

	/* --- concurrency (section 4.3.2 thread-safety) --- */
	{
		pthread_t th[THREAD_COUNT];
		int t, ok = 1;
		long c0 = qnxcompat_fd_table_count();

		for (t = 0; t < THREAD_COUNT; t++)
			if (pthread_create(&th[t], NULL, thread_worker,
					   (void *)(long)t) != 0)
				ok = 0;
		for (t = 0; t < THREAD_COUNT; t++) {
			void *ret = NULL;
			pthread_join(th[t], &ret);
			if (ret != NULL)
				ok = 0;
		}
		check(ok, "4 threads insert/get/remove without error");
		check(qnxcompat_fd_table_count() == c0,
		      "thread test leaves no leak");
	}

	printf("1..%d\n", tests_run);
	printf("# %d/%d passed\n", tests_run - tests_failed, tests_run);
	return tests_failed ? 1 : 0;
}
