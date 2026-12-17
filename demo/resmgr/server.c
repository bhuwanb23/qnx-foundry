/*
 * foundry-resmgr-server - QNX resource manager demo (Phase 11,
 * workload 2). Exposes a character device at /dev/foundry-demo
 * whose read() returns a live status line and whose write()
 * accepts the "RESET" command.
 *
 * Structure follows the `foundry scaffold resmgr` template
 * (templates/resmgr/src-main.c) layer for layer:
 *   1. slogger2 initialization ("foundry-resmgr" buffer set)
 *   2. dispatch_create()
 *   3. connect/IO function tables (iofunc defaults + custom
 *      read/write/open/close/devctl handlers)
 *   4. iofunc_attr_init() (S_IFCHR | 0666)
 *   5. resmgr_attach() at /dev/foundry-demo
 *   6. dispatch_context_alloc() (after attach, never before)
 *   7. dispatch_block()/dispatch_handler() event loop
 *   8. signal-driven clean shutdown (detach, destroy, reset)
 *
 * (The scaffold template installs the function tables just
 * before the attributes; the spec's layer list numbers them
 * the other way round. The template order is followed here so
 * this file and a freshly scaffolded project stay aligned.)
 *
 * Usage:
 *   foundry-resmgr-server              run in the foreground
 *   foundry-resmgr-server --daemonize  fork into the background
 *                                      after /dev/foundry-demo is
 *                                      registered and visible
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#define _QNX_SOURCE 1 /* expose QNX-specific declarations in headers */

#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/dispatch.h>
#include <sys/iofunc.h>
#include <sys/resmgr.h>
#include <sys/slog2.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

/* ------------------------------------------------------------------ */
/* Layer 1 (support): slogger2 - registered before anything else,    */
/* so every later failure has somewhere to go.                        */
/* ------------------------------------------------------------------ */

static slog2_buffer_t log_buf;

static int
log_init(void)
{
    slog2_buffer_set_config_t buffer_config;
    memset(&buffer_config, 0, sizeof(buffer_config));
    buffer_config.num_buffers             = 1;
    buffer_config.buffer_set_name         = "foundry-resmgr";
    buffer_config.verbosity_level         = SLOG2_INFO;
    buffer_config.buffer_config[0].buffer_name = "foundry-resmgr";
    buffer_config.buffer_config[0].num_pages   = 8;

    slog2_buffer_set_t buffer_set;
    if (slog2_register(&buffer_config, &buffer_set, 0) != 0) {
        fprintf(stderr, "foundry-resmgr-server: slog2_register failed: %s\n",
                strerror(errno));
        return -1;
    }
    log_buf = buffer_set.buffer_handles[0];
    return 0;
}

/* ------------------------------------------------------------------ */
/* Device state: one instance, shared by every client.                */
/* ------------------------------------------------------------------ */

typedef struct {
    unsigned long reads;      /* read() calls served               */
    unsigned long writes;     /* write() calls counted (not RESET) */
    time_t        start_time; /* process start, for uptime         */
} device_state_t;

static device_state_t device;

/* Per-open context (the OCB). The demo keeps no per-client state;
 * the block exists so open/close follow the template pattern. */
typedef struct {
    iofunc_ocb_t iofunc_ocb;
} open_context_t;

static iofunc_attr_t device_attr;
static int           resmgr_id = -1;

/* Set to 0 by the SIGTERM/SIGINT handler; the event loop checks it
 * and runs cleanup. Handlers must only set a flag. */
static volatile sig_atomic_t keep_running = 1;

static void
handle_signal(int sig)
{
    (void)sig;
    keep_running = 0;
}

/* ------------------------------------------------------------------ */
/* Custom handlers (Layer 4: tables override these plus defaults).    */
/* ------------------------------------------------------------------ */

/* io_open: allocate the per-open context (template pattern). */
static int
io_open(resmgr_context_t *ctp, io_open_t *msg, iofunc_attr_t *attr,
        iofunc_ocb_t *ocb)
{
    (void)attr;
    (void)ocb;
    open_context_t *ctx = calloc(1, sizeof(*ctx));
    if (ctx == NULL) {
        return ENOMEM;
    }
    if (iofunc_ocb_attach(ctp, msg, &ctx->iofunc_ocb, NULL) != 0) {
        free(ctx);
        return ENOMEM;
    }
    *_IO_SET_OPEN_OCB(msg->ioflag) = (void *)ctx;
    return EOK;
}

/* io_close_ocb: free the per-open context (template pattern). */
static int
io_close_ocb(resmgr_context_t *ctp, void *opaque, iofunc_ocb_t *ocb)
{
    (void)ctp;
    (void)opaque;
    free((open_context_t *)ocb);
    return EOK;
}

/* io_read: every read returns the current status snapshot,
 * regardless of file offset - the device is a live status
 * source, not a byte stream. Format:
 *   "foundry-demo: status=OK, reads=N, writes=M, uptime=Xs\n" */
static int
io_read(resmgr_context_t *ctp, io_read_t *msg, iofunc_ocb_t *ocb)
{
    char   reply[128];
    size_t len;

    (void)ocb;
    device.reads++;
    const long uptime = (long)difftime(time(NULL), device.start_time);
    int n = snprintf(reply, sizeof(reply),
                     "foundry-demo: status=OK, reads=%lu, writes=%lu, "
                     "uptime=%lds\n",
                     device.reads, device.writes, uptime);
    if (n < 0) {
        return EIO;
    }
    len = (size_t)n;
    if (len > msg->i.nbytes) {
        len = msg->i.nbytes;
    }
    SETIOV(ctp->iov, reply, len);
    _IO_SET_READ_NBYTES(ctp, len);
    return EOK;
}

/* io_write: count the write and acknowledge the bytes. The
 * command "RESET" (optional trailing newline) zeroes both
 * counters instead of counting as a write - so a RESET
 * followed by a read reports reads=1, writes=0. */
static int
io_write(resmgr_context_t *ctp, io_write_t *msg, iofunc_ocb_t *ocb)
{
    char   scratch[256];
    size_t n = msg->i.nbytes;

    (void)ocb;
    if (n > sizeof(scratch) - 1) {
        n = sizeof(scratch) - 1;
    }
    IOV_write(ctp->iov, scratch, n);
    scratch[n] = '\0';

    /* Trim one trailing newline/CR pair and trailing spaces. */
    while (n > 0 && (scratch[n - 1] == '\n' || scratch[n - 1] == '\r' ||
                     scratch[n - 1] == ' ')) {
        scratch[--n] = '\0';
    }

    if (strcmp(scratch, "RESET") == 0) {
        device.reads = 0;
        device.writes = 0;
    } else {
        device.writes++;
    }
    _IO_SET_WRITE_NBYTES(ctp, n);
    return EOK;
}

/* io_devctl: no device-specific commands; ENOTSUP tells the
 * client the command is unknown (template pattern). */
static int
io_devctl(resmgr_context_t *ctp, io_devctl_t *msg, iofunc_ocb_t *ocb)
{
    (void)ctp;
    (void)msg;
    (void)ocb;
    return ENOTSUP;
}

/* Waits (<= 5 s) until our own pathname is visible via stat().
 * This is the in-process readiness proof used before
 * --daemonize returns, so a following client open succeeds. */
static int
wait_until_visible(const char *path)
{
    struct stat sb;
    int         i;

    for (i = 0; i < 50; i++) {
        if (stat(path, &sb) == 0) {
            return 0;
        }
        usleep(100000); /* 100 ms */
    }
    return -1;
}

int
main(int argc, char *argv[])
{
    int daemonize = 0;
    int i;

    for (i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--daemonize") == 0) {
            daemonize = 1;
        }
    }

    device.start_time = time(NULL);

    /* Layer 1: logging first, before anything can fail. */
    if (log_init() != 0) {
        return EXIT_FAILURE;
    }

    /* Layer 2: the dispatch handle everything hangs off. */
    dispatch_t *dpp = dispatch_create(DISPATCH_CONTEXT_ALLOC);
    if (dpp == NULL) {
        slog2f(log_buf, 0, SLOG2_ERROR, "dispatch_create failed: %s",
               strerror(errno));
        (void)slog2_reset();
        return EXIT_FAILURE;
    }

    /* Layer 4 (template Step 2): function tables. iofunc defaults
     * cover everything not overridden. */
    resmgr_connect_funcs_t connect_funcs;
    resmgr_io_funcs_t      io_funcs;
    iofunc_funcs_t         connect_iofuncs;
    iofunc_funcs_t         io_iofuncs;
    iofunc_func_init(_RESMGR_CONNECT_NFUNCS, &connect_funcs, &connect_iofuncs);
    iofunc_func_init(_RESMGR_IO_NFUNCS, &io_funcs, &io_iofuncs);
    connect_iofuncs.open       = io_open;
    io_iofuncs.read            = io_read;
    io_iofuncs.write           = io_write;
    io_iofuncs.close_ocb       = io_close_ocb;
    io_iofuncs.devctl          = io_devctl;

    /* Layer 3 (template Step 3): per-device attributes -
     * a world-accessible character device, size 0. */
    iofunc_attr_init(&device_attr, 0666, NULL);
    device_attr.flags |= IOFUNC_ATTR_MMAP | IOFUNC_ATTR_DEV;
    device_attr.mode  = S_IFCHR | 0666;

    /* Layer 6: publish /dev/foundry-demo in the pathname space. */
    const char *device_path = "/dev/foundry-demo";
    resmgr_id = resmgr_attach(dpp, &connect_funcs, &io_funcs,
                              device_path, &device_attr);
    if (resmgr_id == -1) {
        slog2f(log_buf, 0, SLOG2_ERROR, "resmgr_attach(%s) failed: %s",
               device_path, strerror(errno));
        dispatch_destroy(dpp);
        (void)slog2_reset();
        return EXIT_FAILURE;
    }

    /* Layer 7: dispatch context. MUST come after resmgr_attach()
     * (template Step 5) - before attach it is not yet bound. */
    resmgr_context_t *ctp = dispatch_context_alloc(dpp);
    if (ctp == NULL) {
        slog2f(log_buf, 0, SLOG2_ERROR, "dispatch_context_alloc failed: %s",
               strerror(errno));
        resmgr_detach(dpp, resmgr_id, 0);
        dispatch_destroy(dpp);
        (void)slog2_reset();
        return EXIT_FAILURE;
    }

    /* Layer 9 (setup): signals before the loop, flag-only handler. */
    struct sigaction action;
    memset(&action, 0, sizeof(action));
    action.sa_handler = handle_signal;
    sigemptyset(&action.sa_mask);
    if (sigaction(SIGTERM, &action, NULL) != 0 ||
        sigaction(SIGINT, &action, NULL) != 0) {
        slog2f(log_buf, 0, SLOG2_ERROR, "sigaction failed: %s",
               strerror(errno));
        resmgr_detach(dpp, resmgr_id, 0);
        dispatch_destroy(dpp);
        (void)slog2_reset();
        return EXIT_FAILURE;
    }

    slog2f(log_buf, 0, SLOG2_INFO, "mounted at %s (pid %d)",
           device_path, (int)getpid());

    if (daemonize) {
        /* Prove readiness, then detach from the controlling
         * terminal: double-fork + setsid in the middle child.
         * The original parent exits so `foundry qemu test
         * --daemonize` returns while the daemon keeps serving. */
        if (wait_until_visible(device_path) != 0) {
            slog2f(log_buf, 0, SLOG2_ERROR,
                   "%s not visible after attach; cannot daemonize",
                   device_path);
        } else {
            pid_t pid = fork();
            if (pid > 0) {
                return EXIT_SUCCESS; /* parent: done */
            }
            if (pid == 0) {
                (void)setsid();
                pid_t pid2 = fork();
                if (pid2 > 0) {
                    _exit(EXIT_SUCCESS); /* intermediate child */
                }
                /* grandchild: the daemon */
            }
            slog2f(log_buf, 0, SLOG2_INFO, "daemonized at %s (pid %d)",
                   device_path, (int)getpid());
        }
    }

    /* Layer 8: the event loop (template Step 6). */
    while (keep_running) {
        ctp = dispatch_block(ctp);
        if (ctp == NULL) {
            if (errno == EINTR) {
                continue; /* a signal arrived; re-check keep_running */
            }
            slog2f(log_buf, 0, SLOG2_ERROR, "dispatch_block failed: %s",
                   strerror(errno));
            break;
        }
        dispatch_handler(ctp);
    }

    /* Layer 9: clean shutdown - detach first so the pathname
     * disappears, then release dispatch and logging. */
    if (resmgr_id != -1) {
        resmgr_detach(dpp, resmgr_id, 0);
    }
    dispatch_destroy(dpp);
    (void)slog2_reset();
    return EXIT_SUCCESS;
}
