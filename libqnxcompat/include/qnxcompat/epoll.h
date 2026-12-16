/*
 * epoll.h - epoll declarations (Phase 4, sections 4.4 and 4.10).
 *
 * On non-QNX hosts this header is a transparent passthrough to the
 * native <sys/epoll.h>, so the same source builds on Linux and QNX.
 *
 * On QNX the types, constants and declarations below match Linux
 * (section 4.10.4): epoll_data_t union and struct epoll_event. Like
 * Linux, struct epoll_event is packed on x86_64 (12 bytes: events at
 * offset 0, data at offset 4) and naturally aligned on other
 * architectures such as aarch64le (16 bytes: events at offset 0,
 * data at offset 8). STATUS: implemented in src/epoll.c (section
 * 4.4). The user fd is the read end of a pipe used only as a handle;
 * the interest list is protected by a mutex and registered in the FD
 * state table (section 4.3), so close(epfd) frees it.
 *
 * Fidelity (section 4.2.2): level-triggered, edge-triggered
 * (EPOLLET) and one-shot (EPOLLONESHOT) modes must work; ADD/MOD/DEL
 * must work while the instance is in use; epoll_wait must work from
 * many threads on the same fd. NOT supported: EPOLLEXCLUSIVE and
 * EPOLLWAKEUP (the emulation returns EINVAL for both) and epoll fd
 * nesting (monitoring an epoll fd returns EINVAL). Edge-triggered mode is best effort:
 * poll() is level-triggered, so a change between poll() and the
 * check can lose one edge (section 4.4.5).
 * Self-contained: include this header alone is enough.
 */
#ifndef QNXCOMPAT_EPOLL_H
#define QNXCOMPAT_EPOLL_H

#ifndef __QNX__
#include <sys/epoll.h>
#else /* __QNX__ */

#include <stdint.h>
#include <sys/types.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifndef EPOLLIN
#define EPOLLIN 0x001
#define EPOLLOUT 0x004
#define EPOLLERR 0x008
#define EPOLLHUP 0x010
#define EPOLLET 0x80000000u
#define EPOLLONESHOT 0x40000000u
#define EPOLLEXCLUSIVE 0x10000000u /* defined, but emulation rejects it */
#define EPOLL_CLOEXEC 02000000
#endif

#define EPOLL_CTL_ADD 1
#define EPOLL_CTL_DEL 2
#define EPOLL_CTL_MOD 3

typedef union epoll_data {
	void *ptr;
	int fd;
	uint32_t u32;
	uint64_t u64;
} epoll_data_t;

#ifdef __x86_64__
struct epoll_event {
	uint32_t events;
	epoll_data_t data;
} __attribute__((packed));
#else
struct epoll_event {
	uint32_t events;
	epoll_data_t data;
};
#endif

/*
 * epoll_create1 - create an epoll instance.
 * Parameters:
 *   flags - 0 or EPOLL_CLOEXEC (set FD_CLOEXEC on the returned fd).
 * Returns a new file descriptor on success, or -1 on error (errno
 * set: EINVAL for unknown flags, EMFILE/ENFILE/ENOMEM from the OS).
 * Known difference: the fd is the read end of a pipe used as a
 * handle; it is not a Linux epoll fd and cannot be nested in another
 * epoll instance.
 * Example: int ep = epoll_create1(EPOLL_CLOEXEC);
 */
int epoll_create1(int flags);

/*
 * epoll_ctl - add, modify or remove a monitored fd.
 * Parameters:
 *   epfd  - epoll fd from epoll_create1().
 *   op    - EPOLL_CTL_ADD, EPOLL_CTL_MOD or EPOLL_CTL_DEL.
 *   fd    - target file descriptor (not an epoll fd).
 *   event - interest mask and data; required for ADD/MOD, may be
 *           NULL for DEL.
 * Returns 0 on success, -1 on error (errno set: EBADF for a bad
 * epfd/fd, EINVAL for a bad op, EPOLLEXCLUSIVE, nesting an epoll fd
 * or a bad event, EEXIST on ADD of a known fd, ENOENT on MOD/DEL of
 * an unknown fd, EFAULT for a NULL event on ADD/MOD).
 * Known difference: EPOLLEXCLUSIVE returns EINVAL (not supported).
 * Example: struct epoll_event ev = { .events = EPOLLIN,
 *          .data.fd = fd }; epoll_ctl(ep, EPOLL_CTL_ADD, fd, &ev);
 */
int epoll_ctl(int epfd, int op, int fd, struct epoll_event *event);

/*
 * epoll_wait - wait for ready events on a monitored set.
 * Parameters:
 *   epfd      - epoll fd from epoll_create1().
 *   events    - output array for ready events.
 *   maxevents - number of elements in events (must be > 0).
 *   timeout   - milliseconds to wait; -1 waits forever, 0 returns
 *               at once.
 * Returns the number of ready events written, 0 on timeout, or -1
 * on error (errno set: EBADF for a bad epfd, EINVAL for bad
 * maxevents, EFAULT for a NULL events array, EINTR if interrupted).
 * Known difference: waits with poll() and is level-triggered; EPOLLET
 * is best effort and a fast state change can lose one edge.
 * Example: int n = epoll_wait(ep, events, 8, 1000);
 */
int epoll_wait(int epfd, struct epoll_event *events, int maxevents,
	       int timeout);

#ifdef __cplusplus
}
#endif

#endif /* __QNX__ */
#endif /* QNXCOMPAT_EPOLL_H */
