# libqnxcompat

Linux API compatibility helpers for QNX 8.0, in C11, built with `qcc`.

QNX already ships `epoll` (`-lepoll`) and `eventfd` (`-leventfd`), so this
library does not rebuild them. It covers missing pieces only: timerfd-style
timers, signalfd-style delivery, memfd-style shared memory, `getrandom`.
Phase 0 is a skeleton (header + version function). Phase 4 adds helpers,
each with a test that passes on QNX/QEMU.

Build (needs SDP 8.0):

```sh
source $QNX_HOST/usr/bin/qnx-env.sh   # or your SDP env script
make -C libqnxcompat
```

`make host` is a host-compiler syntax check only, not QNX proof.
