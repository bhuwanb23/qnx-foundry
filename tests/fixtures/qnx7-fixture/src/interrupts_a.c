/* Legacy interrupt model: InterruptAttach family (INT-001/002/003/005). */
extern int InterruptAttach(int vector, void *handler, void *area, int size, int flags);
extern int InterruptAttachArray(void *cfg, void *handler);
extern int InterruptWait(void);

static int handler(void) { return 0; }

int legacy_interrupts(void)
{
    InterruptAttach(1, handler, 0, 0, 0);          /* MIGRATE-INT-001 */
    SIGEV_INTR(&ev);                               /* MIGRATE-INT-002 */
    InterruptWait();                               /* MIGRATE-INT-003 */
    InterruptAttachArray(cfg, handler);            /* MIGRATE-INT-005 */
    return 0;
}
