#!/bin/sh
# Stop the QEMU instance that scripts/qemu-boot.sh started.
# Reads the process id from .qemu.pid and asks QEMU to shut down
# (SIGTERM), then removes the pid file so a second run cannot kill
# a recycled process id by mistake.
set -eu

if [ ! -f .qemu.pid ]; then
    echo "no .qemu.pid file; QEMU was not started by qemu-boot.sh (or already stopped)"
    exit 0
fi

PID=$(cat .qemu.pid)
if kill -0 "$PID" 2>/dev/null; then
    echo "Stopping QEMU (pid $PID) ..."
    kill "$PID"
    # Give QEMU a moment to exit cleanly before we report.
    sleep 2
    if kill -0 "$PID" 2>/dev/null; then
        echo "QEMU is still running; sending SIGKILL" >&2
        kill -9 "$PID" || true
    fi
else
    echo "QEMU pid $PID is not running; cleaning up the pid file"
fi
rm -f .qemu.pid
echo "Done."
