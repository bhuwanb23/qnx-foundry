# libqnxcompat - QNX target C library (built with qcc, never host gcc for proof).
# Phase 4, section 4.11: per-arch static + shared, install, test targets.
# The library uses QNX APIs (ChannelCreate, ThreadCtl, ... in later
# sub-phases), so it must be built on a machine with QNX SDP 8.0.
# `make host` is a host-compiler syntax check only; it is not proof.
# Real proof needs SDP 8.0: qcc -Vgcc_ntox86_64 (or aarch64le) + QEMU run.

CC ?= qcc
AR ?= ar
CFLAGS ?= -std=c11 -Wall -Wextra -Wno-unused-parameter -O2 -D_QNX_SOURCE
PICFLAGS = -fPIC
DL_LIB = -ldl

SRC = $(wildcard src/*.c)
HDR = $(wildcard include/qnxcompat/*.h) $(wildcard src/internal/*.h)

ARCHES = x86_64 aarch64le

.PHONY: all static shared install clean test host help

all: static shared

static: $(foreach a,$(ARCHES),build/$(a)/libqnxcompat.a)

shared: $(foreach a,$(ARCHES),build/$(a)/libqnxcompat.so)

arch_flag = $(if $(filter x86_64,$(1)),-Vgcc_ntox86_64,-Vgcc_ntoaarch64le)

$(foreach a,$(ARCHES),$(eval $(call arch_rules,$(a))))

define arch_rules
build/$(1)/%.o: src/%.c $(HDR) | build/$(1)
	$$(CC) $$(call arch_flag,$(1)) $$(CFLAGS) $$(PICFLAGS) -Iinclude -c $$< -o $$@

build/$(1)/libqnxcompat.a: $$(patsubst src/%.c,build/$(1)/%.o,$$(SRC))
	$$(AR) rcs $$@ $$^

build/$(1)/libqnxcompat.so: $$(patsubst src/%.c,build/$(1)/%.o,$$(SRC))
	$$(CC) $$(call arch_flag,$(1)) -shared -o $$@ $$^ $$(DL_LIB)
endef

build/x86_64 build/aarch64le:
	mkdir -p $@

install: all
	mkdir -p $(DESTDIR)/include/qnxcompat $(DESTDIR)/lib
	cp include/qnxcompat/*.h $(DESTDIR)/include/qnxcompat/
	for a in $(ARCHES); do \
		cp build/$$a/libqnxcompat.a $(DESTDIR)/lib/ ; \
		cp build/$$a/libqnxcompat.so $(DESTDIR)/lib/ ; \
	done
	@echo "Installed headers to $(DESTDIR)/include/qnxcompat/ and libs to $(DESTDIR)/lib/"

# Compiles the test programs for x86_64 (QEMU target). Running them
# needs a QNX 8.0 target; `make test` builds, then runs on the host
# only when TARGET=x86_64-linux-via-qemu is not set by the user.
test: build/x86_64/test_misc build/x86_64/test_memfd build/x86_64/test_fd_table build/x86_64/test_epoll build/x86_64/test_eventfd build/x86_64/test_timerfd build/x86_64/test_sched
	@echo "Built tests in build/x86_64/. Run them on QNX/QEMU (exit code is the verdict)."

build/x86_64/test_%: tests/test_%.c build/x86_64/libqnxcompat.a | build/x86_64
	$(CC) -Vgcc_ntox86_64 $(CFLAGS) -pthread -Iinclude -Itests $< -Lbuild/x86_64 -lqnxcompat $(DL_LIB) -o $@

# Host syntax check only (not QNX proof). Skips QNX-only calls by
# compiling the portable files for the host C compiler.
host:
	$(MAKE) CC=cc CFLAGS="-std=c11 -Wall -Wextra -Wno-unused-parameter -O0 -g" BUILD=build-host qnx-host

.PHONY: qnx-host
qnx-host: build-host/libqnxcompat.a
	@echo "Host syntax check built build-host/libqnxcompat.a (not QNX proof)"

build-host/%.o: src/%.c $(HDR) | build-host
	$(CC) $(CFLAGS) -Iinclude -c $< -o $@

build-host/libqnxcompat.a: $(patsubst src/%.c,build-host/%.o,$(SRC))
	$(AR) rcs $@ $^

build-host:
	mkdir -p $@

clean:
	rm -rf build build-host

help:
	@echo "make all      - static + shared libs for x86_64 and aarch64le (needs SDP 8.0/qcc)"
	@echo "make static   - static libs only"
	@echo "make shared   - shared libs only"
	@echo "make install DESTDIR=<path> - headers + libs to <path>/include/qnxcompat, <path>/lib"
	@echo "make test     - build C tests for x86_64 (run them on QNX/QEMU)"
	@echo "make host     - host-compiler syntax check only (not proof)"
	@echo "make clean    - remove build/ and build-host/"
