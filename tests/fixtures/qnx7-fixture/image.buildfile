[virtual x86_64]
${QNX_TARGET}/procnto-smp-instr

[image]
# MIGRATE-NET-001: io-pkt service name reference
${QNX_TARGET}/usr/sbin/io-pkt -ptcpip
# MIGRATE-NET-002: devnp-* driver module reference
${QNX_TARGET}/lib/devnp-e1000.so
# MIGRATE-UTIL-003: devi-* input driver reference
${QNX_TARGET}/usr/sbin/devi-hirun -d kbd
# MIGRATE-UTIL-004: io-hid legacy configuration syntax
${QNX_TARGET}/usr/sbin/io-hid
# MIGRATE-UTIL-005: io-blk reference with legacy startup parameters
${QNX_TARGET}/usr/sbin/io-blk
# MIGRATE-QNET-006: npm-qnet module reference
${QNX_TARGET}/usr/sbin/npm-qnet
# MIGRATE-PROC-001: bare procnto binary name
${QNX_TARGET}/procnto
# MIGRATE-PROC-002: procnto-smp without the -instr suffix
${QNX_TARGET}/procnto-smp
# MIGRATE-LOG-006: slogger (v1) service name
${QNX_TARGET}/usr/sbin/slogger

[+script]
io-pkt -ptcpip &
devi-hirun kbd &
npm-qnet &
slogger &
