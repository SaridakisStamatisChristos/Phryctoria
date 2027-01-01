/* TEST AID, never for a real unit. Carries SCTP messages over TCP, so that a 5G
 * core and a simulated base station can meet on a kernel built without SCTP.
 *   cc -shared -fPIC -o sctp.so sctp_over_tcp.c -ldl && LD_PRELOAD=./sctp.so ... */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <netinet/in.h>
#include <netinet/sctp.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <pthread.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

#define MAX_FD 65536
#define REAL(name) ((typeof(&name))dlsym(RTLD_NEXT, #name))
enum { NONE, SCTP, CLOSED };
static char kind[MAX_FD];
static pthread_mutex_t sending = PTHREAD_MUTEX_INITIALIZER;
struct head { uint32_t len, ppid; uint16_t stream, up; };

static int ours(int fd) { return fd >= 0 && fd < MAX_FD && kind[fd] != NONE; }

static int all(int fd, char *p, size_t n, int out) {
  while (n) {
    ssize_t r = out ? REAL(send)(fd, p, n, MSG_NOSIGNAL) : REAL(recv)(fd, p, n, 0);
    if (r > 0) { p += r; n -= r; continue; }
    if (r < 0 && errno == EINTR) continue;
    if (r < 0 && errno == EAGAIN) {
      struct pollfd w = {fd, out ? POLLOUT : POLLIN, 0};
      poll(&w, 1, 1000);
      continue;
    }
    return -1;
  }
  return 0;
}
static int put(int fd, const void *msg, uint32_t len, uint32_t ppid, uint16_t stream, uint16_t up) {
  struct head h = {len, ppid, stream, up};
  pthread_mutex_lock(&sending);
  int r = all(fd, (char *)&h, sizeof h, 1) || (len && all(fd, (char *)msg, len, 1)) ? -1 : (int)len;
  pthread_mutex_unlock(&sending);
  return r;
}
static void begin(int fd) {
  int on = 1;
  kind[fd] = SCTP;
  REAL(setsockopt)(fd, IPPROTO_TCP, TCP_NODELAY, &on, sizeof on);
  put(fd, NULL, 0, 0, 0, 1); /* tells the other side that the association is up */
}

int socket(int family, int type, int proto) {
  if (proto != IPPROTO_SCTP) {
    int fd = REAL(socket)(family, type, proto);
    /* The simulated phone opens a spare IPv6 socket even when it never uses it. */
    return fd < 0 && errno == EAFNOSUPPORT && family == AF_INET6 ? REAL(socket)(AF_INET, type, proto) : fd;
  }
  int flags = type & (SOCK_NONBLOCK | SOCK_CLOEXEC), fd = REAL(socket)(family, SOCK_STREAM | flags, IPPROTO_TCP);
  if (fd >= 0 && fd < MAX_FD) kind[fd] = SCTP;
  return fd;
}
int close(int fd) {
  if (fd >= 0 && fd < MAX_FD) kind[fd] = NONE;
  return REAL(close)(fd);
}
int connect(int fd, const struct sockaddr *a, socklen_t n) {
  int r = REAL(connect)(fd, a, n);
  if (ours(fd) && r < 0 && errno == EINPROGRESS) {
    struct pollfd w = {fd, POLLOUT, 0};
    int e = 0;
    socklen_t l = sizeof e;
    poll(&w, 1, 3000);
    REAL(getsockopt)(fd, SOL_SOCKET, SO_ERROR, &e, &l);
    if (e) { errno = e; return -1; }
    r = 0;
  }
  if (ours(fd) && r == 0) begin(fd);
  return r;
}
int accept(int fd, struct sockaddr *a, socklen_t *n) {
  int c = REAL(accept)(fd, a, n);
  if (ours(fd) && c >= 0) begin(c);
  return c;
}
int getsockopt(int fd, int level, int name, void *v, socklen_t *n) {
  if (level != IPPROTO_SCTP) return REAL(getsockopt)(fd, level, name, v, n);
  memset(v, 0, *n);
  if (name == SCTP_STATUS) {
    struct sctp_status *s = v;
    s->sstat_assoc_id = 1;
    s->sstat_instrms = s->sstat_outstrms = 10;
  }
  return 0;
}
int setsockopt(int fd, int level, int name, const void *v, socklen_t n) {
  return level == IPPROTO_SCTP ? 0 : REAL(setsockopt)(fd, level, name, v, n);
}
int sctp_bindx(int fd, struct sockaddr *a, int count, int flags) {
  (void)count, (void)flags;
  return bind(fd, a, a->sa_family == AF_INET6 ? sizeof(struct sockaddr_in6) : sizeof(struct sockaddr_in));
}
int sctp_connectx(int fd, struct sockaddr *a, int count, sctp_assoc_t *id) {
  (void)count;
  if (id) *id = 1;
  return connect(fd, a, a->sa_family == AF_INET6 ? sizeof(struct sockaddr_in6) : sizeof(struct sockaddr_in));
}
int sctp_sendmsg(int fd, const void *msg, size_t len, struct sockaddr *to, socklen_t tolen, uint32_t ppid,
                 uint32_t flags, uint16_t stream, uint32_t ttl, uint32_t context) {
  (void)to, (void)tolen, (void)ttl, (void)context;
  if (flags & SCTP_EOF) return shutdown(fd, SHUT_WR);
  return put(fd, msg, len, ppid, stream, 0);
}
int sctp_recvmsg(int fd, void *msg, size_t len, struct sockaddr *from, socklen_t *fromlen,
                 struct sctp_sndrcvinfo *info, int *flags) {
  struct head h;
  if (from && fromlen) getpeername(fd, from, fromlen);
  if (info) memset(info, 0, sizeof *info);
  *flags = MSG_EOR;
  ssize_t first = REAL(recv)(fd, &h, 1, 0);
  if (first < 0 && errno != ECONNRESET) return -1;
  if (first <= 0 || all(fd, (char *)&h + 1, sizeof h - 1, 0) || h.len > len) {
    if (kind[fd] == CLOSED) return 0;
    kind[fd] = CLOSED;
    struct sctp_assoc_change *c = msg;
    memset(c, 0, sizeof *c);
    c->sac_type = SCTP_ASSOC_CHANGE, c->sac_length = sizeof *c, c->sac_state = SCTP_COMM_LOST, c->sac_assoc_id = 1;
    *flags |= MSG_NOTIFICATION;
    return sizeof *c;
  }
  if (h.up) {
    struct sctp_assoc_change *c = msg;
    memset(c, 0, sizeof *c);
    c->sac_type = SCTP_ASSOC_CHANGE, c->sac_length = sizeof *c, c->sac_state = SCTP_COMM_UP, c->sac_assoc_id = 1;
    c->sac_inbound_streams = c->sac_outbound_streams = 10;
    *flags |= MSG_NOTIFICATION;
    return sizeof *c;
  }
  if (all(fd, msg, h.len, 0)) return -1;
  if (info) info->sinfo_ppid = h.ppid, info->sinfo_stream = h.stream, info->sinfo_assoc_id = 1;
  return h.len;
}
