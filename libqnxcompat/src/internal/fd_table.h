/*
 * fd_table.h - internal per-FD state table (Phase 4, section 4.3).
 *
 * Maps a real POSIX file descriptor integer to the libqnxcompat state
 * object created for it (epoll, eventfd, timerfd, memfd). The table is
 * an open-addressing hash map protected by a reader-writer lock, so
 * lookups (epoll_wait, timerfd_gettime) can run concurrently while
 * create/delete take the write lock. Memory does not grow with OPEN_MAX.
 *
 * This header is private to the library. Applications never include it.
 */
#ifndef QNXCOMPAT_INTERNAL_FD_TABLE_H
#define QNXCOMPAT_INTERNAL_FD_TABLE_H

#ifdef __cplusplus
extern "C" {
#endif

/* Kinds of emulated file descriptor stored in the table. */
enum qnxcompat_fd_kind {
	QNXCOMPAT_FD_NONE = 0,
	QNXCOMPAT_FD_EPOLL,
	QNXCOMPAT_FD_EVENTFD,
	QNXCOMPAT_FD_TIMERFD,
	QNXCOMPAT_FD_MEMFD
};

/* Cleanup callback, called once when an entry is removed. May be NULL. */
typedef void (*qnxcompat_fd_destroy_fn)(void *state);

/*
 * Insert state for fd. Returns 0 on success, -1 on failure (errno set:
 * EEXIST if fd is already registered, ENOMEM if the table cannot grow).
 */
int qnxcompat_fd_table_insert(int fd, enum qnxcompat_fd_kind kind,
			      void *state, qnxcompat_fd_destroy_fn destroy);

/*
 * Look up fd. On success returns 0 and stores kind/state/destroy through
 * the non-NULL out pointers. Returns -1 with errno = ENOENT if fd is not
 * a libqnxcompat descriptor.
 *
 * The returned state pointer stays valid until the entry is removed by
 * qnxcompat_fd_table_remove(). Callers must not remove an entry while
 * another thread is using its state; closing an emulated fd that is in
 * use by another thread is undefined behaviour, as with close() itself.
 * The destroy callback runs after the lock is released and may block;
 * it must not call back into this table for the same fd.
 *
 * Memory policy (section 4.3.4): the table allocates only when it
 * grows (128 slots first, then double). No allocation happens in
 * lookup, remove, or count. A thread that sees ENOENT has made no
 * allocation and holds no lock after the call returns.
 */
int qnxcompat_fd_table_get(int fd, enum qnxcompat_fd_kind *kind_out,
			   void **state_out,
			   qnxcompat_fd_destroy_fn *destroy_out);

/*
 * Remove fd from the table and run its destroy callback (if any) after
 * the lock is released. Returns 0 if an entry was removed, -1 with
 * errno = ENOENT if fd was not registered. Does not close the fd itself;
 * the close interposer does that with the real close().
 */
int qnxcompat_fd_table_remove(int fd);

/* Number of registered descriptors. Used by tests. */
long qnxcompat_fd_table_count(void);

#ifdef __cplusplus
}
#endif

#endif /* QNXCOMPAT_INTERNAL_FD_TABLE_H */
