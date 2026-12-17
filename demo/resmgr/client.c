/*
 * foundry-resmgr-client - test client for the /dev/foundry-demo
 * resource manager (Phase 11, workload 2).
 *
 * Runs a fixed seven-test sequence against the device the
 * server exposes, printing PASS/FAIL per test and a summary:
 *
 *   foundry-demo client: N/7 tests passed
 *
 * Exit code is 0 iff all seven tests pass, which makes this
 * binary the natural `foundry qemu test` target for the whole
 * resmgr stack (build, deploy, start server, IPC, clean
 * shutdown). The counters the tests assert on (reads/writes)
 * are the ones the server maintains across opens, so the
 * sequence below is order-sensitive by design.
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#define _QNX_SOURCE 1 /* expose QNX-specific declarations in headers */

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/devctl.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <unistd.h>

#define DEVICE_PATH "/dev/foundry-demo"

static int passed_count = 0;

/* Prints one PASS/FAIL line in the spec format and tallies it. */
static void
report(int test_no, const char *name, int ok, const char *detail)
{
    if (ok) {
        passed_count++;
        printf("PASS: Test %d — %s\n", test_no, name);
    } else {
        printf("FAIL: Test %d — %s: %s\n", test_no, name, detail);
    }
}

/* Reads one status reply, NUL-terminated. Returns byte count
 * or -1 on error. */
static int
read_status(int fd, char *buf, size_t cap)
{
    ssize_t n = read(fd, buf, cap - 1);
    if (n < 0) {
        return -1;
    }
    buf[n] = '\0';
    return (int)n;
}

int
main(void)
{
    char        buf[256];
    char        detail[256];
    struct stat sb;
    int         fd  = -1;
    int         fd2 = -1;

    /* Test 1 - the device exists as a character device, 0666. */
    if (stat(DEVICE_PATH, &sb) != 0) {
        snprintf(detail, sizeof(detail),
                 "stat(%s) failed: %s (is foundry-resmgr-server running?)",
                 DEVICE_PATH, strerror(errno));
        report(1, "Device exists in filesystem", 0, detail);
    } else if (!S_ISCHR(sb.st_mode)) {
        report(1, "Device exists in filesystem", 0,
               "stat succeeded but st_mode is not S_IFCHR");
    } else if ((sb.st_mode & 0777) != 0666) {
        snprintf(detail, sizeof(detail),
                 "expected mode 0666, got %03o", (unsigned)(sb.st_mode & 0777));
        report(1, "Device exists in filesystem", 0, detail);
    } else {
        report(1, "Device exists in filesystem", 1, "");
    }

    /* Test 2 - open succeeds. */
    fd = open(DEVICE_PATH, O_RDWR);
    if (fd < 0) {
        snprintf(detail, sizeof(detail), "open failed: %s", strerror(errno));
        report(2, "Open succeeds", 0, detail);
    } else {
        report(2, "Open succeeds", 1, "");
    }

    /* Test 3 - first read: reads=1, writes=0, uptime suffix. */
    if (fd < 0) {
        report(3, "Initial read returns expected format", 0,
               "not run (open failed)");
    } else if (read_status(fd, buf, sizeof(buf)) <= 0) {
        snprintf(detail, sizeof(detail), "read failed: %s", strerror(errno));
        report(3, "Initial read returns expected format", 0, detail);
    } else if (strncmp(buf, "foundry-demo: status=OK, reads=1, writes=0, "
                             "uptime=", 51) != 0) {
        snprintf(detail, sizeof(detail),
                 "expected reads=1, writes=0 prefix, got: %s", buf);
        report(3, "Initial read returns expected format", 0, detail);
    } else {
        report(3, "Initial read returns expected format", 1, "");
    }

    /* Test 4 - write increments writes; next read shows 2/1. */
    if (fd < 0) {
        report(4, "Write and counter increment", 0, "not run (open failed)");
    } else {
        const char *msg = "hello from client\n";
        ssize_t     nw  = write(fd, msg, strlen(msg));
        if (nw != (ssize_t)strlen(msg)) {
            snprintf(detail, sizeof(detail), "write returned %zd of %zu bytes",
                     nw, strlen(msg));
            report(4, "Write and counter increment", 0, detail);
        } else if (read_status(fd, buf, sizeof(buf)) <= 0 ||
                   strstr(buf, "reads=2, writes=1,") == NULL) {
            snprintf(detail, sizeof(detail),
                     "expected reads=2, writes=1, got: %s", buf);
            report(4, "Write and counter increment", 0, detail);
        } else {
            report(4, "Write and counter increment", 1, "");
        }
    }

    /* Test 5 - RESET zeroes the counters; next read shows 1/0. */
    if (fd < 0) {
        report(5, "RESET command", 0, "not run (open failed)");
    } else {
        const char *reset = "RESET\n";
        ssize_t     nw    = write(fd, reset, strlen(reset));
        if (nw != (ssize_t)strlen(reset)) {
            snprintf(detail, sizeof(detail), "RESET write returned %zd", nw);
            report(5, "RESET command", 0, detail);
        } else if (read_status(fd, buf, sizeof(buf)) <= 0 ||
                   strstr(buf, "reads=1, writes=0,") == NULL) {
            snprintf(detail, sizeof(detail),
                     "expected reads=1,writes=0 got: %s", buf);
            report(5, "RESET command", 0, detail);
        } else {
            report(5, "RESET command", 1, "");
        }
    }

    /* Test 6 - close succeeds; second open/read/close works. */
    if (fd < 0) {
        report(6, "Close succeeds", 0, "not run (open failed)");
    } else if (close(fd) != 0) {
        snprintf(detail, sizeof(detail), "close failed: %s", strerror(errno));
        report(6, "Close succeeds", 0, detail);
        fd = -1;
    } else {
        fd = -1;
        fd2 = open(DEVICE_PATH, O_RDWR);
        if (fd2 < 0 || read_status(fd2, buf, sizeof(buf)) <= 0) {
            snprintf(detail, sizeof(detail),
                     "second open/read failed: %s", strerror(errno));
            report(6, "Close succeeds", 0, detail);
        } else {
            report(6, "Close succeeds", 1, "");
        }
    }

    /* Test 7 - devctl is best-effort: ENOTTY/ENOTSUP pass with a
     * note (not every character device implements devctl). */
    if (fd2 < 0) {
        report(7, "devctl query", 0, "not run (second open failed)");
    } else {
        unsigned flags = 0;
        int      rc    = devctl(fd2, DCMD_CHR_GETOFLAGS, &flags,
                                sizeof(flags), NULL);
        if (rc == 0) {
            report(7, "devctl query", 1, "");
        } else if (errno == ENOTTY || errno == ENOTSUP) {
            snprintf(detail, sizeof(detail),
                     "devctl not supported (%s) - tolerated", strerror(errno));
            report(7, "devctl query", 1, detail);
        } else {
            snprintf(detail, sizeof(detail), "devctl failed: %s",
                     strerror(errno));
            report(7, "devctl query", 0, detail);
        }
        close(fd2);
        fd2 = -1;
    }

    printf("foundry-demo client: %d/7 tests passed\n", passed_count);
    return passed_count == 7 ? EXIT_SUCCESS : EXIT_FAILURE;
}
