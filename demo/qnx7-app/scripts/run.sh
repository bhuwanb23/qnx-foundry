#!/bin/sh
LD_PRELOAD=/usr/lib/libc.so.5 ./app
cp libc.so.5 backup/
