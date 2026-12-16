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
 *    (no QNX equivalent for F_ADD_SEALS). Section 4.2.2 says
 *    "not supported"; section 4.7.6 gives the rule used here:
 *    accept the flag, do not enforce sealing, document it.
 *  - MFD_HUGETLB returns EINVAL (no silent fallback).
 *  - The name argument is ignored (Linux uses it only for display).
 * Fidelity (section 4.2.2): ftruncate(), mmap(), read()/write()
 * and passing the fd to another process must work; they work
 * because the fd is a real shared memory fd (section 4.7.5).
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
 * memfd_create - create an anonymous RAM file.
 * Parameters:
 *   name  - ignored (Linux uses it only for /proc display).
 *   flags - 0 or MFD_CLOEXEC, MFD_ALLOW_SEALING (accepted, not
 *           enforced); MFD_HUGETLB and unknown flags are rejected.
 * Returns a new fd on success, or -1 on error (errno set: EINVAL
 * for MFD_HUGETLB/unknown flags, EMFILE/ENFILE/ENOMEM from the OS).
 * Known differences: MFD_ALLOW_SEALING accepted but sealing is not
 * enforced; the shm name is unlinked at once so the fd is anonymous.
 * Size starts at 0; caller uses ftruncate().
 * Example: int fd = memfd_create("demo", MFD_CLOEXEC);
 *          ftruncate(fd, 4096);
 */
int memfd_create(const char *name, unsigned int flags);

#ifdef __cplusplus
}
#endif

#endif /* QNXCOMPAT_MEMFD_H */
