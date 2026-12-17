/* Socket call sites for the linker rule and sockopt guard rules. */
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <sys/socket.h>
#include <unistd.h>

int open_server(int port)
{
    int fd = socket(AF_INET, SOCK_STREAM, 0);     /* Rule 1 (linker) */
    int one = 1;
    setsockopt(fd, SOL_SOCKET, SO_REUSEPORT, &one, sizeof(one)); /* Rule 22 */
    setsockopt(fd, IPPROTO_TCP, TCP_FASTOPEN, &one, sizeof(one)); /* Rule 20 */

    struct sockaddr_in addr;
    addr.sin_family = AF_INET;
    addr.sin_port = htons((unsigned short)port);
    bind(fd, (struct sockaddr *)&addr, sizeof(addr));   /* Rule 1 */
    listen(fd, 4);                                       /* Rule 1 */
    struct tcp_info info;
    setsockopt(fd, IPPROTO_TCP, TCP_INFO, &info, sizeof(info));   /* Rule 21 */
    return fd;
}
