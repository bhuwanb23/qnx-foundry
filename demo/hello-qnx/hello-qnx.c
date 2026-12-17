/*
 * hello-qnx - Hello QNX 8.0 (Phase 11 demo workload 1).
 *
 * The simplest possible QNX 8.0 program that uses the real
 * slogger2 API correctly (spec 11.1): register a named buffer
 * set, log at several severity levels across two buffers, query
 * QNX-specific system information, deregister, and exit 0.
 *
 * Exit-code contract (what `foundry qemu test` relies on):
 *   0  success - every step completed
 *   1  failure - a diagnostic went to stderr (slog2 itself may
 *      be the thing that failed, so stderr is the fallback)
 *
 * The deliberate mix of severities (one NOTICE, four INFO, one
 * WARNING, one ERROR, one DEBUG1) populates every bucket of
 * the `foundry analyze logs` histogram and intentionally
 * triggers its DEGRADED verdict (ERROR count >= 1).
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#define _QNX_SOURCE 1 /* expose QNX-specific declarations in headers */

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/slog2.h>
#include <sys/syspage.h>
#include <time.h>
#include <unistd.h>

/* Buffer handles extracted from the registered set: index 0 is
 * the operational buffer, index 1 the verbose debug buffer. */
static slog2_buffer_t log_buf;
static slog2_buffer_t debug_buf;

/* Reports whether the running kernel is the instrumented build
 * (`procnto-smp-instr`), which `foundry trace` needs. Best
 * effort only: an unreadable `pidin info` is logged, never
 * fatal - this program must still exit 0 on a plain kernel. */
static int
kernel_is_instrumented(void)
{
    char     line[256];
    int      found = 0;
    FILE    *pipe  = popen("pidin info", "r");

    if (pipe == NULL) {
        return 0;
    }
    while (fgets(line, sizeof(line), pipe) != NULL) {
        if (strstr(line, "procnto-smp-instr") != NULL) {
            found = 1;
            break;
        }
    }
    pclose(pipe);
    return found;
}

int
main(void)
{
    /* --- slogger2 registration ------------------------------------
     * Two buffers of one 4 KiB page each: buffer 0 for operational
     * messages, buffer 1 for verbose debug messages. The set
     * verbosity level keeps DEBUG1 so the debug-buffer message in
     * this demo is retained (slog2info can still filter by it). */
    slog2_buffer_set_config_t buffer_config;
    memset(&buffer_config, 0, sizeof(buffer_config));
    buffer_config.num_buffers             = 2;
    buffer_config.buffer_set_name         = "hello-qnx";
    buffer_config.verbosity_level         = SLOG2_DEBUG1;
    buffer_config.buffer_config[0].buffer_name = "hello-qnx";
    buffer_config.buffer_config[0].num_pages   = 1;
    buffer_config.buffer_config[1].buffer_name = "hello-qnx-debug";
    buffer_config.buffer_config[1].num_pages   = 1;

    slog2_buffer_set_t buffer_set;
    if (slog2_register(&buffer_config, &buffer_set, 0) != 0) {
        if (errno == ENOMEM) {
            fprintf(stderr,
                    "slog2_register failed (ENOMEM): requested 2 buffers "
                    "x 1 page (8192 bytes) but the system could not "
                    "allocate them\n");
        } else {
            fprintf(stderr,
                    "slog2_register failed -- is slogger2 running? "
                    "Check your buildfile. (%s)\n",
                    strerror(errno));
        }
        return 1;
    }

    /* Extract the per-buffer handles every later call uses. */
    log_buf   = buffer_set.buffer_handles[0];
    debug_buf = buffer_set.buffer_handles[1];

    /* --- one message per severity level --------------------------- */
    slog2f(log_buf, 0, SLOG2_NOTICE,
           "Hello from QNX 8.0 — slogger2 registration successful");
    slog2f(log_buf, 0, SLOG2_INFO, "pid=%d", (int)getpid());
    slog2f(log_buf, 0, SLOG2_WARNING, "example warning message");
    slog2f(log_buf, 0, SLOG2_ERROR, "example error message");
    slog2f(debug_buf, 0, SLOG2_DEBUG1,
           "Debug message — only visible when slog2info verbosity "
           "is set to DEBUG");

    /* --- QNX-specific system information -------------------------- */
    long cpus = sysconf(_SC_NPROCESSORS_ONLN);
    if (cpus < 1) {
        fprintf(stderr, "sysconf(_SC_NPROCESSORS_ONLN) failed: %s\n",
                strerror(errno));
        (void)slog2_reset();
        return 1;
    }
    slog2f(log_buf, 0, SLOG2_INFO, "online CPUs: %ld", cpus);

    /* Uptime the QNX way: raw cycle counter scaled by the syspage
     * qtime entry (the form foundry migrate's MISC-002 enforces). */
    const unsigned long long cycles_per_sec =
        (unsigned long long)SYSPAGE_ENTRY(qtime)->cycles_per_sec;
    if (cycles_per_sec == 0) {
        fprintf(stderr, "syspage qtime cycles_per_sec is zero\n");
        (void)slog2_reset();
        return 1;
    }
    const unsigned long long uptime_s = ClockCycles() / cycles_per_sec;
    slog2f(log_buf, 0, SLOG2_INFO, "system uptime: %llu s", uptime_s);

    slog2f(log_buf, 0, SLOG2_INFO, "instrumented kernel (procnto-smp-instr): %s",
           kernel_is_instrumented() ? "yes" : "no");

    /* --- cleanup: deregister before exit -------------------------- */
    (void)slog2_reset();
    return 0;
}
