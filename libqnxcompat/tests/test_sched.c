/*
 * test_sched.c - TAP tests for sched_setaffinity / sched_getaffinity
 * emulation (sections 4.9 and 4.12.9).
 * Build with qcc; run on QNX/QEMU. Exit code is the verdict.
 *
 * Covers: default affinity is all configured CPUs, set CPU 0 only
 * and get it back, set/get with pid == getpid(), restore all CPUs,
 * invalid CPU beyond system count, bits above 63, empty mask, NULL
 * mask, small cpusetsize, other pid EPERM, and worker-thread
 * isolation.
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <pthread.h>
#include <stdio.h>
#include <unistd.h>
#include <sys/types.h>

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

static int ncpu_conf(void)
{
	long n = sysconf(_SC_NPROCESSORS_CONF);

	if (n < 1)
		return 1;
	if (n > 64)
		return 64; /* QNX runmask has 64 bits */
	return (int)n;
}

static void fill_all(cpu_set_t *set)
{
	int cpu, n = ncpu_conf();

	CPU_ZERO(set);
	for (cpu = 0; cpu < n; cpu++)
		CPU_SET(cpu, set);
}

static int mask_equal(const cpu_set_t *a, const cpu_set_t *b)
{
	int cpu;

	for (cpu = 0; cpu < CPU_SETSIZE; cpu++)
		if (CPU_ISSET(cpu, a) != CPU_ISSET(cpu, b))
			return 0;
	return 1;
}

static int mask_count(const cpu_set_t *a)
{
	int cpu, n = 0;

	for (cpu = 0; cpu < CPU_SETSIZE; cpu++)
		if (CPU_ISSET(cpu, a))
			n++;
	return n;
}

struct worker_arg {
	int ok;
	cpu_set_t got;
};

static void *affinity_worker(void *arg)
{
	struct worker_arg *w = (struct worker_arg *)arg;
	cpu_set_t set;

	CPU_ZERO(&set);
	CPU_SET(0, &set);
	w->ok = 1;
	if (sched_setaffinity(0, sizeof(set), &set) != 0)
		w->ok = 0;
	CPU_ZERO(&w->got);
	if (sched_getaffinity(0, sizeof(w->got), &w->got) != 0)
		w->ok = 0;
	return NULL;
}

int main(void)
{
	cpu_set_t all, set, got;
	int ncpu;
	pid_t other;

	printf("TAP version 13\n");

	check(sizeof(cpu_set_t) == 128 && CPU_SETSIZE == 1024,
	      "cpu_set_t matches Linux size and bit count");
	{
		cpu_set_t tmp;

		CPU_ZERO(&tmp);
		CPU_SET(3, &tmp);
		CPU_CLR(3, &tmp);
		check(!CPU_ISSET(3, &tmp), "CPU_CLR clears a bit");
	}

	ncpu = ncpu_conf();
	fill_all(&all);
	check(ncpu >= 1 && mask_count(&all) == ncpu,
	      "configured CPU count from sysconf");

	/* Get default without setting: all configured CPUs. */
	CPU_ZERO(&got);
	check(sched_getaffinity(0, sizeof(got), &got) == 0 &&
	      mask_equal(&got, &all),
	      "getaffinity default is all configured CPUs");

	/* pid == getpid() is supported. */
	CPU_ZERO(&got);
	check(sched_getaffinity(getpid(), sizeof(got), &got) == 0 &&
	      mask_equal(&got, &all),
	      "getaffinity(getpid()) returns the same mask");

	/* Set CPU 0 only, then get it back. */
	CPU_ZERO(&set);
	CPU_SET(0, &set);
	errno = 0;
	check(sched_setaffinity(0, sizeof(set), &set) == 0,
	      "setaffinity to CPU 0 only succeeds");
	CPU_ZERO(&got);
	check(sched_getaffinity(0, sizeof(got), &got) == 0 &&
	      CPU_ISSET(0, &got) && mask_count(&got) == 1,
	      "getaffinity returns CPU 0 only");

	/* setaffinity(getpid()) with the CPU 0 mask succeeds. */
	check(sched_setaffinity(getpid(), sizeof(set), &set) == 0,
	      "setaffinity(getpid()) succeeds");

	/* Restore all CPUs. */
	check(sched_setaffinity(0, sizeof(all), &all) == 0,
	      "setaffinity back to all configured CPUs succeeds");
	CPU_ZERO(&got);
	check(sched_getaffinity(0, sizeof(got), &got) == 0 &&
	      mask_equal(&got, &all),
	      "getaffinity returns all CPUs after restore");

	/* Invalid CPU beyond configured count (or bit 64 when 64 CPUs). */
	{
		int bad = ncpu;

		CPU_ZERO(&set);
		CPU_SET(bad, &set);
		errno = 0;
		check(sched_setaffinity(0, sizeof(set), &set) == -1 &&
		      errno == EINVAL,
		      "setaffinity with CPU beyond system count gives EINVAL");
	}

	/* Bits above 63 cannot map to a QNX runmask. */
	CPU_ZERO(&set);
	CPU_SET(64, &set);
	errno = 0;
	check(sched_setaffinity(0, sizeof(set), &set) == -1 &&
	      errno == EINVAL,
	      "setaffinity with bit 64 gives EINVAL");
	CPU_ZERO(&set);
	CPU_SET(1000, &set);
	errno = 0;
	check(sched_setaffinity(0, sizeof(set), &set) == -1 &&
	      errno == EINVAL,
	      "setaffinity with bit 1000 gives EINVAL");

	/* Empty mask. */
	CPU_ZERO(&set);
	errno = 0;
	check(sched_setaffinity(0, sizeof(set), &set) == -1 &&
	      errno == EINVAL,
	      "setaffinity with empty mask gives EINVAL");

	/* NULL mask. */
	errno = 0;
	check(sched_setaffinity(0, sizeof(cpu_set_t), NULL) == -1 &&
	      errno == EFAULT,
	      "setaffinity NULL mask gives EFAULT");
	errno = 0;
	check(sched_getaffinity(0, sizeof(cpu_set_t), NULL) == -1 &&
	      errno == EFAULT,
	      "getaffinity NULL mask gives EFAULT");

	/* Small cpusetsize. */
	errno = 0;
	check(sched_setaffinity(0, sizeof(cpu_set_t) - 1, &all) == -1 &&
	      errno == EINVAL,
	      "setaffinity small cpusetsize gives EINVAL");
	errno = 0;
	check(sched_getaffinity(0, sizeof(cpu_set_t) - 1, &got) == -1 &&
	      errno == EINVAL,
	      "getaffinity small cpusetsize gives EINVAL");

	/* Other pids are not supported (section 4.9.4). */
	other = (getpid() == 1) ? 2 : getpid() + 12345;
	errno = 0;
	check(sched_setaffinity(other, sizeof(set), &all) == -1 &&
	      errno == EPERM,
	      "setaffinity other pid gives EPERM");
	errno = 0;
	check(sched_getaffinity(other, sizeof(got), &got) == -1 &&
	      errno == EPERM,
	      "getaffinity other pid gives EPERM");

	/* Thread isolation: worker pins itself, main thread is unchanged. */
	{
		pthread_t th;
		struct worker_arg w;
		int made = (pthread_create(&th, NULL, affinity_worker,
					   &w) == 0);

		check(made, "thread create for affinity isolation");
		if (made)
			pthread_join(th, NULL);
		check(made && w.ok && CPU_ISSET(0, &w.got) &&
		      mask_count(&w.got) == 1,
		      "worker thread gets CPU 0 affinity");
		CPU_ZERO(&got);
		check(sched_getaffinity(0, sizeof(got), &got) == 0 &&
		      mask_equal(&got, &all),
		      "main thread affinity unchanged by worker thread");
	}

	/* Leave the main thread with the all-CPU mask. */
	(void)sched_setaffinity(0, sizeof(all), &all);

	printf("1..%d\n", tests_run);
	printf("# %d/%d passed\n", tests_run - tests_failed, tests_run);
	return tests_failed ? 1 : 0;
}
