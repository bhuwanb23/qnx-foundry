/* InterruptAttach was removed in SDP 8.0; this comment must not fire. */
#ifdef __QNX__
int guarded_attach(void) {
    return InterruptAttachArray(0, 0, 0, 0);
}
#endif
