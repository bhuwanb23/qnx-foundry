#!/bin/sh
# MIGRATE-NET-006: mount -t io-pkt invocation (own file: same-line
# NET-001/NET-004 candidates would dedupe it away in startup.sh)
mount -t io-pkt /dev/io-net
