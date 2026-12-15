/*
 * sched.h - CPU affinity declarations (Phase 4, sections 4.9, 4.10).
 *
 * On non-QNX hosts: transparent passthrough to native <sched.h>.
 * On QNX: declarations use a Linux-sized cpu_set_t (128 bytes, 1024
 * bits). The QNX mapping uses ThreadCtl runmask (64-bit); the plan's
 * 32-bit _NTO_TCTL_RUNMASK_GET does not exist on QNX 8.0 - the
 * emulation uses _NTO_TCTL_RUNMASK_GET_AND_SET_64. See fd_table docs.
 * STATUS: declarations only in this step; implementation lands in
 * the sched sub-phase. Only pid==0 / pid==getpid() are supported
 * there; other pids return EPERM (no silent failure).
 *
 * Fidelity (section 4.2.2): sched_setaffinity must restrict the
 * calling thread to the mask; sched_getaffinity must return the
 * current mask. QNX runmask has 64 bits. A mask with a bit above
 * bit 63 set, or an empty mask, returns EINVAL (no silent wrong
 * result). cpusetsize smaller than the bytes needed for the mask
 * also returns EINVAL. The plan's 32-bit conversion (section
 * 4.9.5) is wrong for QNX 8.0; the emulation uses 64 bits.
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
#define CPU_ISSET(cpu, set) \
	(((set)->__bits[(cpu) / (8 * sizeof(unsigned long))] >> \
	  ((cpu) % (8 * sizeof(unsigned long)))) & 1UL)
#endif

int sched_setaffinity(pid_t pid, size_t cpusetsize, const cpu_set_t *mask);
int sched_getaffinity(pid_t pid, size_t cpusetsize, cpu_set_t *mask);

#ifdef __cplusplus
}
#endif

#endif /* __QNX__ */
#endif /* QNXCOMPAT_SCHED_H */
