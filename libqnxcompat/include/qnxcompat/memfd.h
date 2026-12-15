/*
 * memfd.h - memfd_create() emulation (Phase 4, section 4.7).
 *
 * Backing primitive: POSIX shared memory. The library creates a named
 * object with shm_open(), immediately removes the name with
 * shm_unlink(), and returns the still-open fd. The object then has no
 * name, lives in RAM, supports ftruncate()/mmap()/read()/write(), and
 * is destroyed when the last fd referencing it is closed - exactly
 * the Linux memfd_create() contract for common uses.
 *
 * Known differences:
 *  - MFD_ALLOW_SEALING is accepted but sealing is NOT enforced
 *    (no QNX equivalent for F_ADD_SEALS).
 *  - MFD_HUGETLB returns EINVAL (no silent fallback).
 * Self-contained: include this header alone is enough.
 */
#ifndef QNXCOMPAT_MEMFD_H
#define QNXCOMPAT_MEMFD_H

#ifdef __cplusplus
extern "C" {
#endif

#ifndef MFD_CLOEXEC
#define MFD_CLOEXEC 0x0001u
#endif
#ifndef MFD_ALLOW_SEALING
#define MFD_ALLOW_SEALING 0x0002u
#endif
#ifndef MFD_HUGETLB
#define MFD_HUGETLB 0x0004u
#endif

/*
 * Create an anonymous RAM file. Returns fd on success, -1 on error
 * (errno set: EINVAL for MFD_HUGETLB/unknown flags, ENOMEM/EMFILE
 * from the OS). Size starts at 0; caller uses ftruncate().
 * Example: int fd = memfd_create("demo", MFD_CLOEXEC);
 */
int memfd_create(const char *name, unsigned int flags);

#ifdef __cplusplus
}
#endif

#endif /* QNXCOMPAT_MEMFD_H */
