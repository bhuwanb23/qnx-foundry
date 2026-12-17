#!/bin/sh
# MIGRATE-NET-004: io-net service name reference
io-net -ptcpip &
# MIGRATE-NET-006: mount -t io-pkt invocation (also fires NET-001)
mount -t io-pkt /dev/io-net
# MIGRATE-NET-001 + MIGRATE-NET-007: io-pkt present, ifconfig en0
io-pkt &
ifconfig en0 up
# MIGRATE-UTIL-001: qtalk reference
qtalk -m /dev/ser1
# MIGRATE-UTIL-002: qconn reference
qconn 8000
# MIGRATE-UTIL-006: pidin -p invocation
pidin -p
# MIGRATE-LIBC-001: hardcoded libc.so.5 reference
export LD_PRELOAD=libc.so.5
