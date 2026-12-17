/*
 * foundry-trace-wl - tracelogger workload (Phase 11, workload 3).
 *
 * Generates a known, recognizable pattern of QNX kernel events
 * for `foundry trace capture` / `summary` / `check` demos:
 *
 *   Thread 1  sched_yield() spinner            -> SCHEDULER rate
 *   Thread 2  allocate/verify/free blocks      -> SYSTEM activity
 *   Thread 3  MsgSendPulse/MsgReceivePulse     -> SYSTEM + SCHEDULER
 *             (deliberate 2 s pause at t=5 s: a visible dip)
 *   Thread 4  SIGEV_PULSE timer 1000 Hz -> 100 Hz at t=10 s
 *             (timer interrupts + a second timeline inflection)
 *
 * The aggregate context-switch rate crosses the TC-004 WARNING
 * threshold (> 50,000 switches/s) by design: the check verdict
 * for a capture containing this workload is WARNING (TC-004)
 * with every other check passing - the instructive demo outcome.
 *
 * Runs for a configurable duration (default 15 s, argv[1]
 * overrides), so it outlives a default 10 s trace capture.
 * Exit code is 0 on clean completion.
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#define _QNX_SOURCE 1 /* expose QNX-specific declarations in headers */

#include <errno.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/neutrino.h>
#include <sys/slog2.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

/* Custom pulse codes (above _PULSE_CODE_MINAVAIL). */
#define PULSE_CODE        1
#define TIMER_PULSE_CODE  2

#define DEFAULT_DURATION_S 15
#define PULSE_PAUSE_AT_S    5   /* thread 3 pauses after this long  */
#define PULSE_PAUSE_LEN_S   2   /* ...for this long (timeline dip)  */
#define TIMER_SLOW_AT_S     10  /* thread 4 drops 1000 Hz -> 100 Hz */

static slog2_buffer_t          log_buf;
static volatile sig_atomic_t   should_stop = 0;

/* Demo-grade activity counters: each is written by one thread
 * and read by the controller's per-second summary. Volatile so
 * the reads are not optimized away; exactness is not the point. */
static volatile unsigned long  cnt_yields;
static volatile unsigned long  cnt_alloc_cycles;
static volatile unsigned long  cnt_pulses_sent;
static volatile unsigned long  cnt_pulses_recv;
static volatile unsigned long  cnt_timer_ticks;

/* Connection id of thread 4's channel, published for the
 * controller's wake-up pulse at shutdown. */
static volatile int            timer_coid = -1;

/* Pulse message layout (QNX idiom): the kernel _pulse header
 * followed by application payload space. */
typedef struct {
    struct _pulse pulse;
    int           dummy;
} pulse_msg_t;

/* ------------------------------------------------------------------ */
/* Thread 1: yielding spinner - the SCHEDULER event generator.        */
/* ------------------------------------------------------------------ */

static void *
yield_spinner(void *arg)
{
    (void)arg;
    slog2f(log_buf, 0, SLOG2_INFO, "yield spinner started");

    struct timespec last_log;
    clock_gettime(CLOCK_MONOTONIC, &last_log);
    while (!should_stop) {
        sched_yield();
        cnt_yields++;
        if ((cnt_yields & 0x3FFUL) == 0) {
            struct timespec now;
            clock_gettime(CLOCK_MONOTONIC, &now);
            if (now.tv_sec - last_log.tv_sec >= 2) {
                last_log = now;
                slog2f(log_buf, 0, SLOG2_DEBUG1,
                       "yield spinner: %lu yields", cnt_yields);
            }
        }
    }
    return NULL;
}

/* ------------------------------------------------------------------ */
/* Thread 2: memory allocator - SYSTEM activity + cache pressure.     */
/* ------------------------------------------------------------------ */

static void *
allocator(void *arg)
{
    (void)arg;
    slog2f(log_buf, 0, SLOG2_INFO, "allocator started");

    time_t last_log = time(NULL);
    while (!should_stop) {
        void *blocks[128];
        int   i;
        int   failed = 0;

        for (i = 0; i < 128; i++) {
            blocks[i] = malloc(1024);
            if (blocks[i] == NULL) {
                failed = 1;
                break;
            }
            const unsigned char pattern = (unsigned char)(0xA5U ^ (unsigned)i);
            memset(blocks[i], pattern, 1024);
        }
        for (i = 0; i < 128 && !failed; i++) {
            const unsigned char *p = (const unsigned char *)blocks[i];
            const unsigned char  want =
                (unsigned char)(0xA5U ^ (unsigned)i);
            if (p[0] != want || p[1023] != want) {
                slog2f(log_buf, 0, SLOG2_ERROR,
                       "allocator pattern mismatch in block %d", i);
                failed = 1;
            }
        }
        for (i = 0; i < 128; i++) {
            free(blocks[i]);
        }
        cnt_alloc_cycles++;
        if (time(NULL) - last_log >= 5) {
            last_log = time(NULL);
            slog2f(log_buf, 0, SLOG2_INFO,
                   "allocator: %lu cycles", cnt_alloc_cycles);
        }
    }
    return NULL;
}

/* ------------------------------------------------------------------ */
/* Thread 3: pulse sender/receiver pair (QNX-native IPC).             */
/* ------------------------------------------------------------------ */

static void *
pulse_receiver(void *arg)
{
    const int chid = *(const int *)arg;

    while (!should_stop) {
        pulse_msg_t msg;
        if (MsgReceivePulse(&msg.pulse, sizeof(msg.pulse)) >= 0) {
            cnt_pulses_recv++;
        }
    }
    (void)chid;
    return NULL;
}

static void *
pulse_sender(void *arg)
{
    (void)arg;
    slog2f(log_buf, 0, SLOG2_INFO, "pulse sender started");

    const int chid = ChannelCreate(0);
    if (chid == -1) {
        slog2f(log_buf, 0, SLOG2_ERROR, "ChannelCreate failed: %s",
               strerror(errno));
        return NULL;
    }
    const int coid = ConnectAttach(0, 0, chid, _NTO_SIDE_CHANNEL, 0);
    if (coid == -1) {
        slog2f(log_buf, 0, SLOG2_ERROR, "ConnectAttach failed: %s",
               strerror(errno));
        ChannelDestroy(chid);
        return NULL;
    }

    pthread_t receiver;
    if (pthread_create(&receiver, NULL, pulse_receiver, &chid) != 0) {
        slog2f(log_buf, 0, SLOG2_ERROR, "pulse receiver create failed");
        ConnectDetach(coid);
        ChannelDestroy(chid);
        return NULL;
    }

    const time_t start    = time(NULL);
    time_t       last_log = start;
    int          paused   = 0;
    while (!should_stop) {
        const time_t now = time(NULL);
        if (!paused && now - start >= PULSE_PAUSE_AT_S) {
            /* Deliberate 2 s gap: a visible dip in the trace
             * timeline's SYSTEM/SCHEDULER buckets. */
            slog2f(log_buf, 0, SLOG2_INFO, "pulse sender pausing 2 s");
            const struct timespec pause_ts = { PULSE_PAUSE_LEN_S, 0 };
            nanosleep(&pause_ts, NULL);
            slog2f(log_buf, 0, SLOG2_INFO, "pulse sender resumed");
            paused = 1;
            last_log = time(NULL);
            continue;
        }
        if (MsgSendPulse(coid, -1, PULSE_CODE, 0) == 0) {
            cnt_pulses_sent++;
        }
        if (now - last_log >= 5) {
            last_log = now;
            slog2f(log_buf, 0, SLOG2_NOTICE,
                   "pulse sender: %lu pulses sent", cnt_pulses_sent);
        }
    }

    /* Wake the receiver so the join below cannot hang. */
    (void)MsgSendPulse(coid, -1, PULSE_CODE, 0);
    pthread_join(receiver, NULL);
    ConnectDetach(coid);
    ChannelDestroy(chid);
    return NULL;
}

/* ------------------------------------------------------------------ */
/* Thread 4: SIGEV_PULSE timer at 1000 Hz, dropping to 100 Hz.        */
/* ------------------------------------------------------------------ */

static volatile unsigned long timer_sink; /* sum-of-squares sink */

static unsigned long
sum_squares_1_to_100(void)
{
    unsigned long s = 0;
    int           i;
    for (i = 1; i <= 100; i++) {
        s += (unsigned long)(i * i);
    }
    return s;
}

static void *
timer_worker(void *arg)
{
    (void)arg;
    slog2f(log_buf, 0, SLOG2_INFO, "timer worker started");

    const int chid = ChannelCreate(0);
    if (chid == -1) {
        slog2f(log_buf, 0, SLOG2_ERROR, "timer ChannelCreate failed: %s",
               strerror(errno));
        return NULL;
    }
    const int coid = ConnectAttach(0, 0, chid, _NTO_SIDE_CHANNEL, 0);
    if (coid == -1) {
        slog2f(log_buf, 0, SLOG2_ERROR, "timer ConnectAttach failed: %s",
               strerror(errno));
        ChannelDestroy(chid);
        return NULL;
    }
    timer_coid = coid;

    struct sigevent sev;
    memset(&sev, 0, sizeof(sev));
    sev.sigev_notify  = SIGEV_PULSE;
    sev.sigev_coid    = coid;
    sev.sigev_priority = 10;
    sev.sigev_code    = TIMER_PULSE_CODE;

    timer_t tid;
    if (timer_create(CLOCK_MONOTONIC, &sev, &tid) != 0) {
        slog2f(log_buf, 0, SLOG2_ERROR, "timer_create failed: %s",
               strerror(errno));
        ConnectDetach(coid);
        ChannelDestroy(chid);
        return NULL;
    }

    struct itimerspec it;
    memset(&it, 0, sizeof(it));
    it.it_value.it_sec     = 0;
    it.it_value.it_nsec    = 1000000L; /* 1 ms: 1000 Hz */
    it.it_interval.it_sec  = 0;
    it.it_interval.it_nsec = 1000000L;
    if (timer_settime(tid, 0, &it, NULL) != 0) {
        slog2f(log_buf, 0, SLOG2_ERROR, "timer_settime failed: %s",
               strerror(errno));
        timer_delete(tid);
        ConnectDetach(coid);
        ChannelDestroy(chid);
        return NULL;
    }

    const time_t start  = time(NULL);
    int          slowed = 0;
    while (!should_stop) {
        pulse_msg_t msg;
        if (MsgReceivePulse(&msg.pulse, sizeof(msg.pulse)) < 0) {
            continue;
        }
        cnt_timer_ticks++;
        timer_sink = sum_squares_1_to_100();
        if (!slowed && time(NULL) - start >= TIMER_SLOW_AT_S) {
            struct itimerspec slow;
            memset(&slow, 0, sizeof(slow));
            slow.it_value.it_sec     = 0;
            slow.it_value.it_nsec    = 10000000L; /* 10 ms: 100 Hz */
            slow.it_interval.it_sec  = 0;
            slow.it_interval.it_nsec = 10000000L;
            if (timer_settime(tid, 0, &slow, NULL) == 0) {
                slog2f(log_buf, 0, SLOG2_NOTICE,
                       "timer frequency 1000Hz -> 100Hz");
            }
            slowed = 1;
        }
    }

    /* Correct cleanup order: cancel the timer BEFORE destroying
     * the channel its pulses arrive on. */
    timer_delete(tid);
    ConnectDetach(coid);
    ChannelDestroy(chid);
    return NULL;
}

/* ------------------------------------------------------------------ */
/* Controller: start the four workers, summarize per second, join.    */
/* ------------------------------------------------------------------ */

static int
log_init(void)
{
    slog2_buffer_set_config_t buffer_config;
    memset(&buffer_config, 0, sizeof(buffer_config));
    buffer_config.num_buffers             = 1;
    buffer_config.buffer_set_name         = "foundry-trace-wl";
    buffer_config.verbosity_level         = SLOG2_DEBUG1;
    buffer_config.buffer_config[0].buffer_name = "foundry-trace-wl";
    buffer_config.buffer_config[0].num_pages   = 8;

    slog2_buffer_set_t buffer_set;
    if (slog2_register(&buffer_config, &buffer_set, 0) != 0) {
        fprintf(stderr, "foundry-trace-wl: slog2_register failed: %s\n",
                strerror(errno));
        return -1;
    }
    log_buf = buffer_set.buffer_handles[0];
    return 0;
}

int
main(int argc, char *argv[])
{
    long duration_s = DEFAULT_DURATION_S;
    if (argc > 1) {
        duration_s = strtol(argv[1], NULL, 10);
        if (duration_s <= 0) {
            fprintf(stderr, "usage: %s [duration_seconds]\n", argv[0]);
            return EXIT_FAILURE;
        }
    }

    if (log_init() != 0) {
        return EXIT_FAILURE;
    }
    slog2f(log_buf, 0, SLOG2_NOTICE,
           "foundry-trace-wl started: 4 workers, duration %ld s",
           duration_s);

    /* Inter-workload awareness (spec 11.3): if the workload 2
     * resource manager is up, note it. The spec names the wait
     * target "/dev/foundry-resmgr"; the device workload 2
     * actually registers is /dev/foundry-demo, so that is what
     * is polled here (<= 2 s, best-effort either way). */
    {
        struct stat sb;
        int         found = 0;
        int         i;
        for (i = 0; i < 20 && !found; i++) {
            found = (stat("/dev/foundry-demo", &sb) == 0);
            if (!found) {
                usleep(100000); /* 100 ms */
            }
        }
        slog2f(log_buf, 0, SLOG2_NOTICE, "%s",
               found ? "foundry-demo resmgr is present"
                     : "foundry-demo resmgr not running; continuing");
    }

    pthread_t threads[4];
    void *(*const workers[4])(void *) = {
        yield_spinner, allocator, pulse_sender, timer_worker,
    };
    int started = 0;
    int         i;
    for (i = 0; i < 4; i++) {
        if (pthread_create(&threads[i], NULL, workers[i], NULL) != 0) {
            slog2f(log_buf, 0, SLOG2_ERROR, "pthread_create %d failed: %s",
                   i, strerror(errno));
            break;
        }
        started++;
    }

    if (started == 4) {
        long elapsed;
        for (elapsed = 1; elapsed <= duration_s; elapsed++) {
            sleep(1);
            slog2f(log_buf, 0, SLOG2_NOTICE,
                   "t=%lds yields=%lu alloc_cycles=%lu pulses=%lu/%lu "
                   "timer_ticks=%lu",
                   elapsed, cnt_yields, cnt_alloc_cycles, cnt_pulses_sent,
                   cnt_pulses_recv, cnt_timer_ticks);
        }
    }

    /* Shutdown: flag first, wake the timer thread's blocking
     * pulse receive, then join everyone. */
    should_stop = 1;
    if (timer_coid >= 0) {
        (void)MsgSendPulse(timer_coid, -1, TIMER_PULSE_CODE, 0);
    }
    for (i = 0; i < started; i++) {
        pthread_join(threads[i], NULL);
    }

    slog2f(log_buf, 0, SLOG2_NOTICE,
           "foundry-trace-wl done: yields=%lu alloc_cycles=%lu "
           "pulses_sent=%lu pulses_recv=%lu timer_ticks=%lu",
           cnt_yields, cnt_alloc_cycles, cnt_pulses_sent, cnt_pulses_recv,
           cnt_timer_ticks);
    (void)slog2_reset();
    return started == 4 ? EXIT_SUCCESS : EXIT_FAILURE;
}
