/*
 * test_memfd.c - TAP tests for memfd_create (section 4.7 / 4.12.6).
 * Build with qcc; run on QNX/QEMU. Exit code 0 means all pass.
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <sys/mman.h>
#include <sys/stat.h>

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
	int fd;
	struct stat st;
	char *mem;
	size_t size = 1024 * 1024; /* 1 MiB */
	int i;
	int fds[10];
	int ok;
	int fd2;

	printf("TAP version 13\n");

	check(MFD_CLOEXEC == 0x0001u && MFD_ALLOW_SEALING == 0x0002u &&
	      MFD_HUGETLB == 0x0004u,
	      "memfd constants match Linux values");

	fd = memfd_create("test-memfd", 0);
	check(fd >= 0, "memfd_create succeeds");

	/* Anonymity: the temporary shm name must be gone from /dev/shmem. */
	{
		DIR *d = opendir("/dev/shmem");
		struct dirent *de;
		int found = 0;

		if (d) {
			while ((de = readdir(d)) != NULL) {
				if (strncmp(de->d_name, "qnxcompat-memfd-",
					    strlen("qnxcompat-memfd-")) == 0)
					found = 1;
			}
			closedir(d);
		}
		check(d != NULL && !found,
		      "no named shm entry remains (anonymous memfd)");
	}
	/* The implementation name for the first memfd cannot be reopened. */
	{
		char path[64];

		snprintf(path, sizeof(path), "/qnxcompat-memfd-%ld-0",
			 (long)getpid());
		errno = 0;
		check(shm_open(path, O_RDWR, 0) == -1 && errno == ENOENT,
		      "memfd name cannot be reopened by shm_open");
	}

	check(ftruncate(fd, (off_t)size) == 0, "ftruncate to 1MiB");
	check(fstat(fd, &st) == 0 && st.st_size == (off_t)size,
	      "fstat size matches ftruncate");
	{
		int fdfl = fcntl(fd, F_GETFD, 0);

		check(fdfl >= 0 && (fdfl & FD_CLOEXEC) == 0,
		      "memfd without MFD_CLOEXEC leaves FD_CLOEXEC clear");
	}

	mem = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	check(mem != MAP_FAILED, "mmap MAP_SHARED succeeds");
	if (mem != MAP_FAILED) {
		int okpat = 1;

		for (i = 0; i < (int)size; i++)
			mem[i] = (char)(i & 0xff);
		for (i = 0; i < (int)size; i++)
			if (mem[i] != (char)(i & 0xff))
				okpat = 0;
		check(okpat, "1 MiB pattern written and re-read through mmap");
		/* second mapping sees the same backing bytes */
		{
			char *mem2 = mmap(NULL, size, PROT_READ,
					  MAP_SHARED, fd, 0);
			int ok2 = (mem2 != MAP_FAILED);

			if (ok2) {
				for (i = 0; i < (int)size; i++)
					if (mem2[i] != (char)(i & 0xff))
						ok2 = 0;
			}
			check(ok2, "second mmap sees same backing memory");
			if (mem2 != MAP_FAILED)
				munmap(mem2, size);
		}
		munmap(mem, size);
	}

	/* read/write/lseek path */
	check(lseek(fd, 0, SEEK_SET) == 0, "lseek to start");
	{
		char wbuf[8] = "qnxcomp";
		char rbuf[8] = {0};
		check(write(fd, wbuf, 7) == 7, "write 7 bytes");
		check(lseek(fd, 0, SEEK_SET) == 0 &&
		      read(fd, rbuf, 7) == 7 &&
		      memcmp(rbuf, wbuf, 7) == 0,
		      "read back what was written");
	}

	/* MFD_CLOEXEC */
	fd2 = memfd_create("test-cloexec", MFD_CLOEXEC);
	check(fd2 >= 0, "memfd_create MFD_CLOEXEC succeeds");
	if (fd2 >= 0) {
		int fdfl = fcntl(fd2, F_GETFD, 0);
		check((fdfl & FD_CLOEXEC) != 0, "FD_CLOEXEC is set");
		check(close(fd2) == 0, "close of cloexec memfd succeeds");
		/* Nothing opens a new fd in between, so the number stays closed. */
		errno = 0;
		check(close(fd2) == -1 && errno == EBADF,
		      "double close fails EBADF (real close path)");
	}

	/* MFD_HUGETLB must be rejected, not silently ignored */
	errno = 0;
	check(memfd_create("test-huge", MFD_HUGETLB) == -1 && errno == EINVAL,
	      "MFD_HUGETLB rejected with EINVAL");
	errno = 0;
	check(memfd_create("test-bad", 0x8000u) == -1 && errno == EINVAL,
	      "unknown flag rejected with EINVAL");

	/* MFD_ALLOW_SEALING accepted (documented: not enforced) */
	fd2 = memfd_create("test-seal", MFD_ALLOW_SEALING);
	check(fd2 >= 0, "MFD_ALLOW_SEALING accepted (not enforced)");
	if (fd2 >= 0)
		close(fd2);

	/* 10 independent memfds */
	ok = 1;
	for (i = 0; i < 10; i++) {
		fds[i] = memfd_create("multi", 0);
		if (fds[i] < 0)
			ok = 0;
	}
	check(ok, "10 memfds created at once");
	ok = 1;
	for (i = 0; i < 10; i++) {
		if (ftruncate(fds[i], (off_t)(i + 1) * 4096) != 0)
			ok = 0;
	}
	for (i = 0; i < 10; i++) {
		if (fstat(fds[i], &st) != 0 ||
		    st.st_size != (off_t)(i + 1) * 4096)
			ok = 0;
	}
	check(ok, "10 memfds keep independent sizes");
	for (i = 0; i < 10; i++)
		close(fds[i]);

	/* Close is final: the number is dead and the object is gone. */
	check(close(fd) == 0, "close of main memfd succeeds");
	errno = 0;
	check(fstat(fd, &st) == -1 && errno == EBADF,
	      "fstat after close gives EBADF (no reopen)");
	errno = 0;
	check(close(fd) == -1 && errno == EBADF,
	      "second close of main memfd gives EBADF");

	printf("1..%d\n", tests_run);
	printf("# %d/%d passed\n", tests_run - tests_failed, tests_run);
	return tests_failed ? 1 : 0;
}
