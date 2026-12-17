/*
 * test_runtime_memfd.c - Phase 16 section 16.2.2 memfd tests.
 * Build with qcc; run on QNX/QEMU. Exit code is the verdict.
 *
 * Scenarios: basic read/write, ftruncate, mmap MAP_SHARED
 * visibility, fstat; anonymity (no /dev/shmem entry); fork
 * inheritance of the fd.
 *
 * Documented shim difference (libqnxcompat README / memfd.h):
 * the backing object is shm_open()ed and immediately
 * shm_unlink()ed at creation, hence the anonymity assertions.
 * MFD_ALLOW_SEALING is accepted but not enforced; MFD_HUGETLB
 * returns EINVAL (not exercised here - covered by tests/).
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

#include "qnxcompat/qnxcompat.h"
#include "runtime_harness.h"

static const char pattern[] = "foundry-rt-pattern-0123456789";

static void test_basic(void)
{
	int fd;
	char buf[64];
	struct stat st;
	char *map;

	fd = memfd_create("rt-basic", 0);
	RT_CHECK(fd >= 0, "memfd_basic_create");
	if (fd < 0)
		return;
	RT_CHECK(write(fd, pattern, sizeof(pattern) - 1) ==
		 (ssize_t)(sizeof(pattern) - 1), "memfd_basic_write");
	RT_CHECK(lseek(fd, 0, SEEK_SET) == 0, "memfd_basic_seek0");
	memset(buf, 0, sizeof(buf));
	RT_CHECK(read(fd, buf, sizeof(pattern) - 1) ==
		 (ssize_t)(sizeof(pattern) - 1) &&
		 memcmp(buf, pattern, sizeof(pattern) - 1) == 0,
		 "memfd_basic_readback_identical");
	RT_CHECK(ftruncate(fd, 4096) == 0, "memfd_basic_ftruncate");
	RT_CHECK(fstat(fd, &st) == 0 && st.st_size == 4096,
		 "memfd_basic_fstat_size");
	map = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	RT_CHECK(map != MAP_FAILED, "memfd_basic_mmap_shared");
	if (map != MAP_FAILED) {
		char c;
		map[0] = 'Z';
		RT_CHECK(pread(fd, &c, 1, 0) == 1 && c == 'Z',
			 "memfd_basic_mmap_write_visible_via_read");
		munmap(map, 4096);
	}
	close(fd);
}

static void test_anonymous(void)
{
	int fd;
	DIR *d;
	struct dirent *de;
	int found;
	int open_failed;

	fd = memfd_create("rt-anon-probe", 0);
	RT_CHECK(fd >= 0, "memfd_anonymous_create");
	if (fd < 0)
		return;
	d = opendir("/dev/shmem");
	if (d == NULL) {
		RT_SKIP("memfd_anonymous_no_shmem_entry",
			"/dev/shmem not present on this target");
	} else {
		found = 0;
		while ((de = readdir(d)) != NULL)
			if (strstr(de->d_name, "rt-anon-probe") != NULL)
				found = 1;
		closedir(d);
		RT_CHECK(!found, "memfd_anonymous_no_shmem_entry");
	}
	open_failed = open("/dev/shmem/rt-anon-probe", O_RDONLY) < 0;
	RT_CHECK(open_failed, "memfd_anonymous_open_by_name_fails");
	close(fd);
}

static void test_fork_inheritance(void)
{
	int fd;
	pid_t pid;
	int status;

	fd = memfd_create("rt-fork", 0);
	RT_CHECK(fd >= 0, "memfd_fork_create");
	if (fd < 0)
		return;
	write(fd, pattern, sizeof(pattern) - 1);
	pid = fork();
	if (pid == 0) {
		char buf[64];
		int ok;
		memset(buf, 0, sizeof(buf));
		lseek(fd, 0, SEEK_SET);
		ok = read(fd, buf, sizeof(pattern) - 1) ==
		     (ssize_t)(sizeof(pattern) - 1) &&
		     memcmp(buf, pattern, sizeof(pattern) - 1) == 0;
		_exit(ok ? 0 : 1);
	}
	RT_CHECK(pid > 0, "memfd_fork_child_created");
	if (pid > 0) {
		status = 0;
		waitpid(pid, &status, 0);
		RT_CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0,
			 "memfd_fork_child_reads_pattern");
	}
	close(fd);
}

int main(void)
{
	test_basic();
	test_anonymous();
	test_fork_inheritance();
	return rt_summary("test_runtime_memfd");
}
