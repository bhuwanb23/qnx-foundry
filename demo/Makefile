# demo - build all Phase 11 QNX demo workloads (§11.0).
#
#   make               # ARCH=x86_64 (default)
#   make ARCH=aarch64
#   make clean
#   make install DESTDIR=<path>
#
# This is the single command a correctly installed QNX SDP 8.0
# must satisfy: every workload compiles warning-free, or the
# combined verdict says which one failed.

ARCH      ?= x86_64
WORKLOADS := hello-qnx resmgr trace-wl

.PHONY: all clean install
all:
	@failed=""; \
	for w in $(WORKLOADS); do \
		if $(MAKE) -C $$w ARCH=$(ARCH) all; then \
			echo "OK   $$w ($(ARCH))"; \
		else \
			echo "FAIL $$w ($(ARCH))"; failed="$$failed $$w"; \
		fi; \
	done; \
	if [ -n "$$failed" ]; then \
		echo "demo build FAILED (ARCH=$(ARCH)):$$failed"; exit 1; \
	fi; \
	echo "demo build: all workloads OK ($(ARCH))"

clean:
	@for w in $(WORKLOADS); do $(MAKE) -C $$w ARCH=$(ARCH) clean; done

install:
	@for w in $(WORKLOADS); do $(MAKE) -C $$w ARCH=$(ARCH) install DESTDIR=$(DESTDIR); done
