# Workload build with the QNX compiler. Proof needs SDP 8.0 + QEMU run.
CC ?= qcc
CFLAGS ?= -std=c11 -Wall -Wextra -O2

all: hello

hello: main.c
	$(CC) $(CFLAGS) -o $@ $<

clean:
	rm -f hello
