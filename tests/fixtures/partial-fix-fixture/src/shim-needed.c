/* Partial-fix fixture (§12.1.2): only violations whose rules carry
 * a shim-mode variant (libqnxcompat) rather than a pure patch fix —
 * rules 5, 6, 8, 9, 13, 15, 16 and 19 of the 37-rule database.
 * The porter must identify these, recommend the shim includes, and
 * report them completely without crashing. */
#include <sys/epoll.h>    /* Rule 5: shim-mode epoll header */
#include <sys/eventfd.h>  /* Rule 6: shim-mode eventfd header */
#include <sys/signalfd.h> /* Rule 8: shim is manual guidance */

#include <sys/socket.h>

extern int memfd_create(const char *name, unsigned int flags);
extern int getrandom(void *buf, unsigned long len, unsigned int flags);
extern int accept4(int fd, void *addr,void *len, int flags);

int shim_needed(int listen_fd)
{
    int ep = epoll_create1(0);                    /* Rule 5 */
    int efd = eventfd(0, 0);                      /* Rule 6 */
    int mfd = memfd_create("partial", 0);         /* Rule 9 */
    unsigned char entropy[8];
    getrandom(entropy, sizeof(entropy), 0);       /* Rule 13 */
    int client = accept4(listen_fd, 0, 0, 0);     /* Rule 15 */
    int pipefds[2];
    /* Rule 16 (pipe2): declared via unistd on Linux. */
    extern int pipe2(int pipefd[2], int flags);
    pipe2(pipefds, 0);
    send(client, "x", 1, MSG_NOSIGNAL);           /* Rule 19 */
    return ep + efd + mfd + client + pipefds[0];
}
