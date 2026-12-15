/*
 * eventfd.h - eventfd declarations (Phase 4, sections 4.5 and 4.10).
 *
 * On non-QNX hosts: transparent passthrough to native <sys/eventfd.h>.
 * On QNX: Linux-identical types/constants/declaration.
 * STATUS: declarations only in this step; pipe-backed counter mode
 * and semaphore mode land in the eventfd sub-phase and register in
 * the FD state table (fd_table.c). Link fails until then, never
 * a silent wrong result.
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
