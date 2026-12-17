/*
 * test_runtime_eventfd.c - Phase 16 section 16.2.2 eventfd tests.
 * Build with qcc; run on QNX/QEMU. Exit code is the verdict.
 *
 * Scenarios: counter accumulation + EAGAIN, semaphore mode,
 * non-blocking empty read.
 *
 * Documented shim difference (libqnxcompat README): the fd is a
 * pipe read end with counter/semaphore rules applied by the
 * read/write interposers; the maximum counter is UINT64_MAX - 1.
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <stdint.h>
#include <unistd.h>

#include "qnxcompat/qnxcompat.h"
#include "runtime_harness.h"

static int wr(int fd, uint64_t v)
{
	return write(fd, &v, sizeof(v)) == (ssize_t)sizeof(v);
}

static int rd(int fd, uint64_t *v)
{
	return read(fd, v, sizeof(*v)) == (ssize_t)sizeof(*v);
}

static void test_counter(void)
{
	int fd;
	uint64_t v;

	fd = eventfd(0, EFD_NONBLOCK);
	RT_CHECK(fd >= 0, "eventfd_counter_create");
	if (fd < 0)
		return;
	RT_CHECK(wr(fd, 5), "eventfd_counter_write5");
	RT_CHECK(wr(fd, 3), "eventfd_counter_write3");
	RT_CHECK(rd(fd, &v) && v == 8, "eventfd_counter_accumulates_to_8");
	errno = 0;
	RT_CHECK(read(fd, &v, sizeof(v)) == -1 && errno == EAGAIN,
		 "eventfd_counter_empty_read_eagain");
	close(fd);
}

static void test_semaphore(void)
{
	int fd;
	uint64_t v;
	int i;
	int ok;

	fd = eventfd(0, EFD_SEMAPHORE | EFD_NONBLOCK);
	RT_CHECK(fd >= 0, "eventfd_semaphore_create");
	if (fd < 0)
		return;
	ok = 1;
	for (i = 0; i < 3; i++)
		ok = ok && wr(fd, 1);
	RT_CHECK(ok, "eventfd_semaphore_write1_x3");
	ok = 1;
	for (i = 0; i < 3; i++)
		if (!rd(fd, &v) || v != 1)
			ok = 0;
	RT_CHECK(ok, "eventfd_semaphore_each_read_is_1");
	errno = 0;
	RT_CHECK(read(fd, &v, sizeof(v)) == -1 && errno == EAGAIN,
		 "eventfd_semaphore_drained_eagain");
	close(fd);
}

static void test_nonblocking(void)
{
	int fd;
	uint64_t v;

	fd = eventfd(0, EFD_NONBLOCK);
	RT_CHECK(fd >= 0, "eventfd_nonblock_create");
	if (fd < 0)
		return;
	errno = 0;
	RT_CHECK(read(fd, &v, sizeof(v)) == -1 && errno == EAGAIN,
		 "eventfd_nonblock_empty_read_eagain");
	close(fd);
}

int main(void)
{
	test_counter();
	test_semaphore();
	test_nonblocking();
	return rt_summary("test_runtime_eventfd");
}
