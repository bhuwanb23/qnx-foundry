# Buildfile B (WARNINGS fixture, §12.1.3): four planted issues —
#   1. BF-SEC-001: capability typo `slog2_writ` (did-you-mean slog2_write)
#   2. BF-DEP-007: deprecated qtalk binary in the image
#   3. BF-SVC-002: no `waitfor /dev/socket` before sshd uses the socket
#   4. BF-STR-001: application started from [+script_postload]
# Everything else mirrors the CLEAN demo buildfile (perms everywhere,
# explicit slogger2 buffers, devc-pty before sshd, ksh in script).

[virtual cpu=x86_64]
${QNX_TARGET}/procnto-smp-instr [perms=0750]

[image]
${QNX_TARGET}/usr/sbin/slogger2 [uid=0 perms=0755 abilities=slog2_writ]
${QNX_TARGET}/usr/sbin/random [perms=0755]
${QNX_TARGET}/usr/sbin/pipe [perms=0755]
${QNX_TARGET}/usr/sbin/io-sock [uid=0 perms=0755 abilities=net_config,net_control,io_net]
${QNX_TARGET}/usr/sbin/devc-pty [perms=0755]
${QNX_TARGET}/usr/sbin/sshd [uid=0 perms=0755 abilities=net_config,setuid,slog2_write,io_net]
${QNX_TARGET}/usr/sbin/qtalk [perms=0750]
${QNX_TARGET}/bin/ksh [perms=0750]
${QNX_TARGET}/bin/myapp [perms=0750]

[+script]
slogger2 -b 2048
random
pipe
io-sock -d virtio-net
devc-pty
sshd
ksh

[+script_postload]
myapp
