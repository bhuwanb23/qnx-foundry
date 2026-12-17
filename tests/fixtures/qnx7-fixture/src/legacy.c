/* Legacy SDP 7.x translation unit planting one firing sample for
 * every Source-class migrate pattern (see patterns.rs SAMPLES).
 * Line comments tag the pattern each construct triggers. */
#include <io-pkt/nw_ddk.h>     /* MIGRATE-NET-003 */
#include <sys/qnet.h>          /* MIGRATE-QNET-001 */
#include <sys/slog.h>          /* MIGRATE-LOG-001 */
#include <sys/slogcodes.h>     /* MIGRATE-LOG-008 */
#include <ado_dma.h>           /* MIGRATE-AUD-002 */
#include <hw/pci.h>            /* MIGRATE-DRV-003 */

extern void *dlopen(const char *name, int flags);
extern int madvise(void *addr, unsigned long len, int advice);

#if __LIBC_MINOR__ <= 5        /* MIGRATE-LIBC-003 */
int legacy_libc_path(void) { return 5; }
#endif

int legacy_network(void)
{
    npt_register(0);                               /* MIGRATE-NET-005 */
    QnetPathResolve(0, 0);                         /* MIGRATE-QNET-002 */
    netmgr_node_attach(0);                         /* MIGRATE-QNET-005 */
    int node = ND_LOCAL_NODE;                      /* MIGRATE-QNET-004 */
    nd_query(0);
    const char *remote = "/net/node0/dev/ser1";    /* MIGRATE-QNET-003 */
    return node + (remote != 0);
}

void *legacy_loader(void)
{
    void *h = dlopen("libc.so.5", 1);              /* MIGRATE-LIBC-005 (+LIBC-001) */
    const char *loader = "ldqnx.so.2";             /* MIGRATE-LIBC-002 */
    return h != 0 ? h : (void *)loader;
}

unsigned legacy_platform(void)
{
    void *q = _SYSPAGE_ENTRY(qtime);               /* MIGRATE-PROC-003 */
    int sched = POSIX_SPAWN_SETSCHEDULER;          /* MIGRATE-PROC-004 */
    int single = (sysconf(_SC_NPROCESSORS_ONLN) == 1); /* MIGRATE-PROC-005 */
    int mask = ThreadCtl(_NTO_TCTL_RUNMASK, 0x3);  /* MIGRATE-PROC-006 */
    return (q != 0) + sched + single + mask;
}

void legacy_logging(void)
{
    slogf(_SLOG_SETCODE(1, 2), 1, "ready");        /* MIGRATE-LOG-002 (+LOG-007) */
    syslog(6, "ready");                            /* MIGRATE-LOG-003 */
    int sev = SLOG_INFO;                           /* MIGRATE-LOG-004 */
    slog_init();                                   /* MIGRATE-LOG-005 */
    (void)sev;
}

int legacy_drivers(void)
{
    pci_attach(1);                                 /* MIGRATE-DRV-001 */
    pci_attach_device(1);                          /* MIGRATE-DRV-002 */
    pci_read_config32(0);                          /* MIGRATE-DRV-004 */
    pci_server_lookup_next(0);                     /* MIGRATE-DRV-006 */
    return 0;
}

void *legacy_misc(void)
{
    void *m = mmap(0, 9, 3, MAP_SHARED | MAP_NOSYNC, -1, 0); /* MIGRATE-MISC-001 */
    unsigned long long now = ClockCycles();        /* MIGRATE-MISC-002 */
    ThreadCtl(_NTO_TCTL_IO_PRIV, 0);               /* MIGRATE-MISC-003 */
    ChannelCreate(_NTO_CHF_FIXED_PRIORITY);        /* MIGRATE-MISC-004 */
    name_attach(0, "svc", 0);                      /* MIGRATE-MISC-005 */
    const char *legacy_path = "/boot/sys/procnto"; /* MIGRATE-MISC-006 */
    spawnl(0, "x", 0);                             /* MIGRATE-MISC-007 */
    return m != 0 ? m : (void *)(now + (unsigned long long)(legacy_path != 0));
}
