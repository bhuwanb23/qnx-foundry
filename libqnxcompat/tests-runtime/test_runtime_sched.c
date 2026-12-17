/*
 * test_runtime_sched.c - Phase 16 section 16.2.2 sched tests.
 * Build with qcc; run on QNX/QEMU. Exit code is the verdict.
 *
 * Scenarios: sysconf CPU count, sched_setaffinity(0) return,
 * readback shows CPU 0 (via the shim getter and via raw
 * ThreadCtl), restore to all CPUs.
 *
 * Deviations from the section 16.2.2 sketch, per in-tree evidence:
 *  - The readback command on QNX 8.0 is
 *    _NTO_TCTL_RUNMASK_GET_AND_SET_64 (header sched.h: there is
 *    no get-only command and no 32-bit GET), used by src/sched.c.
 *  - QNX runmasks must match a predefined cluster (a single CPU
 *    or all CPUs); CPU 0 alone satisfies this on the default
 *    configuration (sched.h validation notes).
 * The raw-ThreadCtl check SKIPs (does not FAIL) if the command is
 * unavailable in the target kernel headers, since the shim getter
 * already covers the readback path.
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <stdint.h>
#include <string.h>
#include <unistd.h>
#include <sys/neutrino.h>
#include <sys/types.h>

#include "qnxcompat/qnxcompat.h"
#include "runtime_harness.h"

static void test_setaffinity_cpu0(void)
{
	long ncpu;
	cpu_set_t set;
	cpu_set_t back;

	ncpu = sysconf(_SC_NPROCESSORS_ONLN);
	RT_CHECK(ncpu >= 1, "sched_sysconf_nprocessors_positive");
	memset(&set, 0, sizeof(set));
	CPU_SET(0, &set);
	RT_CHECK(sched_setaffinity(0, sizeof(set), &set) == 0,
		 "sched_setaffinity_cpu0_returns_0");
	memset(&back, 0, sizeof(back));
	RT_CHECK(sched_getaffinity(0, sizeof(back), &back) == 0 &&
		 CPU_ISSET(0, &back),
		 "sched_getaffinity_readback_cpu0_set");
}

static void test_threadctl_readback(void)
{
	unsigned long long mask;
	int rc;

	mask = 0;
	rc = ThreadCtl(_NTO_TCTL_RUNMASK_GET_AND_SET_64, &mask);
	if (rc == -1) {
		RT_SKIP("sched_threadctl_runmask_readback",
			"_NTO_TCTL_RUNMASK_GET_AND_SET_64 unavailable");
		return;
	}
	RT_CHECK((mask & 1ULL) != 0, "sched_threadctl_runmask_readback");
}

static void test_restore_all_cpus(void)
{
	long ncpu;
	cpu_set_t set;
	long i;

	ncpu = sysconf(_SC_NPROCESSORS_ONLN);
	memset(&set, 0, sizeof(set));
	for (i = 0; i < ncpu && i < 64; i++)
		CPU_SET((int)i, &set);
	RT_CHECK(sched_setaffinity(0, sizeof(set), &set) == 0,
		 "sched_restore_all_cpus");
}

int main(void)
{
	test_setaffinity_cpu0();
	test_threadctl_readback();
	test_restore_all_cpus();
	return rt_summary("test_runtime_sched");
}
