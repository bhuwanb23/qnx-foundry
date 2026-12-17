# Buildfile C (UNSAFE fixture, §12.1.3): escalates to UNSAFE —
#   1. BF-SEC-001: [+capabilities=ALL] wildcard abilities on slogger2
#   2. BF-DEP-004: non-instrumented procnto-smp as the kernel
#   3. BF-SVC-002: no `waitfor /dev/socket` anywhere (sshd needs it)
#   4. services started with no slogger2 buffer discipline at all

[virtual cpu=x86_64]
${QNX_TARGET}/procnto-smp [perms=0750]

[image]
${QNX_TARGET}/usr/sbin/slogger2 [uid=0 perms=0755 capabilities=ALL]
${QNX_TARGET}/usr/sbin/random [perms=0755]
${QNX_TARGET}/usr/sbin/io-sock [uid=0 perms=0755 abilities=net_config,net_control,io_net]
${QNX_TARGET}/usr/sbin/sshd [uid=0 perms=0755 abilities=net_config,setuid,slog2_write,io_net]
${QNX_TARGET}/bin/ksh [perms=0750]

[+script]
slogger2
random
io-sock -d e1000
sshd
ksh
