# foundry-resmgr - Makefile for QNX 8.0 (Phase 11 demo workload 2).
#
# Build:
#   make              # ARCH=x86_64 (default)
#   make ARCH=aarch64
#   make clean
#   make install DESTDIR=<path>
#
# Produces both binaries from one Makefile: the resource manager
# server (foundry-resmgr-server) and its test client
# (foundry-resmgr-client). See the Phase 11 header notes in
# hello-qnx/Makefile for the common qcc flag rationale (§11.0).

QCC       ?= $(QNX_HOST)/usr/bin/qcc
ARCH      ?= x86_64
SERVER    := foundry-resmgr-server
CLIENT    := foundry-resmgr-client
BIN_DIR   := bin/$(ARCH)
SERVER_BIN := $(BIN_DIR)/$(SERVER)
CLIENT_BIN := $(BIN_DIR)/$(CLIENT)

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
# Resource manager framework: dispatch + resmgr + iofunc support.
# (The client is plain POSIX and needs no extra libraries.)
LDLIBS_SERVER := -lresmgr -ldispatch -lio

.PHONY: all clean install
all: $(SERVER_BIN) $(CLIENT_BIN)

$(SERVER_BIN): server.c | $(BIN_DIR)
	$(QCC) $(QFLAGS) -o $@ server.c $(LDFLAGS) $(LDLIBS_SERVER)

$(CLIENT_BIN): client.c | $(BIN_DIR)
	$(QCC) $(QFLAGS) -o $@ client.c $(LDFLAGS)

$(BIN_DIR):
	mkdir -p $(BIN_DIR)

clean:
	rm -rf bin

install: $(SERVER_BIN) $(CLIENT_BIN)
	mkdir -p $(DESTDIR)
	cp $(SERVER_BIN) $(CLIENT_BIN) $(DESTDIR)/
