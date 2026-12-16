/*
 * qnxcompat.c - libqnxcompat entry point.
 *
 * Phase 4 base + sections 4.4 epoll, 4.5 eventfd, 4.6 timerfd,
 * 4.7 memfd, 4.8 misc, 4.9 sched affinity, 4.10 public headers:
 * FD state table + close() interposer (fd_table.c), one-line APIs
 * (misc.c: getrandom/accept4/send/sendmsg/socket), memfd_create
 * (memfd.c), epoll (epoll.c), eventfd (eventfd.c), timerfd
 * (timerfd.c), sched affinity (sched.c).
 * sched affinity lands in a later sub-phase, with a test in tests/
 * that passes on QNX/QEMU before it is claimed.
 */
#include "qnxcompat/qnxcompat.h"

const char *qnxcompat_version(void)
{
	return "0.2.0-phase4-headers";
}
