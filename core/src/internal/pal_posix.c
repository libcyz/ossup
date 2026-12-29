/* SPDX-License-Identifier: Apache-2.0 */
#ifdef __APPLE__
#define _DARWIN_C_SOURCE
#endif
#define _POSIX_C_SOURCE 200809L

#include "internal/pal.h"
#include "ossup.h"

#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <iconv.h>
#include <netdb.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <openssl/rand.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#ifdef __APPLE__
#include <ifaddrs.h>
#include <net/if.h>
#endif

#define PAL_READ_CHUNK  4096
#define PAL_RELAY_CHUNK 32768

int ossup_pal_config_dir(char *out, size_t cap)
{
	const char *base;
	int n;

	if (!out || cap < 2)
		return -OSSUP_EINVAL;

#ifdef __APPLE__
	base = getenv("HOME");
	if (!base || !base[0])
		return -OSSUP_ENOENT;
	n = snprintf(out, cap, "%s/Library/Application Support/com.callisto.ossup",
		     base);
#else
	base = getenv("XDG_CONFIG_HOME");
	if (base && base[0]) {
		n = snprintf(out, cap, "%s/com.callisto.ossup", base);
	} else {
		base = getenv("HOME");
		if (!base || !base[0])
			return -OSSUP_ENOENT;
		n = snprintf(out, cap, "%s/.config/com.callisto.ossup", base);
	}
#endif
	if (n < 0 || (size_t)n >= cap)
		return -OSSUP_ENOSPC;
	return OSSUP_OK;
}

int ossup_pal_mkdir_p(const char *path)
{
	char tmp[1024];
	size_t len;
	char *p;

	if (!path || !path[0])
		return -OSSUP_EINVAL;

	len = strlen(path);
	if (len >= sizeof(tmp))
		return -OSSUP_ENOSPC;
	memcpy(tmp, path, len + 1);

	while (len > 1 && tmp[len - 1] == '/')
		tmp[--len] = '\0';

	for (p = tmp + 1; *p; p++) {
		if (*p != '/')
			continue;
		*p = '\0';
		if (mkdir(tmp, 0700) < 0 && errno != EEXIST)
			return -OSSUP_EIO;
		*p = '/';
	}

	if (mkdir(tmp, 0700) < 0 && errno != EEXIST)
		return -OSSUP_EIO;
	return OSSUP_OK;
}

int ossup_pal_read_file(const char *path, struct ossup_buf *out)
{
	char chunk[PAL_READ_CHUNK];
	struct stat st;
	ssize_t n;
	int fd, ret = OSSUP_OK;

	if (!path || !out)
		return -OSSUP_EINVAL;

	ossup_buf_reset(out);
	fd = open(path, O_RDONLY);
	if (fd < 0)
		return errno == ENOENT ? -OSSUP_ENOENT : -OSSUP_EIO;

	if (fstat(fd, &st) == 0 && st.st_size > 0) {
		ret = ossup_buf_reserve(out, (size_t)st.st_size);
		if (ret < 0)
			goto err_fd;
	}

	for (;;) {
		n = read(fd, chunk, sizeof(chunk));
		if (n < 0) {
			if (errno == EINTR)
				continue;
			ret = -OSSUP_EIO;
			goto err_fd;
		}
		if (n == 0)
			break;
		ret = ossup_buf_append(out, chunk, (size_t)n);
		if (ret < 0)
			goto err_fd;
	}

err_fd:
	close(fd);
	return ret;
}

int ossup_pal_write_file_0600(const char *path, const void *data, size_t len)
{
	const uint8_t *p = data;
	size_t off = 0;
	ssize_t n;
	int fd, ret = OSSUP_OK;

	if (!path || (!data && len))
		return -OSSUP_EINVAL;

	fd = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0600);
	if (fd < 0)
		return -OSSUP_EIO;

	(void)fchmod(fd, 0600);

	while (off < len) {
		n = write(fd, p + off, len - off);
		if (n < 0) {
			if (errno == EINTR)
				continue;
			ret = -OSSUP_EIO;
			goto out_fd;
		}
		off += (size_t)n;
	}

out_fd:
	if (close(fd) < 0 && ret == OSSUP_OK)
		ret = -OSSUP_EIO;
	return ret;
}

int ossup_pal_remove_file(const char *path)
{
	if (!path)
		return -OSSUP_EINVAL;
	if (unlink(path) < 0 && errno != ENOENT)
		return -OSSUP_EIO;
	return OSSUP_OK;
}

int ossup_pal_mutex_init(struct ossup_mutex *mtx)
{
	return pthread_mutex_init(&mtx->m, NULL) == 0 ? OSSUP_OK : -OSSUP_EIO;
}

void ossup_pal_mutex_destroy(struct ossup_mutex *mtx)
{
	pthread_mutex_destroy(&mtx->m);
}

void ossup_pal_mutex_lock(struct ossup_mutex *mtx)
{
	pthread_mutex_lock(&mtx->m);
}

void ossup_pal_mutex_unlock(struct ossup_mutex *mtx)
{
	pthread_mutex_unlock(&mtx->m);
}

int ossup_pal_thread_spawn(ossup_thread_t *out, ossup_thread_fn fn,
			   void *arg, bool detached)
{
	pthread_t tid;
	int rc;

	rc = pthread_create(&tid, NULL, fn, arg);
	if (rc != 0)
		return -OSSUP_EIO;
	if (detached)
		pthread_detach(tid);
	if (out)
		*out = tid;
	return OSSUP_OK;
}

void ossup_pal_thread_join(ossup_thread_t thr)
{
	pthread_join(thr, NULL);
}

uint64_t ossup_pal_monotonic_sec(void)
{
	struct timespec ts;

	if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0)
		return 0;
	return (uint64_t)ts.tv_sec;
}

int ossup_pal_random_bytes(uint8_t *out, size_t len)
{
	if (!out || len == 0)
		return -OSSUP_EINVAL;
	return RAND_bytes(out, (int)len) == 1 ? OSSUP_OK : -OSSUP_EIO;
}

int ossup_pal_net_init(void)
{
	/* Prevent abrupt SIGPIPE termination when a local client drops mid-stream. */
	signal(SIGPIPE, SIG_IGN);
	return OSSUP_OK;
}

void ossup_pal_sock_close(ossup_sock_t s)
{
	if (s >= 0)
		close(s);
}

void ossup_pal_sock_set_timeouts(ossup_sock_t s, uint32_t ms)
{
	struct timeval tv;

	tv.tv_sec = (time_t)(ms / 1000U);
	tv.tv_usec = (suseconds_t)((ms % 1000U) * 1000U);
	setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
	setsockopt(s, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof(tv));
}

static void sock_set_nodelay(ossup_sock_t s)
{
	int one = 1;
	setsockopt(s, IPPROTO_TCP, TCP_NODELAY, &one, sizeof(one));
}

int ossup_pal_sock_send_all(ossup_sock_t s, const void *buf, size_t len)
{
	const uint8_t *p = buf;
	size_t off = 0;

	while (off < len) {
		ssize_t n = send(s, p + off, len - off, 0);
		if (n < 0) {
			if (errno == EINTR)
				continue;
			return -OSSUP_ENET;
		}
		if (n == 0)
			return -OSSUP_ENET;
		off += (size_t)n;
	}
	return OSSUP_OK;
}

int ossup_pal_sock_recv(ossup_sock_t s, void *buf, size_t cap, size_t *out_len)
{
	for (;;) {
		ssize_t n = recv(s, buf, cap, 0);
		if (n < 0) {
			if (errno == EINTR)
				continue;
			return -OSSUP_ENET;
		}
		*out_len = (size_t)n;
		return OSSUP_OK;
	}
}

int ossup_pal_tcp_listen_loopback(uint16_t *out_port, ossup_sock_t *out_sock)
{
	struct sockaddr_in sin;
	socklen_t slen = sizeof(sin);
	int fd, one = 1;

	fd = socket(AF_INET, SOCK_STREAM, 0);
	if (fd < 0)
		return -OSSUP_ENET;

	setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &one, sizeof(one));
	memset(&sin, 0, sizeof(sin));
	sin.sin_family = AF_INET;
	sin.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
	sin.sin_port = 0;

	if (bind(fd, (struct sockaddr *)&sin, sizeof(sin)) < 0 ||
	    listen(fd, 64) < 0 ||
	    getsockname(fd, (struct sockaddr *)&sin, &slen) < 0) {
		close(fd);
		return -OSSUP_ENET;
	}

	*out_port = ntohs(sin.sin_port);
	*out_sock = fd;
	return OSSUP_OK;
}

/* Returns OSSUP_OK with client fd, or -OSSUP_ERANGE on poll timeout. */
int ossup_pal_tcp_accept(ossup_sock_t listen_sock, int timeout_ms,
			 ossup_sock_t *out_client)
{
	struct pollfd pfd;
	int rc, client;

	pfd.fd = listen_sock;
	pfd.events = POLLIN;
	pfd.revents = 0;

	rc = poll(&pfd, 1, timeout_ms);
	if (rc == 0)
		return -OSSUP_ERANGE;
	if (rc < 0)
		return errno == EINTR ? -OSSUP_ERANGE : -OSSUP_ENET;

	client = accept(listen_sock, NULL, NULL);
	if (client < 0)
		return -OSSUP_ENET;
	sock_set_nodelay(client);
	*out_client = client;
	return OSSUP_OK;
}

static int connect_with_timeout(int fd, const struct sockaddr *sa,
				socklen_t salen, uint32_t timeout_ms)
{
	int flags, rc, so_err = 0;
	socklen_t elen = sizeof(so_err);
	struct pollfd pfd;

	flags = fcntl(fd, F_GETFL, 0);
	if (flags < 0 || fcntl(fd, F_SETFL, flags | O_NONBLOCK) < 0)
		return -OSSUP_ENET;

	rc = connect(fd, sa, salen);
	if (rc < 0 && errno != EINPROGRESS)
		return -OSSUP_ENET;

	if (rc < 0) {
		pfd.fd = fd;
		pfd.events = POLLOUT;
		pfd.revents = 0;
		rc = poll(&pfd, 1, (int)timeout_ms);
		if (rc <= 0)
			return -OSSUP_ENET;
		if (getsockopt(fd, SOL_SOCKET, SO_ERROR, &so_err, &elen) < 0 ||
		    so_err != 0)
			return -OSSUP_ENET;
	}

	if (fcntl(fd, F_SETFL, flags) < 0)
		return -OSSUP_ENET;
	sock_set_nodelay(fd);
	return OSSUP_OK;
}

int ossup_pal_tcp_connect_v4(uint32_t src_ip_be, uint32_t dst_ip_be,
			     uint16_t port, uint32_t timeout_ms,
			     ossup_sock_t *out_sock)
{
	struct sockaddr_in src, dst;
	int fd, ret;

	fd = socket(AF_INET, SOCK_STREAM, 0);
	if (fd < 0)
		return -OSSUP_ENET;

	if (src_ip_be != 0) {
		memset(&src, 0, sizeof(src));
		src.sin_family = AF_INET;
		src.sin_addr.s_addr = src_ip_be;
		if (bind(fd, (struct sockaddr *)&src, sizeof(src)) < 0) {
			close(fd);
			return -OSSUP_ENET;
		}
	}

	memset(&dst, 0, sizeof(dst));
	dst.sin_family = AF_INET;
	dst.sin_addr.s_addr = dst_ip_be;
	dst.sin_port = htons(port);

	ret = connect_with_timeout(fd, (struct sockaddr *)&dst, sizeof(dst),
				   timeout_ms);
	if (ret < 0) {
		close(fd);
		return ret;
	}
	*out_sock = fd;
	return OSSUP_OK;
}

int ossup_pal_tcp_connect_host(const char *host, uint16_t port,
			       uint32_t timeout_ms, ossup_sock_t *out_sock)
{
	struct addrinfo hints, *res = NULL, *it;
	char port_s[16];
	int ret = -OSSUP_ENET;

	memset(&hints, 0, sizeof(hints));
	hints.ai_socktype = SOCK_STREAM;
	snprintf(port_s, sizeof(port_s), "%u", (unsigned)port);

	if (getaddrinfo(host, port_s, &hints, &res) != 0)
		return -OSSUP_ENET;

	for (it = res; it; it = it->ai_next) {
		int fd = socket(it->ai_family, it->ai_socktype, it->ai_protocol);
		if (fd < 0)
			continue;
		if (connect_with_timeout(fd, it->ai_addr, it->ai_addrlen,
					 timeout_ms) == OSSUP_OK) {
			*out_sock = fd;
			ret = OSSUP_OK;
			break;
		}
		close(fd);
	}
	freeaddrinfo(res);
	return ret;
}

int ossup_pal_udp_exchange_v4(uint32_t src_ip_be, uint32_t dst_ip_be,
			      uint16_t port, const uint8_t *req, size_t req_len,
			      uint8_t *resp, size_t resp_cap, size_t *resp_len,
			      uint32_t timeout_ms)
{
	struct sockaddr_in src, dst;
	struct pollfd pfd;
	ssize_t n;
	int fd, rc, ret = -OSSUP_ENET;

	fd = socket(AF_INET, SOCK_DGRAM, 0);
	if (fd < 0)
		return -OSSUP_ENET;

	if (src_ip_be != 0) {
		memset(&src, 0, sizeof(src));
		src.sin_family = AF_INET;
		src.sin_addr.s_addr = src_ip_be;
		if (bind(fd, (struct sockaddr *)&src, sizeof(src)) < 0)
			goto out;
	}

	memset(&dst, 0, sizeof(dst));
	dst.sin_family = AF_INET;
	dst.sin_addr.s_addr = dst_ip_be;
	dst.sin_port = htons(port);

	if (connect(fd, (struct sockaddr *)&dst, sizeof(dst)) < 0)
		goto out;
	if (send(fd, req, req_len, 0) != (ssize_t)req_len)
		goto out;

	pfd.fd = fd;
	pfd.events = POLLIN;
	pfd.revents = 0;
	rc = poll(&pfd, 1, (int)timeout_ms);
	if (rc <= 0)
		goto out;

	n = recv(fd, resp, resp_cap, 0);
	if (n <= 0)
		goto out;
	*resp_len = (size_t)n;
	ret = OSSUP_OK;

out:
	close(fd);
	return ret;
}

/* Single-thread poll() bidirectional relay using stack buffers (0 malloc). */
int ossup_pal_relay_bidirectional(ossup_sock_t a, ossup_sock_t b)
{
	uint8_t buf[PAL_RELAY_CHUNK];
	bool a_eof = false, b_eof = false;

	while (!a_eof || !b_eof) {
		struct pollfd pfds[2];
		int rc;

		pfds[0].fd = a_eof ? -1 : a;
		pfds[0].events = POLLIN;
		pfds[0].revents = 0;
		pfds[1].fd = b_eof ? -1 : b;
		pfds[1].events = POLLIN;
		pfds[1].revents = 0;

		rc = poll(pfds, 2, 30000);
		if (rc <= 0) {
			if (rc < 0 && errno == EINTR)
				continue;
			break;
		}

		if (pfds[0].revents & (POLLIN | POLLHUP | POLLERR)) {
			ssize_t n = recv(a, buf, sizeof(buf), 0);
			if (n <= 0) {
				a_eof = true;
				shutdown(b, SHUT_WR);
			} else if (ossup_pal_sock_send_all(b, buf, (size_t)n) < 0) {
				break;
			}
		}
		if (pfds[1].revents & (POLLIN | POLLHUP | POLLERR)) {
			ssize_t n = recv(b, buf, sizeof(buf), 0);
			if (n <= 0) {
				b_eof = true;
				shutdown(a, SHUT_WR);
			} else if (ossup_pal_sock_send_all(a, buf, (size_t)n) < 0) {
				break;
			}
		}
	}
	return OSSUP_OK;
}

int ossup_pal_resolve_system_v4(const char *host, uint32_t *out_ip_be)
{
	struct addrinfo hints, *res = NULL, *it;
	int ret = -OSSUP_ENOENT;

	memset(&hints, 0, sizeof(hints));
	hints.ai_family = AF_INET;
	hints.ai_socktype = SOCK_STREAM;

	if (getaddrinfo(host, NULL, &hints, &res) != 0)
		return -OSSUP_ENOENT;

	for (it = res; it; it = it->ai_next) {
		const struct sockaddr_in *sin =
			(const struct sockaddr_in *)it->ai_addr;
		uint32_t ip = sin->sin_addr.s_addr;
		if (!ossup_is_fake_ipv4(ip)) {
			*out_ip_be = ip;
			ret = OSSUP_OK;
			break;
		}
	}
	freeaddrinfo(res);
	return ret;
}

static bool is_usable_source_v4(uint32_t ip_be)
{
	uint32_t ip = ntohl(ip_be);
	uint8_t a = (uint8_t)(ip >> 24);
	uint8_t b = (uint8_t)((ip >> 16) & 0xFFU);

	if (ip == 0 || a == 127 || (a == 169 && b == 254))
		return false;
	return !ossup_is_fake_ipv4(ip_be);
}

int ossup_pal_detect_source_ipv4(uint32_t *out_ip_be)
{
#ifdef __APPLE__
	struct ifaddrs *ifap = NULL, *it;
	uint32_t best = 0;

	if (getifaddrs(&ifap) != 0)
		return -OSSUP_ENOENT;

	for (it = ifap; it; it = it->ifa_next) {
		const struct sockaddr_in *sin;
		uint32_t ip;

		if (!it->ifa_addr || it->ifa_addr->sa_family != AF_INET)
			continue;
		if (!(it->ifa_flags & IFF_UP) || !(it->ifa_flags & IFF_RUNNING))
			continue;
		if (strncmp(it->ifa_name, "utun", 4) == 0 ||
		    strncmp(it->ifa_name, "tun", 3) == 0 ||
		    strncmp(it->ifa_name, "awdl", 4) == 0 ||
		    strncmp(it->ifa_name, "llw", 3) == 0)
			continue;
		sin = (const struct sockaddr_in *)it->ifa_addr;
		ip = sin->sin_addr.s_addr;
		if (!is_usable_source_v4(ip))
			continue;
		best = ip;
		if (strncmp(it->ifa_name, "en", 2) == 0)
			break;
	}
	freeifaddrs(ifap);
	if (!best)
		return -OSSUP_ENOENT;
	*out_ip_be = best;
	return OSSUP_OK;
#else
	struct ossup_buf route_buf = OSSUP_BUF_INIT;
	struct sockaddr_in dst, local;
	socklen_t slen = sizeof(local);
	uint32_t gw_be = 0;
	int fd, ret;

	ret = ossup_pal_read_file("/proc/net/route", &route_buf);
	if (ret < 0)
		return ret;

	ret = ossup_parse_linux_route(route_buf.data ? route_buf.data : "",
				      &gw_be);
	ossup_buf_free(&route_buf);
	if (ret < 0)
		return ret;

	/* UDP connect to the LAN gateway on port 9 (never 53) asks the kernel
	 * which physical NIC IP reaches that gateway without emitting traffic. */
	fd = socket(AF_INET, SOCK_DGRAM, 0);
	if (fd < 0)
		return -OSSUP_ENET;

	memset(&dst, 0, sizeof(dst));
	dst.sin_family = AF_INET;
	dst.sin_addr.s_addr = gw_be;
	dst.sin_port = htons(9);

	ret = -OSSUP_ENOENT;
	if (connect(fd, (struct sockaddr *)&dst, sizeof(dst)) == 0 &&
	    getsockname(fd, (struct sockaddr *)&local, &slen) == 0 &&
	    is_usable_source_v4(local.sin_addr.s_addr)) {
		*out_ip_be = local.sin_addr.s_addr;
		ret = OSSUP_OK;
	}
	close(fd);
	return ret;
#endif
}

struct ossup_proc {
	pid_t pid;
	int read_fd;
	bool waited;
	int exit_code;
};

int ossup_pal_temp_dir(char *out, size_t cap)
{
	const char *tmp = getenv("TMPDIR");
	int n;

	if (!out || cap < 5)
		return -OSSUP_EINVAL;
	if (!tmp || !tmp[0])
		tmp = "/tmp";
	n = snprintf(out, cap, "%s", tmp);
	if (n < 0 || (size_t)n >= cap)
		return -OSSUP_ENOSPC;
	return OSSUP_OK;
}

int ossup_pal_proc_spawn(const char *const *argv, struct ossup_proc **out)
{
	int pfd[2];
	pid_t pid;
	struct ossup_proc *p;

	if (!argv || !argv[0] || !out)
		return -OSSUP_EINVAL;
	*out = NULL;

	if (pipe(pfd) < 0)
		return -OSSUP_EIO;

	pid = fork();
	if (pid < 0) {
		close(pfd[0]);
		close(pfd[1]);
		return -OSSUP_EIO;
	}
	if (pid == 0) {
		int devnull = open("/dev/null", O_RDONLY);
		if (devnull >= 0) {
			dup2(devnull, STDIN_FILENO);
			close(devnull);
		}
		dup2(pfd[1], STDOUT_FILENO);
		dup2(pfd[1], STDERR_FILENO);
		close(pfd[0]);
		close(pfd[1]);
		execvp(argv[0], (char *const *)(uintptr_t)argv);
		_exit(127);
	}

	close(pfd[1]);
	p = calloc(1, sizeof(*p));
	if (!p) {
		close(pfd[0]);
		kill(pid, SIGKILL);
		waitpid(pid, NULL, 0);
		return -OSSUP_ENOMEM;
	}
	p->pid = pid;
	p->read_fd = pfd[0];
	*out = p;
	return OSSUP_OK;
}

int ossup_pal_proc_read(struct ossup_proc *p, void *buf, size_t cap,
			size_t *out_len)
{
	if (!p || !buf || !out_len)
		return -OSSUP_EINVAL;
	for (;;) {
		ssize_t n = read(p->read_fd, buf, cap);
		if (n < 0) {
			if (errno == EINTR)
				continue;
			return -OSSUP_EIO;
		}
		*out_len = (size_t)n;
		return OSSUP_OK;
	}
}

int ossup_pal_proc_kill(struct ossup_proc *p)
{
	if (!p || p->waited)
		return OSSUP_OK;
	if (kill(p->pid, SIGTERM) < 0 && errno != ESRCH)
		return -OSSUP_EIO;
	return OSSUP_OK;
}

int ossup_pal_proc_wait(struct ossup_proc *p, int *out_exit_code)
{
	int status = 0;

	if (!p)
		return -OSSUP_EINVAL;
	if (!p->waited) {
		while (waitpid(p->pid, &status, 0) < 0) {
			if (errno == EINTR)
				continue;
			return -OSSUP_EIO;
		}
		p->waited = true;
		if (WIFEXITED(status))
			p->exit_code = WEXITSTATUS(status);
		else if (WIFSIGNALED(status))
			p->exit_code = -WTERMSIG(status);
		else
			p->exit_code = -1;
	}
	if (out_exit_code)
		*out_exit_code = p->exit_code;
	return OSSUP_OK;
}

void ossup_pal_proc_free(struct ossup_proc *p)
{
	if (!p)
		return;
	if (p->read_fd >= 0)
		close(p->read_fd);
	if (!p->waited)
		(void)ossup_pal_proc_wait(p, NULL);
	free(p);
}

/* Convert GB18030/GBK bytes to UTF-8 using system iconv; replaces bad bytes. */
int ossup_pal_gb18030_to_utf8(const uint8_t *src, size_t len,
			      struct ossup_buf *out)
{
	iconv_t cd;
	char *in_p;
	size_t in_left;
	char chunk[1024];
	int ret = OSSUP_OK;

	if (!out || (!src && len))
		return -OSSUP_EINVAL;
	ossup_buf_reset(out);
	if (len == 0)
		return OSSUP_OK;

	cd = iconv_open("UTF-8", "GB18030");
	if (cd == (iconv_t)-1)
		cd = iconv_open("UTF-8", "GBK");
	if (cd == (iconv_t)-1)
		return -OSSUP_EIO;

	in_p = (char *)(uintptr_t)src;
	in_left = len;
	while (in_left > 0) {
		char *out_p = chunk;
		size_t out_left = sizeof(chunk);
		size_t rc = iconv(cd, &in_p, &in_left, &out_p, &out_left);
		size_t produced = sizeof(chunk) - out_left;

		if (produced > 0) {
			ret = ossup_buf_append(out, chunk, produced);
			if (ret < 0)
				break;
		}
		if (rc == (size_t)-1) {
			if (errno == E2BIG)
				continue;
			/* Emit UTF-8 replacement char U+FFFD and advance 1 byte. */
			ret = ossup_buf_append(out, "\xEF\xBF\xBD", 3);
			if (ret < 0)
				break;
			in_p++;
			in_left--;
		}
	}

	iconv_close(cd);
	return ret;
}
