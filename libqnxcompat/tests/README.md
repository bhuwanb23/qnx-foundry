# libqnxcompat tests

One test program per helper, built with `qcc` and run on QNX/QEMU.
A helper is done only when its test passes on QNX with exit code shown.
Tests print TAP (Test Anything Protocol) lines: `ok N - message`.

Tests are written in C, compile with `qcc`, and run on a QNX 8.0
instance (QEMU or hardware); they test QNX-specific behavior, so
they are not host tests. Deploy the built binaries with the
project's QEMU deploy step, then check each exit code and TAP output
(section 4.12.1).

Coverage by program (sections 4.12.3 to 4.12.9):

- `test_misc.c` — getrandom (32 B non-zero, 64 B, 1 MiB chi-square,
  4 threads, flags/errors), accept4 flags together and one at a time
  (SOCK_NONBLOCK / SOCK_CLOEXEC), native pipe2 flags together and one
  at a time (O_NONBLOCK / O_CLOEXEC), socket SOCK_* flags,
  send/sendmsg MSG_NOSIGNAL (sections 4.8, 4.12.7, 4.12.8)
- `test_memfd.c` — memfd_create, ftruncate/mmap, two mappings share
  backing, fstat size, 10 independent memfds, MFD_CLOEXEC set/clear,
  MFD_HUGETLB rejection, anonymity check (no shm name, shm_open of
  internal name fails, close-then-fstat/close EBADF)
  (sections 4.7, 4.12.6)
- `test_fd_table.c` — FD table accounting, direct insert/get/remove,
  close() interposer cleanup, 4-thread concurrency, double-close
  EBADF (section 4.3)
- `test_epoll.c` — epoll create/ctl/wait, level/edge/one-shot, MOD
  re-arm, DEL, EPOLLERR/EPOLLHUP, timeouts (0, positive, -1 blocks),
  maxevents limit, 100 fds (resize past 64), EPOLLEXCLUSIVE,
  EPOLLWAKEUP and nesting EINVAL, EPOLL_CLOEXEC set/clear,
  two-thread waits (sections 4.4, 4.12.3). Edge-triggered checks
  observe the drained state with a wait, matching the documented
  best-effort ET limit (section 4.4.5)
- `test_eventfd.c` — eventfd counter/semaphore modes, EFD_NONBLOCK,
  EFD_CLOEXEC set/clear, `eventfd_read`/`eventfd_write` helpers,
  `UINT64_MAX` EINVAL, overflow EAGAIN and blocking-overflow wake-up,
  poll, epoll readability, blocking read (sections 4.5, 4.12.4)
- `test_timerfd.c` — timerfd clocks/flags, TFD_CLOEXEC set/clear,
  one-shot, repeating count (including 10 ms over 50 ms), disarm
  before fire, re-arm, ABSTIME past and 100 ms future,
  CLOCK_REALTIME and CLOCK_MONOTONIC firing, gettime,
  EINVAL/EBADF/EFAULT, poll and epoll readability, five independent
  fds (sections 4.6, 4.12.5)
- `test_sched.c` — sched affinity default mask, set/get CPU 0,
  getpid(), restore, invalid CPU/bit >63/empty/NULL/small size,
  other pid EPERM, worker-thread isolation (sections 4.9, 4.12.9)
- `test_smoke.c` — link-and-include smoke test (section 4.15):
  includes `<qnxcompat/api.h>` and the master header, links
  `libqnxcompat.a`, exercises one call per API group

`make test` in the library Makefile builds these for x86_64;
run the binaries on a QNX 8.0 target (QEMU or hardware).
