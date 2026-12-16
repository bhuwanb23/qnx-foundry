%endif
[image]
${QNX_TARGET}/usr/bin/io-sock [perms=0755]

[+script]
slogger &
%ifdef NEVER_DEFINED
pipe
