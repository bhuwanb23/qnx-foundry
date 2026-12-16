/*
 * qnxcompat.h - master header: Linux API compatibility for QNX 8.0.
 *
 * libqnxcompat is a source-level compatibility library (Phase 4,
 * section 4.1). A Linux project is recompiled with qcc for QNX and
 * links this library, so calls like getrandom(), accept4(),
 * memfd_create(), epoll, eventfd and - in a later sub-phase -
 * timerfd resolve without rewriting every call site. It is NOT a Linux
 * binary compatibility layer: Linux binaries do not run on QNX.
 *
 * Design principles (section 4.1.4): behavioural fidelity first,
 * no silent failures (errno + error return), thread-safe APIs,
 * every allocated resource freed on close/destroy, small footprint
 * with no hot-path allocation, static and shared linkage.
 *
 * Non-goals (section 4.1.5), documented so users know the boundary:
 * no inotify, no Linux-only socket options (e.g. TCP_FASTOPEN),
 * no /proc or /sys emulation, no fork() semantic emulation, no
 * Linux madvise/MAP_POPULATE emulation, no binary compatibility.
 *
 * QNX 8.0 facts checked against the QNX docs (corrections to the
 * plan doc): QNX libc already ships pipe2(), so no pipe2 wrapper
 * is needed there. QNX ships epoll/eventfd only as separate port
 * libraries (-lepoll, -leventfd), not in libc; sched affinity uses
 * the 64-bit ThreadCtl runmask, not the plan's 32-bit form.
 *
 * Include this header alone, or include <qnxcompat/misc.h> /
 * <qnxcompat/memfd.h> etc. directly. On non-QNX hosts each module
 * header is a transparent passthrough to the native Linux header.
 */
#ifndef QNXCOMPAT_H
#define QNXCOMPAT_H

#include "qnxcompat/epoll.h"
#include "qnxcompat/eventfd.h"
#include "qnxcompat/memfd.h"
#include "qnxcompat/misc.h"
#include "qnxcompat/sched.h"
#include "qnxcompat/timerfd.h"

#ifdef __cplusplus
extern "C" {
#endif

/* Library version string, defined in src/qnxcompat.c. */
const char *qnxcompat_version(void);

#ifdef __cplusplus
}
#endif

#endif /* QNXCOMPAT_H */
