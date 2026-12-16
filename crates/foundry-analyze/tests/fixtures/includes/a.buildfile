%include "b.buildfile"

[image]
${QNX_TARGET}/usr/bin/io-sock [uid=0 perms=0755 abilities=io_net,net_config,net_control]
${QNX_TARGET}/usr/bin/random [perms=0755]
${QNX_TARGET}/usr/bin/pipe [perms=0755]
${QNX_TARGET}/bin/ksh [perms=0750]
