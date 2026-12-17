# Buildfile B (WARNINGS fixture, §12.1.3): verdict WARNINGS with
# exactly four planted WARNING findings and nothing else —
#   1. BF-DEP-010: legacy pci-bkwd-compat bridge in the image
#   2. BF-SEC-005: capability typo `slog2_writ` on sshd (did-you-mean
#      `slog2_write`); sshd's required io_net is present, so no
#      BF-SEC-001 error — the typo is the only SEC finding.
#   3. BF-SVC-002: io-sock (logs at startup) starts before slogger2.
#   4. BF-STR-006: io-sock launched in background with no `waitfor`
#      before the next dependent service (slogger2).
# Everything else mirrors the CLEAN demo buildfile: perms on every
# entry, explicit slogger2 buffers, random before io-sock, devc-pty
# before sshd, ksh invoked from the script.

[virtual cpu=x86_64]
${QNX_TARGET}/procnto-smp-instr [perms=0750]

[image]
${QNX_TARGET}/usr/sbin/slogger2 [uid=0 perms=0755 abilities=slog2_write]
${QNX_TARGET}/usr/sbin/random [perms=0755]
${QNX_TARGET}/usr/sbin/pipe [perms=0755]
${QNX_TARGET}/usr/sbin/io-sock [uid=0 perms=0755 abilities=net_config,net_control,io_net]
${QNX_TARGET}/usr/sbin/devc-pty [perms=0755]
${QNX_TARGET}/usr/sbin/sshd [uid=0 perms=0755 abilities=net_config,setuid,slog2_writ,io_net]
${QNX_TARGET}/usr/sbin/pci-bkwd-compat [perms=0750]
${QNX_TARGET}/bin/ksh [perms=0750]

[+script]
random
io-sock -d virtio-net &
slogger2 -b 2048
pipe
devc-pty
sshd
ksh
