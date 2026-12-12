# libqnxcompat - QNX target C library (built with qcc, never host gcc for proof).
# Phase 0 skeleton: builds a static and a shared archive from src/*.c.
# `make host` uses the host C compiler for a syntax check only; it is not proof.
# Real proof needs SDP 8.0: qcc -Vgcc_ntox86_64 (or -Vgcc_ntoaarch64le) + QEMU run.

CC ?= qcc
CFLAGS ?= -std=c11 -Wall -Wextra -O2
AR ?= ar
BUILD = build
SRC = $(wildcard src/*.c)
OBJ = $(patsubst src/%.c,$(BUILD)/%.o,$(SRC))

.PHONY: all qnx host clean
all: qnx

qnx: $(BUILD)/libqnxcompat.a $(BUILD)/libqnxcompat.so
	@echo "Built QNX artifacts in $(BUILD)/ (check with: file $(BUILD)/libqnxcompat.so)"

$(BUILD)/%.o: src/%.c | $(BUILD)
	$(CC) $(CFLAGS) -Iinclude -c $< -o $@

$(BUILD)/libqnxcompat.a: $(OBJ)
	$(AR) rcs $@ $^

$(BUILD)/libqnxcompat.so: $(OBJ)
	$(CC) -shared -o $@ $^

host:
	$(MAKE) CC=cc CFLAGS="-std=c11 -Wall -Wextra -O0 -g" BUILD=build-host qnx

$(BUILD) build-host:
	mkdir -p $@

clean:
	rm -rf build build-host
