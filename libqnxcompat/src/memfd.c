/*
 * memfd.c - memfd_create emulation (section 4.7).
 *
 * Algorithm (section 4.7.4): build a unique name
 * /qnxcompat-memfd-<pid>-<counter> from a per-process atomic
 * counter, shm_open() it with O_RDWR|O_CREAT|O_EXCL and mode 0600,
 * retry with a new counter on EEXIST, then shm_unlink() the name at
 * once and return the still-open fd. QNX removes the object when the
 * last fd/mmap reference goes away, which is the memfd_create
 * contract (section 4.7.2). MFD_CLOEXEC sets FD_CLOEXEC.
 * MFD_ALLOW_SEALING is accepted but not enforced (section 4.7.6);
 * MFD_HUGETLB and unknown flags give EINVAL. The name argument is
 * ignored (Linux uses it only for /proc display; QNX has none).
 * The fd is registered in the FD table (kind MEMFD, no cleanup
 * needed beyond the real close() done by the interposer).
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <sys/mman.h>
#include <sys/stat.h>

#include "internal/fd_table.h"
#include "qnxcompat/memfd.h"

#ifndef MFD_HUGETLB
#define MFD_HUGETLB 0x0004u
#endif

static unsigned long memfd_counter; /* per-process atomic counter (section 4.7.3) */

int memfd_create(const char *name, unsigned int flags)
{
	char objname[64];
	int fd = -1;
	int tries;

	(void)name; /* Linux uses it only for /proc display; QNX has none. */
	if (flags & ~(unsigned int)(MFD_CLOEXEC | MFD_ALLOW_SEALING)) {
		errno = EINVAL; /* includes MFD_HUGETLB: no silent fallback */
		return -1;
	}

	for (tries = 0; tries < 64; tries++) {
		unsigned long n = __sync_fetch_and_add(&memfd_counter, 1);

		snprintf(objname, sizeof(objname), "/qnxcompat-memfd-%ld-%lu",
			 (long)getpid(), n);
		fd = shm_open(objname, O_RDWR | O_CREAT | O_EXCL, 0600);
		if (fd >= 0)
			break;
		if (errno != EEXIST)
			return -1;
	}
	if (fd < 0) {
		errno = EEXIST;
		return -1;
	}

	/* Remove the name now; the object lives on through the fd. */
	if (shm_unlink(objname) < 0) {
		int saved = errno;
		close(fd);
		errno = saved;
		return -1;
	}

	if (flags & MFD_CLOEXEC) {
		int fdfl = fcntl(fd, F_GETFD, 0);

		if (fdfl < 0 || fcntl(fd, F_SETFD, fdfl | FD_CLOEXEC) < 0) {
			int saved = errno;
			close(fd);
			errno = saved;
			return -1;
		}
	}

	if (qnxcompat_fd_table_insert(fd, QNXCOMPAT_FD_MEMFD, NULL, NULL) < 0) {
		/* Registration failed; do not leak the fd. */
		int saved = errno;
		close(fd);
		errno = saved;
		return -1;
	}
	return fd;
}
