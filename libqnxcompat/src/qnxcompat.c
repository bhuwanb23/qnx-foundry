/*
 * qnxcompat.c - libqnxcompat entry point.
 *
 * Phase 4 base + sections 4.4 epoll, 4.5 eventfd, 4.6 timerfd:
 * FD state table + close() interposer (fd_table.c), open flags
 * (misc.c: getrandom/accept4/send/socket), memfd_create (memfd.c),
 * epoll (epoll.c), eventfd (eventfd.c), timerfd (timerfd.c).
 * sched affinity lands in a later sub-phase, with a test in tests/
 * that passes on QNX/QEMU before it is claimed.
 */
#include "qnxcompat/qnxcompat.h"

const char *qnxcompat_version(void)
{
	return "0.2.0-phase4-timerfd";
}
