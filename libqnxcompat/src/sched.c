/*
 * sched.c - sched_setaffinity / sched_getaffinity emulation
 * (section 4.9, fidelity per section 4.2.2).
 *
 * QNX 8.0 facts (checked against the QNX docs):
 *  - ThreadCtl() changes only the calling thread's affinity.
 *  - _NTO_TCTL_RUNMASK sets the runmask. Its data argument is a
 *    uint64_t runmask value cast to void *, not a pointer.
 *  - There is no get-only command. _NTO_TCTL_RUNMASK_GET_AND_SET_64
 *    takes a pointer to uint64_t: on input it is the new runmask
 *    (0 means "do not change"), on return it holds the previous
 *    runmask.
 *  - The runmask must match a cluster (all processors, or one
 *    processor, by default); the kernel returns EINVAL if no cluster
 *    matches.
 *  - The plan's 32-bit _NTO_TCTL_RUNMASK_GET does not exist on QNX
 *    8.0, so this file uses the 64-bit forms (section 4.2.2 wins
 *    over the 32-bit text in section 4.9.5).
 *
 * cpu_set_t is Linux-sized (1024 bits, 128 bytes). Only bits 0..63
 * map to a QNX runmask. A mask with a bit >= 64, a bit >= number
 * of configured CPUs, or no bit set returns EINVAL. cpusetsize must
 * be at least sizeof(cpu_set_t). A NULL mask returns EFAULT.
 *
 * pid mapping (section 4.9.4): pid == 0 or pid == getpid() act on
 * the calling thread. Other pids return EPERM. ThreadCtl() can only
 * change the calling thread, so pid == getpid() also changes the
 * calling thread; from the main thread that is the process main
 * thread.
 *
 * Non-QNX hosts: this file compiles as an empty stub because the
 * emulation uses QNX-native ThreadCtl APIs and Linux has native
 * sched_setaffinity/sched_getaffinity.
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#ifdef __QNX__

#include <errno.h>
#include <stdint.h>
#include <string.h>
#include <unistd.h>
#include <sys/neutrino.h>
#include <sys/types.h>

#include "qnxcompat/sched.h"

static int pid_supported(pid_t pid)
{
	return pid == 0 || pid == getpid();
}

static int mask_to_runmask(const cpu_set_t *mask, uint64_t *out)
{
	uint64_t runmask = 0;
	long conf;
	int cpu, nset = 0;

	conf = sysconf(_SC_NPROCESSORS_CONF);
	if (conf <= 0)
		conf = 64; /* unknown count: allow any representable CPU */
	if (conf > 64)
		conf = 64; /* QNX runmask has 64 bits */

	for (cpu = 0; cpu < CPU_SETSIZE; cpu++) {
		if (!CPU_ISSET(cpu, mask))
			continue;
		if (cpu >= (int)conf) {
			errno = EINVAL;
			return -1;
		}
		runmask |= (uint64_t)1 << cpu;
		nset++;
	}
	if (nset == 0) {
		errno = EINVAL;
		return -1;
	}
	*out = runmask;
	return 0;
}

int sched_setaffinity(pid_t pid, size_t cpusetsize, const cpu_set_t *mask)
{
	uint64_t runmask;

	if (!pid_supported(pid)) {
		errno = EPERM;
		return -1;
	}
	if (!mask) {
		errno = EFAULT;
		return -1;
	}
	if (cpusetsize < sizeof(cpu_set_t)) {
		errno = EINVAL;
		return -1;
	}
	if (mask_to_runmask(mask, &runmask) < 0)
		return -1;
	if (ThreadCtl(_NTO_TCTL_RUNMASK, (void *)(uintptr_t)runmask) == -1)
		return -1;
	return 0;
}

int sched_getaffinity(pid_t pid, size_t cpusetsize, cpu_set_t *mask)
{
	uint64_t runmask = 0;
	int cpu;

	if (!pid_supported(pid)) {
		errno = EPERM;
		return -1;
	}
	if (!mask) {
		errno = EFAULT;
		return -1;
	}
	if (cpusetsize < sizeof(cpu_set_t)) {
		errno = EINVAL;
		return -1;
	}
	/* runmask 0 on input means: return the current mask, do not
	 * change it (_NTO_TCTL_RUNMASK_GET_AND_SET_64). */
	if (ThreadCtl(_NTO_TCTL_RUNMASK_GET_AND_SET_64, &runmask) == -1)
		return -1;

	/* Zero the caller's full buffer size, as Linux does. */
	memset(mask, 0, cpusetsize);
	for (cpu = 0; cpu < 64; cpu++) {
		if ((runmask >> cpu) & 1ULL)
			CPU_SET(cpu, mask);
	}
	return 0;
}

#else /* !__QNX__ */

typedef int qnxcompat_sched_host_stub;

#endif /* __QNX__ */
