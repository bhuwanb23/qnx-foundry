/*
 * runtime_harness.h - PASS/FAIL/SKIP protocol for the Phase 16
 * libqnxcompat runtime validation suite (section 16.2).
 *
 * Every scenario prints exactly one machine-readable line:
 *   PASS <scenario>
 *   FAIL <scenario> (line N)
 *   SKIP <scenario> (reason)
 * and the program ends with:
 *   RESULT <program> pass=N fail=M skip=K
 *
 * Exit code: 0 when fail count is 0 (skips do not fail the run -
 * a SKIP means "cannot be validated in this environment", NOT
 * "correct"; see section 16.2.3), 1 otherwise.
 *
 * FAIL categorisation (semantic error / performance issue /
 * edge-case divergence) is recorded by the human running the
 * suite in docs/validation/libqnxcompat-runtime.md, per the
 * section 16.2.3 failure response protocol.
 */
#ifndef QNXCOMPAT_RUNTIME_HARNESS_H
#define QNXCOMPAT_RUNTIME_HARNESS_H

#include <stdio.h>

static int rt_pass;
static int rt_fail;
static int rt_skip;

#define RT_CHECK(cond, name)                                     \
	do {                                                     \
		if (cond) {                                      \
			rt_pass++;                           \
			printf("PASS %s\n", (name));         \
		} else {                                         \
			rt_fail++;                           \
			printf("FAIL %s (line %d)\n", (name), __LINE__); \
		}                                                \
		fflush(stdout);                                \
	} while (0)

#define RT_SKIP(name, reason)                                    \
	do {                                                     \
		rt_skip++;                                       \
		printf("SKIP %s (%s)\n", (name), (reason));    \
		fflush(stdout);                                \
	} while (0)

static int rt_summary(const char *prog)
{
	printf("RESULT %s pass=%d fail=%d skip=%d\n",
	       prog, rt_pass, rt_fail, rt_skip);
	fflush(stdout);
	return rt_fail ? 1 : 0;
}

#endif /* QNXCOMPAT_RUNTIME_HARNESS_H */
