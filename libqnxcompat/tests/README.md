# libqnxcompat tests

One test program per helper, built with `qcc` and run on QNX/QEMU.
A helper is done only when its test passes on QNX with exit code shown.
Tests print TAP (Test Anything Protocol) lines: `ok N - message`.

Phase 4 base tests present:

- `test_misc.c` — getrandom (64 B, 1 MiB chi-square, 4 threads,
  flags/errors), accept4, native pipe2 flags, socket SOCK_* flags,
  send/sendmsg MSG_NOSIGNAL (sections 4.8, 4.12.7, 4.12.8)
- `test_memfd.c` — memfd_create, ftruncate/mmap, MFD_CLOEXEC,
  MFD_HUGETLB rejection (sections 4.7, 4.12.6)
- `test_fd_table.c` — FD table accounting, direct insert/get/remove,
  close() interposer cleanup, 4-thread concurrency, double-close
  EBADF (section 4.3)
- `test_epoll.c` — epoll create/ctl/wait, level/edge/one-shot,
  EPOLLEXCLUSIVE and nesting EINVAL, two-thread waits (section 4.4)
- `test_eventfd.c` — eventfd counter/semaphore modes, EFD_NONBLOCK,
  `eventfd_read`/`eventfd_write` helpers, `UINT64_MAX` EINVAL,
  overflow EAGAIN, poll, epoll readability, blocking read
  (section 4.5)
- `test_timerfd.c` — timerfd clocks/flags, one-shot, repeating
  count, disarm reset, ABSTIME past, gettime, EINVAL/EBADF/EFAULT,
  poll, epoll readability, two independent fds (section 4.6)
- `test_sched.c` — sched affinity default mask, set/get CPU 0,
  getpid(), restore, invalid CPU/bit >63/empty/NULL/small size,
  other pid EPERM, worker-thread isolation (section 4.9)

`make test` in the library Makefile builds these for x86_64;
run the binaries on a QNX 8.0 target (QEMU or hardware).
