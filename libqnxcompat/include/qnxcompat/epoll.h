/*
 * epoll.h - epoll declarations (Phase 4, sections 4.4 and 4.10).
 *
 * On non-QNX hosts this header is a transparent passthrough to the
 * native <sys/epoll.h>, so the same source builds on Linux and QNX.
 *
 * On QNX the types, constants and declarations below match Linux
 * exactly. STATUS: declarations only in this step. The emulation
 * registers in the FD state table (section 4.3) and is implemented
 * by the epoll sub-phase; calling these functions before that lands
 * fails at link time (undefined reference), never silently.
 *
 * Fidelity (section 4.2.2): level-triggered, edge-triggered
 * (EPOLLET) and one-shot (EPOLLONESHOT) modes must work; ADD/MOD/DEL
 * must work while the instance is in use; epoll_wait must work from
 * many threads on the same fd. NOT supported: EPOLLEXCLUSIVE (the
 * emulation returns EINVAL for it) and epoll fd nesting (monitoring
 * an epoll fd returns EINVAL). Edge-triggered mode is best effort:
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

struct epoll_event {
	uint32_t events;
	union {
		void *ptr;
		int fd;
		uint32_t u32;
		uint64_t u64;
	} data;
};

int epoll_create1(int flags);
int epoll_ctl(int epfd, int op, int fd, struct epoll_event *event);
int epoll_wait(int epfd, struct epoll_event *events, int maxevents,
	       int timeout);

#ifdef __cplusplus
}
#endif

#endif /* __QNX__ */
#endif /* QNXCOMPAT_EPOLL_H */
