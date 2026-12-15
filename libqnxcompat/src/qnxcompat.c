/*
 * qnxcompat.c - libqnxcompat entry point.
 *
 * Phase 4 base + section 4.4 epoll: FD state table +
 * close() interposer (fd_table.c), getrandom/accept4/send/socket
 * interposers (misc.c), memfd_create (memfd.c), epoll (epoll.c).
 * eventfd, timerfd and sched affinity land in later sub-phases,
 * each with a test in tests/ that passes on QNX/QEMU before it
 * is claimed.
 */
#include "qnxcompat/qnxcompat.h"

const char *qnxcompat_version(void)
{
	return "0.2.0-phase4-epoll";
}
