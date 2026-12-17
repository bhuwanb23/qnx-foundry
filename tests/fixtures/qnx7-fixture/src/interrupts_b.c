/* SIGEV_INTR used without any InterruptAttach in this file
 * (MIGRATE-INT-004 — kept separate from interrupts_a.c on purpose:
 * the context modifier distinguishes the two patterns). */

int legacy_sigev_only(void)
{
    return SIGEV_INTR(&ev);                        /* MIGRATE-INT-004 */
}
