#include <hw/pci.h>
#include "sys/slog.h"

static int handler(void *area, int id) {
    (void)area;
    (void)id;
    return 0;
}

int init_driver(void) {
    void *h = pci_attach(0, 0);
    int id = InterruptAttach(5, handler, 0, 0, 0);
    slogf(SLOG_DEBUG, "ready");
    (void)h;
    return id;
}
