/*
 * sched.h - CPU affinity declarations (Phase 4, sections 4.9, 4.10).
 *
 * On non-QNX hosts: transparent passthrough to native <sched.h>.
 * On QNX: declarations use a Linux-sized cpu_set_t (128 bytes, 1024
 * bits). QNX 8.0 has no get-only runmask command and no 32-bit
 * _NTO_TCTL_RUNMASK_GET; src/sched.c uses _NTO_TCTL_RUNMASK (64-bit
 * runmask value cast to void *) to set and
 * _NTO_TCTL_RUNMASK_GET_AND_SET_64 (input 0 = no change) to get.
 *
 * PID mapping (section 4.9.4): only pid == 0 and pid == getpid()
 * are supported. Other pids return EPERM. ThreadCtl() can only
 * change the calling thread, so pid == getpid() also changes the
 * calling thread (from the main thread, that is the process main
 * thread).
 *
 * Validation (section 4.9.7): cpusetsize must be at least
 * sizeof(cpu_set_t); a NULL mask returns EFAULT; a mask with no bit
 * set, a bit >= 64, or a bit >= the configured CPU count returns
 * EINVAL (no silent wrong result). QNX requires a runmask to match
 * a predefined cluster (all CPUs or one CPU by default); another
 * subset returns EINVAL from the kernel. The plan's 32-bit
 * conversion (section 4.9.5) is wrong for QNX 8.0; 64 bits are used.
 * Self-contained: include this header alone is enough.
 */
#ifndef QNXCOMPAT_SCHED_H
#define QNXCOMPAT_SCHED_H

#ifndef __QNX__
#include <sched.h>
#else /* __QNX__ */

#include <sys/types.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifndef CPU_SETSIZE
#define CPU_SETSIZE 1024
typedef struct {
	unsigned long __bits[CPU_SETSIZE / (8 * sizeof(unsigned long))];
} cpu_set_t;
#define CPU_ZERO(set) \
	do { size_t _i; for (_i = 0; _i < sizeof(*(set)) / sizeof((set)->__bits[0]); _i++) (set)->__bits[_i] = 0; } while (0)
#define CPU_SET(cpu, set) \
	((set)->__bits[(cpu) / (8 * sizeof(unsigned long))] |= \
	 (1UL << ((cpu) % (8 * sizeof(unsigned long)))))
#define CPU_CLR(cpu, set) \
	((set)->__bits[(cpu) / (8 * sizeof(unsigned long))] &= \
	 ~(1UL << ((cpu) % (8 * sizeof(unsigned long)))))
#define CPU_ISSET(cpu, set) \
	(((set)->__bits[(cpu) / (8 * sizeof(unsigned long))] >> \
	  ((cpu) % (8 * sizeof(unsigned long)))) & 1UL)
#endif

/*
 * sched_setaffinity - restrict a thread to a set of CPUs.
 * Parameters:
 *   pid        - 0 (calling thread) or getpid(); other pids give
 *                EPERM.
 *   cpusetsize - must be at least sizeof(cpu_set_t).
 *   mask       - CPU set; must have at least one bit set, only bits
 *                below the configured CPU count and below 64, and
 *                must match a QNX cluster (all CPUs or one CPU).
 * Returns 0 on success, or -1 on error (errno set: EPERM for an
 * unsupported pid, EFAULT for a NULL mask, EINVAL for small
 * cpusetsize, an empty mask, an invalid CPU bit, or a mask that is
 * not a QNX cluster, or the ThreadCtl() error).
 * Known differences: pid is limited to 0/getpid(); pid == getpid()
 * changes the calling thread; QNX clusters restrict masks.
 * Example: cpu_set_t set; CPU_ZERO(&set); CPU_SET(0, &set);
 *          sched_setaffinity(0, sizeof(set), &set);
 */
int sched_setaffinity(pid_t pid, size_t cpusetsize, const cpu_set_t *mask);

/*
 * sched_getaffinity - read the CPU set of a thread.
 * Parameters:
 *   pid        - 0 (calling thread) or getpid(); other pids give
 *                EPERM.
 *   cpusetsize - must be at least sizeof(cpu_set_t).
 *   mask       - output CPU set (zeroed, then the current CPUs set).
 * Returns 0 on success, or -1 on error (errno set: EPERM for an
 * unsupported pid, EFAULT for a NULL mask, EINVAL for small
 * cpusetsize, or the ThreadCtl() error).
 * Known differences: pid is limited to 0/getpid(); pid == getpid()
 * reads the calling thread; QNX runmask is 64 bits.
 * Example: cpu_set_t set; if (sched_getaffinity(0, sizeof(set),
 *          &set) == 0 && CPU_ISSET(0, &set)) ...
 */
int sched_getaffinity(pid_t pid, size_t cpusetsize, cpu_set_t *mask);

#ifdef __cplusplus
}
#endif

#endif /* __QNX__ */
#endif /* QNXCOMPAT_SCHED_H */
