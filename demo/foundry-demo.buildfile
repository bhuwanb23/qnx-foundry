# foundry-demo - QNX 8.0 demo image buildfile (Phase 11, §11.4).
#
# The reference CLEAN buildfile: `foundry analyze buildfile
# demo/foundry-demo.buildfile` reports zero findings. Contrast
# demo/demo.buildfile, the intentionally flawed QNX 7 sample.
#
# Assemble (requires SDP 8.0), from this directory after
# `make -C demo ARCH=x86_64`:  mkifs foundry-demo.buildfile demo.ifs
# Host-relative entries below are buildfile-relative. The
# demo/*/bin/x86_64/ files are placeholders until that build
# runs (make overwrites them with real binaries).
[virtual cpu=x86_64]
${QNX_TARGET}/procnto-smp-instr [perms=0750]

[image]
${QNX_TARGET}/usr/bin/slogger2 [uid=0 perms=0755 abilities=slog2_write]
${QNX_TARGET}/usr/bin/random [perms=0755]
${QNX_TARGET}/usr/bin/pipe [perms=0755]
${QNX_TARGET}/usr/bin/io-sock [uid=0 perms=0755 abilities=net_config,net_control,io_net]
${QNX_TARGET}/usr/bin/devc-pty [perms=0755]
${QNX_TARGET}/usr/bin/sshd [uid=0 perms=0755 abilities=net_config,setuid,slog2_write,io_net]
${QNX_TARGET}/usr/bin/tracelogger [perms=0750]
${QNX_TARGET}/usr/bin/ksh [perms=0750]
${QNX_TARGET}/usr/bin/ls [perms=0750]
${QNX_TARGET}/usr/bin/cat [perms=0750]
${QNX_TARGET}/usr/bin/pidin [perms=0750]
${QNX_TARGET}/usr/bin/slog2info [perms=0750]
${QNX_TARGET}/usr/bin/ifconfig [perms=0750]
${QNX_TARGET}/usr/bin/waitfor [perms=0750]
hello-qnx/bin/x86_64/hello-qnx [perms=0750]
resmgr/bin/x86_64/foundry-resmgr-server [perms=0750]
resmgr/bin/x86_64/foundry-resmgr-client [perms=0750]
trace-wl/bin/x86_64/foundry-trace-wl [perms=0750]

[+script]
slogger2 -b 2048
random
pipe
io-sock -d virtio-net
waitfor /dev/socket
devc-pty
sshd
ksh
