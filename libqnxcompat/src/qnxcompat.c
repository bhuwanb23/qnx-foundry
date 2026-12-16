/*
 * qnxcompat.c - libqnxcompat entry point.
 *
 * Phase 4 is complete in source: FD state table + close() interposer
 * (fd_table.c, section 4.3), epoll (epoll.c, 4.4), eventfd
 * (eventfd.c, 4.5), timerfd (timerfd.c, 4.6), memfd_create
 * (memfd.c, 4.7), one-line APIs getrandom/accept4/send/sendmsg/
 * socket (misc.c, 4.8), sched affinity (sched.c, 4.9), public
 * headers including shim-mode api.h (4.10, 4.13) and Makefile (4.11).
 * QNX build and QEMU test proof are still required (4.15); see
 * docs/architecture/phase4-audit.md.
 */
#include "qnxcompat/qnxcompat.h"

const char *qnxcompat_version(void)
{
	return "0.2.0";
}
