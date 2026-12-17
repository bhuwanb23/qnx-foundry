/* Rule 24 site: a __linux__ block with no __QNX__ branch anywhere
 * in this file. The guarded epoll include at the bottom is the
 * must-not-touch plant for guard-aware patching (IT-PORT-010):
 * violations inside #ifdef __linux__ must survive the patcher. */

int platform_hook(void)
{
    int rc = 0;
#ifdef __linux__
    /* Linux-only fast path with no QNX branch. */
    rc = 7;
#endif
    return rc;
}

#ifdef __linux__
#include <sys/epoll.h>
#endif
