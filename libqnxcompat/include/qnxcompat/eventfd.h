/*
 * eventfd.h - eventfd declarations (Phase 4, sections 4.5 and 4.10).
 *
 * On non-QNX hosts: transparent passthrough to native <sys/eventfd.h>.
 * On QNX: Linux-identical types/constants/declaration.
 * STATUS: implemented in src/eventfd.c (section 4.5). The user fd
 * is the read end of a pipe. Weak read()/write() interposers
 * apply the counter and semaphore rules; close() frees the state
 * through the FD state table (fd_table.c).
 *
 * Fidelity (section 4.2.2): counter mode and semaphore mode
 * (EFD_SEMAPHORE) must work; EFD_NONBLOCK must work. Overflow does
 * NOT wrap: the counter maximum is UINT64_MAX - 1. A write that
 * would pass the maximum blocks in blocking mode and returns
 * EAGAIN in non-blocking mode (section 4.5.6). EFD_CLOEXEC sets
 * FD_CLOEXEC; cross-exec semantics are not emulated.
 * Self-contained: include this header alone is enough.
 */
#ifndef QNXCOMPAT_EVENTFD_H
#define QNXCOMPAT_EVENTFD_H

#ifndef __QNX__
#include <sys/eventfd.h>
#else /* __QNX__ */

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef uint64_t eventfd_t;

#ifndef EFD_NONBLOCK
#define EFD_NONBLOCK 0004000
#define EFD_CLOEXEC 02000000
#define EFD_SEMAPHORE 0x0001
#endif

int eventfd(unsigned int initval, int flags);

#ifdef __cplusplus
}
#endif

#endif /* __QNX__ */
#endif /* QNXCOMPAT_EVENTFD_H */
