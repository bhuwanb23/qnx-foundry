# libqnxcompat - QNX 8.0 target C library (Phase 4, section 4.11).
#
# Must be built with qcc from QNX SDP 8.0: the library uses QNX-native
# APIs (ChannelCreate, MsgReceivePulse, ThreadCtl, ...), so a host GCC
# cannot build the real library and the Linux CI cannot build it.
# `make host` is only a host-compiler syntax check; it is not proof.
#
# Usage: source your SDP 8.0 environment, then:
#   make                 # all = static + shared for x86_64 and aarch64le
#   make static | shared
#   make install DESTDIR=/path/to/sysroot [ARCH=x86_64|aarch64le]
#   make test            # build x86_64 tests (runs them only on QNX)
#   make clean
# Debug builds: make DEBUG=1 ... adds -g -O0 (release -O2 has no -g).

CC ?= qcc
AR ?= ar
CFLAGS ?= -std=c11 -Wall -Wextra -Wno-unused-parameter -O2 -D_QNX_SOURCE
ifneq ($(filter 1 true yes,$(DEBUG)),)
CFLAGS += -g -O0
endif
PICFLAGS = -fPIC
DL_LIB = -ldl

SRC = $(wildcard src/*.c)
HDR = $(wildcard include/qnxcompat/*.h) $(wildcard src/internal/*.h)

ARCHES = x86_64 aarch64le
# Architecture installed to <DESTDIR>/lib/ directly; both architectures
# are always installed under <DESTDIR>/lib/<arch>/.
ARCH ?= x86_64

.PHONY: all static shared install clean test test-runtime host qnx-host help

all: static shared

static: $(foreach a,$(ARCHES),build/$(a)/libqnxcompat.a)

shared: $(foreach a,$(ARCHES),build/$(a)/libqnxcompat.so)

arch_flag = $(if $(filter x86_64,$(1)),-Vgcc_ntox86_64,-Vgcc_ntoaarch64le)

define arch_rules
build/$(1)/%.o: src/%.c $(HDR) | build/$(1)
	$$(CC) $$(call arch_flag,$(1)) $$(CFLAGS) $$(PICFLAGS) -Iinclude -c $$< -o $$@

build/$(1)/libqnxcompat.a: $$(patsubst src/%.c,build/$(1)/%.o,$$(SRC))
	$$(AR) rcs $$@ $$^

build/$(1)/libqnxcompat.so: $$(patsubst src/%.c,build/$(1)/%.o,$$(SRC))
	$$(CC) $$(call arch_flag,$(1)) -shared -Wl,-soname,libqnxcompat.so -o $$@ $$^ $$(DL_LIB)
endef

# arch_rules must be defined before it is called by foreach/eval.
$(foreach a,$(ARCHES),$(eval $(call arch_rules,$(a))))

build/x86_64 build/aarch64le:
	mkdir -p $@

install: all
	@if [ -z "$(DESTDIR)" ]; then \
		echo "usage: make install DESTDIR=<path> [ARCH=x86_64|aarch64le]" >&2; \
		exit 1; \
	fi
	mkdir -p $(DESTDIR)/include/qnxcompat $(DESTDIR)/lib
	cp include/qnxcompat/*.h $(DESTDIR)/include/qnxcompat/
	cp build/$(ARCH)/libqnxcompat.a $(DESTDIR)/lib/
	cp build/$(ARCH)/libqnxcompat.so $(DESTDIR)/lib/
	for a in $(ARCHES); do \
		mkdir -p $(DESTDIR)/lib/$$a; \
		cp build/$$a/libqnxcompat.a $(DESTDIR)/lib/$$a/; \
		cp build/$$a/libqnxcompat.so $(DESTDIR)/lib/$$a/; \
	done
	@echo "Installed headers to $(DESTDIR)/include/qnxcompat/; $(ARCH) libs to $(DESTDIR)/lib/; all archs under $(DESTDIR)/lib/<arch>/"

TESTS = $(patsubst tests/test_%.c,build/x86_64/test_%,$(wildcard tests/test_*.c))

# Build the QNX x86_64 test programs. They link the static library
# directly, so no shared-library path is needed at run time. Running a
# QNX binary needs a QNX target: only when make itself runs on QNX does
# this target execute them. Otherwise run each built test on QNX/QEMU
# and check its exit code (the verdict).
test: $(TESTS)
	@if [ "$$(uname -s 2>/dev/null)" = "QNX" ]; then \
		for t in $(TESTS); do \
			echo "== $$t =="; \
			$$t || exit $$?; \
		done; \
	else \
		echo "Built tests: $(TESTS)"; \
		echo "Run them on QNX/QEMU; each exit code is the verdict."; \
	fi

build/x86_64/test_%: tests/test_%.c build/x86_64/libqnxcompat.a $(HDR) | build/x86_64
	$(CC) -Vgcc_ntox86_64 $(CFLAGS) -pthread -Iinclude -Itests $< build/x86_64/libqnxcompat.a $(DL_LIB) -o $@

RUNTIME_TESTS = $(patsubst tests-runtime/test_%.c,build/x86_64/test_%,$(wildcard tests-runtime/test_*.c))

# Phase 16 runtime validation suite (section 16.2): PASS/FAIL/SKIP
# protocol on a QNX target. The tests-runtime pattern rule below is
# tried only when tests/test_<name>.c does not exist (make falls
# through pattern rules whose prerequisites cannot be made).
# Verdicts are recorded in docs/validation/libqnxcompat-runtime.md.
test-runtime: $(RUNTIME_TESTS)
	@if [ "$$(uname -s 2>/dev/null)" = "QNX" ]; then \
		for t in $(RUNTIME_TESTS); do \
			echo "== $$t =="; \
			$$t || exit $$?; \
		done; \
	else \
		echo "Built runtime tests: $(RUNTIME_TESTS)"; \
		echo "Run them on QNX/QEMU; record PASS/FAIL/SKIP lines."; \
	fi

build/x86_64/test_%: tests-runtime/test_%.c build/x86_64/libqnxcompat.a $(HDR) | build/x86_64
	$(CC) -Vgcc_ntox86_64 $(CFLAGS) -pthread -Iinclude -Itests-runtime $< build/x86_64/libqnxcompat.a $(DL_LIB) -o $@

# Host syntax check only (not QNX proof). Compiles for the host C
# compiler to catch syntax errors; it cannot prove QNX behaviour.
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
	@echo "make / make all      - static + shared libs for x86_64 and aarch64le (needs SDP 8.0/qcc)"
	@echo "make static          - static libs only"
	@echo "make shared          - shared libs only"
	@echo "make install DESTDIR=<path> [ARCH=x86_64|aarch64le]"
	@echo "                     - headers to <path>/include/qnxcompat, chosen-arch libs to <path>/lib,"
	@echo "                       all arch libs under <path>/lib/<arch>/"
	@echo "make test            - build x86_64 tests; run on QNX/QEMU (runs locally only on QNX)"
	@echo "make host            - host-compiler syntax check only (not proof)"
	@echo "make clean           - remove build/ and build-host/"
	@echo "make DEBUG=1 ...     - add -g -O0 for debug builds"
