# Buildfile C (UNSAFE fixture, §12.1.3): verdict UNSAFE —
#   1. BF-SEC-002 (ERROR): wildcard [+capabilities=ALL] on slogger2
#   2. BF-DEP-004 (ERROR): non-instrumented procnto-smp as the kernel
#   3. BF-SVC-003 (WARNING): pipe service missing from [+script]
#   4. BF-SVC-007 (WARNING): sshd started without devc-pty before it
#   5. BF-BP-002 (INFO): slogger2 invoked without explicit buffers
# (Actual rule IDs verified against the analyzer; spec §12.1.3's
# guessed IDs differed — see phase12 audit deviations.)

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
