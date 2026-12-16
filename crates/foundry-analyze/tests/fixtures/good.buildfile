# Modern SDP 8.0 image — zero findings at the standard profile.
[image]
${QNX_TARGET}/usr/bin/io-sock [uid=0 perms=0755 abilities=io_net,net_config,net_control]
${QNX_TARGET}/usr/bin/slogger2 [uid=0 perms=0755 abilities=slog2_write]
${QNX_TARGET}/usr/bin/random [perms=0755]
${QNX_TARGET}/usr/bin/pipe [perms=0755]
${QNX_TARGET}/bin/ksh [perms=0750]

[+script]
slogger2 -b 64k &
waitfor /dev/slog2
random
pipe
io-sock
ksh
