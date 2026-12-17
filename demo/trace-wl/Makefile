# foundry-trace-wl - Makefile for QNX 8.0 (Phase 11 demo workload 3).
#
# Build:
#   make              # ARCH=x86_64 (default)
#   make ARCH=aarch64
#   make clean
#   make install DESTDIR=<path>
#
# The tracelogger workload links no special libraries: TraceEvent
# and the pulse/timer APIs are part of QNX libc, and there is no
# separate -lpthread/-lrt on QNX (§11.0). See hello-qnx/Makefile
# for the common qcc flag rationale.

QCC       ?= $(QNX_HOST)/usr/bin/qcc
ARCH      ?= x86_64
TARGET    := foundry-trace-wl
BIN_DIR   := bin/$(ARCH)
BIN       := $(BIN_DIR)/$(TARGET)

ifeq ($(ARCH),aarch64)
VARIANT   := -Vgcc_ntoaarch64le
LIBARCH   := aarch64le
else
VARIANT   := -Vgcc_ntox86_64
LIBARCH   := x86_64
endif

QFLAGS    := -std=c11 -Wall -Wextra -g -O0 -D_QNX_SOURCE=1 $(VARIANT) \
             -I$(QNX_TARGET)/usr/include
LDFLAGS   := -L$(QNX_TARGET)/$(LIBARCH)/lib -L$(QNX_TARGET)/$(LIBARCH)/usr/lib
LDLIBS    :=

SRCS      := trace-wl.c

.PHONY: all clean install
all: $(BIN)

$(BIN): $(SRCS) | $(BIN_DIR)
	$(QCC) $(QFLAGS) -o $@ $(SRCS) $(LDFLAGS) $(LDLIBS)

$(BIN_DIR):
	mkdir -p $(BIN_DIR)

clean:
	rm -rf bin

install: $(BIN)
	mkdir -p $(DESTDIR)
	cp $(BIN) $(DESTDIR)/
