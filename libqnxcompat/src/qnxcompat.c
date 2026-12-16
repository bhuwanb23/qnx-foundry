/*
 * qnxcompat.c - libqnxcompat entry point.
 *
 * Phase 4 base + section 4.4 epoll + section 4.5 eventfd: FD state
 * table + close() interposer (fd_table.c), getrandom/accept4/send/
 * socket interposers (misc.c), memfd_create (memfd.c), epoll
 * (epoll.c), eventfd (eventfd.c). timerfd and sched affinity land
 * in later sub-phases, each with a test in tests/ that passes on
 * QNX/QEMU before it is claimed.
 */
#include "qnxcompat/qnxcompat.h"

const char *qnxcompat_version(void)
{
	return "0.2.0-phase4-eventfd";
}
