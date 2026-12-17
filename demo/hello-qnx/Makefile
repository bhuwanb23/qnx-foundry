# hello-qnx - Makefile for QNX 8.0 (Phase 11 demo workload 1).
#
# Build:
#   make              # ARCH=x86_64 (default)
#   make ARCH=aarch64
#   make clean
#   make install DESTDIR=<path>
#
# qcc is the QNX cross-compiler driver: it runs on the host and
# produces a QNX binary. -V selects the target variant; the sysroot
# include/lib paths are spelled out so host headers cannot shadow
# QNX headers. -O0 keeps the execution flow in traces readable;
# -D_QNX_SOURCE exposes QNX-native declarations (Phase 11, §11.0).

QCC       ?= $(QNX_HOST)/usr/bin/qcc
ARCH      ?= x86_64
TARGET    := hello-qnx
BIN_DIR   := bin/$(ARCH)
BIN       := $(BIN_DIR)/$(TARGET)

ifeq ($(ARCH),aarch64)
VARIANT   := -Vgcc_ntoaarch64le
LIBARCH   := aarch64le
else
VARIANT   := -Vgcc_ntox86_64
LIBARCH   := x86_64
endif

# Common Phase 11 flags (§11.0): warnings on, debug symbols in,
# no optimization, QNX extensions visible, explicit sysroot paths.
QFLAGS    := -std=c11 -Wall -Wextra -g -O0 -D_QNX_SOURCE=1 $(VARIANT) \
             -I$(QNX_TARGET)/usr/include
LDFLAGS   := -L$(QNX_TARGET)/$(LIBARCH)/lib -L$(QNX_TARGET)/$(LIBARCH)/usr/lib
# slogger2 API lives in -lslog2.
LDLIBS    := -lslog2

SRCS      := hello-qnx.c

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
