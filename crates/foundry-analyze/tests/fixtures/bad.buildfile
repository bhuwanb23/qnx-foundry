# Legacy QNX 7 style image — expected to trip many rules.
[virtual cpu=x86_64]
${QNX_TARGET}/procnto-smp

[image]
${QNX_TARGET}/usr/bin/io-pkt [perms=0755]
${QNX_TARGET}/usr/bin/io-sock [uid=0 perms=0777 abilities=io_net]
${QNX_TARGET}/usr/bin/slogger [perms=0755]
${QNX_TARGET}/usr/lib/libunused.so
${QNX_TARGET}/usr/bin/custom-tool [uid=0 perms=0777]

[+script]
io-sock -ptcpip &
slogger &
nice -n -20 pipe
