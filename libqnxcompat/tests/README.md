# libqnxcompat tests

One test program per helper, built with `qcc` and run on QNX/QEMU.
A helper is done only when its test passes on QNX with exit code shown.
Tests print TAP (Test Anything Protocol) lines: `ok N - message`.

Phase 4 base tests present:

- `test_misc.c` — getrandom, accept4, socket SOCK_* flags,
  send MSG_NOSIGNAL (sections 4.8, 4.12.7, 4.12.8)
- `test_memfd.c` — memfd_create, ftruncate/mmap, MFD_CLOEXEC,
  MFD_HUGETLB rejection (sections 4.7, 4.12.6)
- `test_fd_table.c` — FD table accounting and close() interposer
  cleanup, double-close EBADF (section 4.3)

`make test` in the library Makefile builds these for x86_64;
run the binaries on a QNX 8.0 target (QEMU or hardware).
