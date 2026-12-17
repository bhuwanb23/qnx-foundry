#ifndef FIXTURE_APP_H
#define FIXTURE_APP_H

/* Rule 23: GNU feature macro without the QNX feature macro (context rule). */
#define _GNU_SOURCE 1

#include <stddef.h>

/* Rule 27: malloc.h is a glibc-ism; QNX declares malloc in stdlib.h. */
#include <malloc.h>
/* Rule 28: features.h does not exist on QNX. */
#include <features.h>
/* Rule 26: elf.h lives under sys/ on QNX. */
#include <elf.h>
/* Rule 29: execinfo.h backtrace API is glibc-only. */
#include <execinfo.h>
/* Rule 12: linux/futex.h does not exist on QNX. */
#include <linux/futex.h>
/* Rule 25: linux/*.h kernel headers do not exist on QNX. */
#include <linux/limits.h>

#endif /* FIXTURE_APP_H */
