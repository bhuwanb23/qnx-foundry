/* Fixture translation unit planting the Linux-only API surface that
 * the 37-rule database must detect (see ../fixture-manifest.md). */
#include "app.h"

#include <sys/epoll.h>    /* Rule 5: no sys/epoll.h on QNX */
#include <sys/eventfd.h>  /* Rule 6 */
#include <sys/timerfd.h>  /* Rule 7 */
#include <sys/signalfd.h> /* Rule 8 */
#include <linux/memfd.h>  /* Rule 9 */
#include <sys/prctl.h>    /* Rule 10 */
#include <sys/sendfile.h> /* Rule 11 */
#include <sys/inotify.h>  /* Rule 30 */

#include <fcntl.h>
#include <pthread.h>
#include <sched.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include <unistd.h>

extern unsigned long getauxval(unsigned long type);
extern int madvise(void *addr, unsigned long length, int advice);

int run_workload(int listen_fd, const char *path)
{
    int ep = epoll_create1(0);                    /* Rule 5 call site */
    int efd = eventfd(0, 0);                      /* Rule 6 */
    int tfd = timerfd_create(0 /* CLOCK_MONOTONIC */, 0); /* Rule 7 */
    int sfd = signalfd(-1, 0, 0);                 /* Rule 8 */
    int mfd = memfd_create("fixture", 0);         /* Rule 9 */
    prctl(0, 0, 0, 0, 0);                         /* Rule 10 */
    sendfile(listen_fd, listen_fd, 0, 0, 0, 0);   /* Rule 11 */
    (void)ep; (void)efd; (void)tfd; (void)sfd; (void)mfd;

    unsigned char entropy[16];
    getrandom(entropy, sizeof(entropy), 0);       /* Rule 13 */

    sched_setaffinity(0, 0, 0);                   /* Rule 14 */
    getauxval(0);                                 /* Rule 31 */
    madvise((void *)0, 4096, MADV_RANDOM);        /* Rule 32 */

    /* Rules 15+17 co-located: accept4 + SOCK_NONBLOCK on one line. */
    int client = accept4(listen_fd, 0, 0, SOCK_NONBLOCK);
    int cloexec_fd = socket(AF_INET, SOCK_STREAM | SOCK_CLOEXEC, 0); /* Rule 18 */

    int pipefds[2];
    pipe2(pipefds, 0);                            /* Rule 16 */

    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC_RAW, &ts);      /* Rule 33 */

    pthread_setname_np(pthread_self(), "fixture", 0); /* Rule 34: 3-arg form */

    int tmpfd = open(path, O_TMPFILE | O_RDWR, 0600);   /* Rule 35 */

    int watch = inotify_init();                   /* Rule 30 */
    send(client, "x", 1, MSG_NOSIGNAL);           /* Rule 19 */

    return cloexec_fd + pipefds[0] + tmpfd + watch + (int)ts.tv_sec;
}
