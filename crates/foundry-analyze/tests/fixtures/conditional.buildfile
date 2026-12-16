%define HAVE_NET
[image]
${QNX_TARGET}/usr/bin/io-sock [perms=0755 abilities=io_net,net_config,net_control]

%ifdef HAVE_NET
[+script]
slogger2 -b 1k &
waitfor /dev/slog2
random
pipe
io-sock
%else
slogger &
%endif
ksh
