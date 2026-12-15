/*
 * fd_table.c - per-FD state table and close() interposer (section 4.3).
 *
 * Design (see docs/plan/phase_4.md sections 4.3.2 and 4.3.3):
 *  - open-addressing hash map keyed by fd, linear probing, tombstones
 *  - one reader-writer lock: lookups take the read lock, insert/remove
 *    take the write lock
 *  - capacity is a power of two, doubled when load passes 70 percent
 *  - memory policy (section 4.3.4): allocation only on growth
 *    (create-time); lookup, remove, and count never allocate
 *  - a weak close() interposer cleans up emulated descriptors; real
 *    close() is resolved with dlsym(RTLD_NEXT) so we never recurse
 */
#define _QNX_SOURCE 1
#define _GNU_SOURCE 1
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>

#include "internal/fd_table.h"
#include "qnxcompat/qnxcompat.h"

struct fd_entry {
	int fd;				/* -1 = empty slot */
	int tombstone;
	enum qnxcompat_fd_kind kind;
	void *state;
	qnxcompat_fd_destroy_fn destroy;
};

static struct fd_entry *table_slots;
static size_t table_capacity;	/* power of two, 0 before first insert */
static size_t table_used;	/* occupied slots */
static size_t table_tombstones;
static pthread_rwlock_t table_lock = PTHREAD_RWLOCK_INITIALIZER;

#define FD_TABLE_INITIAL_CAPACITY 128
#define FD_EMPTY (-1)

static size_t fd_hash(int fd)
{
	/* Knuth multiplicative hash; fd values are small and dense. */
	return (size_t)((unsigned int)fd * 2654435761u);
}

/* Caller must hold the write lock. Returns slot index or table_capacity. */
static size_t slot_find(int fd)
{
	size_t mask = table_capacity - 1;
	size_t idx = fd_hash(fd) & mask;
	size_t steps;

	/* Bounded by capacity: a full probe cycle with no empty slot is a
	 * miss, never an endless loop. Insert keeps load under 70 percent,
	 * so an empty slot normally ends the probe first. */
	for (steps = 0; steps < table_capacity; steps++) {
		struct fd_entry *e = &table_slots[idx];

		if (e->fd == FD_EMPTY)
			return table_capacity; /* miss: empty slot ends probe */
		if (!e->tombstone && e->fd == fd)
			return idx;
		idx = (idx + 1) & mask;
	}
	return table_capacity;
}

/* Caller must hold the write lock. Doubles capacity and rehashes. */
static int table_grow(void)
{
	size_t new_capacity = table_capacity ? table_capacity * 2
					     : FD_TABLE_INITIAL_CAPACITY;
	struct fd_entry *old_slots = table_slots;
	size_t old_capacity = table_capacity;
	struct fd_entry *new_slots;
	size_t i;

	new_slots = calloc(new_capacity, sizeof(*new_slots));
	if (!new_slots) {
		errno = ENOMEM;
		return -1;
	}
	for (i = 0; i < new_capacity; i++)
		new_slots[i].fd = FD_EMPTY;

	table_slots = new_slots;
	table_capacity = new_capacity;
	table_tombstones = 0;

	for (i = 0; i < old_capacity; i++) {
		const struct fd_entry *e = &old_slots[i];
		size_t mask, idx;

		if (e->fd == FD_EMPTY || e->tombstone)
			continue;
		mask = new_capacity - 1;
		idx = fd_hash(e->fd) & mask;
		while (new_slots[idx].fd != FD_EMPTY)
			idx = (idx + 1) & mask;
		new_slots[idx] = *e;
	}
	free(old_slots);
	return 0;
}

int qnxcompat_fd_table_insert(int fd, enum qnxcompat_fd_kind kind,
			      void *state, qnxcompat_fd_destroy_fn destroy)
{
	size_t mask, idx;
	struct fd_entry *e;

	if (fd < 0 || kind == QNXCOMPAT_FD_NONE) {
		errno = EINVAL;
		return -1;
	}

	pthread_rwlock_wrlock(&table_lock);

	/* Grow at 70 percent load, counting tombstones as used space. */
	if (table_capacity == 0 ||
	    (table_used + table_tombstones + 1) * 10 >= table_capacity * 7) {
		if (table_grow() < 0) {
			pthread_rwlock_unlock(&table_lock);
			return -1; /* errno already ENOMEM */
		}
	}

	/* Reject duplicates: a registered fd must be removed first. */
	if (table_used > 0 && slot_find(fd) != table_capacity) {
		pthread_rwlock_unlock(&table_lock);
		errno = EEXIST;
		return -1;
	}

	/* First free slot on the probe path (empty or tombstone). */
	mask = table_capacity - 1;
	idx = fd_hash(fd) & mask;
	while (table_slots[idx].fd != FD_EMPTY && !table_slots[idx].tombstone)
		idx = (idx + 1) & mask;

	e = &table_slots[idx];
	if (e->tombstone)
		table_tombstones--;
	e->fd = fd;
	e->tombstone = 0;
	e->kind = kind;
	e->state = state;
	e->destroy = destroy;
	table_used++;

	pthread_rwlock_unlock(&table_lock);
	return 0;
}

int qnxcompat_fd_table_get(int fd, enum qnxcompat_fd_kind *kind_out,
			   void **state_out,
			   qnxcompat_fd_destroy_fn *destroy_out)
{
	size_t idx;
	int found = 0;

	pthread_rwlock_rdlock(&table_lock);
	if (table_capacity > 0 && table_used > 0) {
		idx = slot_find(fd);
		if (idx != table_capacity) {
			const struct fd_entry *e = &table_slots[idx];

			if (kind_out)
				*kind_out = e->kind;
			if (state_out)
				*state_out = e->state;
			if (destroy_out)
				*destroy_out = e->destroy;
			found = 1;
		}
	}
	pthread_rwlock_unlock(&table_lock);

	if (!found) {
		errno = ENOENT;
		return -1;
	}
	return 0;
}

int qnxcompat_fd_table_remove(int fd)
{
	struct fd_entry copy;
	size_t idx;
	int found = 0;

	memset(&copy, 0, sizeof(copy));

	pthread_rwlock_wrlock(&table_lock);
	if (table_capacity > 0 && table_used > 0) {
		idx = slot_find(fd);
		if (idx != table_capacity) {
			struct fd_entry *e = &table_slots[idx];

			copy = *e;
			e->tombstone = 1;
			e->state = NULL;
			e->destroy = NULL;
			e->kind = QNXCOMPAT_FD_NONE;
			table_used--;
			table_tombstones++;
			found = 1;
		}
	}
	pthread_rwlock_unlock(&table_lock);

	if (!found) {
		errno = ENOENT;
		return -1;
	}
	/* Destroy outside the lock: cleanup may block (timer threads).
	 * The callback must not re-enter the table for this fd. */
	if (copy.destroy)
		copy.destroy(copy.state);
	return 0;
}

long qnxcompat_fd_table_count(void)
{
	long n;

	pthread_rwlock_rdlock(&table_lock);
	n = (long)table_used;
	pthread_rwlock_unlock(&table_lock);
	return n;
}

/*
 * close() interposer (section 4.3.3).
 *
 * Weak symbol: an application-supplied close() takes precedence, and
 * that wrapper must then call libqnxcompat_close_internal() itself.
 * The real close() is found with dlsym(RTLD_NEXT, "close") and cached.
 */
#if defined(__linux__) || defined(__QNX__)
#include <dlfcn.h>

typedef int (*close_fn)(int);
static close_fn real_close_fn;
static pthread_once_t real_close_once = PTHREAD_ONCE_INIT;

static void resolve_real_close(void)
{
	real_close_fn = (close_fn)dlsym(RTLD_NEXT, "close");
}

static int call_real_close(int fd)
{
	if (pthread_once(&real_close_once, resolve_real_close) != 0 ||
	    !real_close_fn) {
		errno = ENOSYS;
		return -1;
	}
	return real_close_fn(fd);
}
#else
#error "libqnxcompat requires Linux (host check) or QNX (target)"
#endif

int libqnxcompat_close_internal(int fd)
{
	int saved_errno = errno;

	if (fd < 0) {
		errno = EBADF;
		return -1;
	}
	/*
	 * Best effort: ENOENT just means "not emulated", and the real
	 * close() below still runs and sets errno correctly.
	 */
	(void)qnxcompat_fd_table_remove(fd);
	errno = saved_errno;
	return call_real_close(fd);
}

__attribute__((weak)) int close(int fd)
{
	return libqnxcompat_close_internal(fd);
}
