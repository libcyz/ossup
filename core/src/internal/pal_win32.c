/* SPDX-License-Identifier: Apache-2.0 */
#include "internal/pal.h"
#include "ossup.h"

#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <openssl/rand.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define PAL_READ_CHUNK  4096
#define PAL_RELAY_CHUNK 32768

int ossup_pal_config_dir(char *out, size_t cap)
{
	const char *appdata;
	int n;

	if (!out || cap < 2)
		return -OSSUP_EINVAL;

	appdata = getenv("APPDATA");
	if (!appdata || !appdata[0])
		return -OSSUP_ENOENT;

	n = snprintf(out, cap, "%s\\com.callisto.ossup", appdata);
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

	for (p = tmp; *p; p++) {
		if (*p != '\\' && *p != '/')
			continue;
		if (p == tmp || (p == tmp + 2 && tmp[1] == ':'))
			continue;
		char saved = *p;
		*p = '\0';
		if (!CreateDirectoryA(tmp, NULL) &&
		    GetLastError() != ERROR_ALREADY_EXISTS)
			return -OSSUP_EIO;
		*p = saved;
	}

	if (!CreateDirectoryA(tmp, NULL) &&
	    GetLastError() != ERROR_ALREADY_EXISTS)
		return -OSSUP_EIO;
	return OSSUP_OK;
}

int ossup_pal_read_file(const char *path, struct ossup_buf *out)
{
	char chunk[PAL_READ_CHUNK];
	HANDLE h;
	DWORD got;
	int ret = OSSUP_OK;

	if (!path || !out)
		return -OSSUP_EINVAL;

	ossup_buf_reset(out);
	h = CreateFileA(path, GENERIC_READ, FILE_SHARE_READ, NULL,
			OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
	if (h == INVALID_HANDLE_VALUE) {
		DWORD e = GetLastError();
		return (e == ERROR_FILE_NOT_FOUND || e == ERROR_PATH_NOT_FOUND)
			? -OSSUP_ENOENT : -OSSUP_EIO;
	}

	for (;;) {
		if (!ReadFile(h, chunk, sizeof(chunk), &got, NULL)) {
			ret = -OSSUP_EIO;
			goto out_h;
		}
		if (got == 0)
			break;
		ret = ossup_buf_append(out, chunk, (size_t)got);
		if (ret < 0)
			goto out_h;
	}

out_h:
	CloseHandle(h);
	return ret;
}

int ossup_pal_write_file_0600(const char *path, const void *data, size_t len)
{
	const uint8_t *p = data;
	HANDLE h;
	size_t off = 0;
	int ret = OSSUP_OK;

	if (!path || (!data && len))
		return -OSSUP_EINVAL;

	h = CreateFileA(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS,
			FILE_ATTRIBUTE_NORMAL, NULL);
	if (h == INVALID_HANDLE_VALUE)
		return -OSSUP_EIO;

	while (off < len) {
		DWORD chunk = (len - off > 0x7fffffff)
			? 0x7fffffff : (DWORD)(len - off);
		DWORD written = 0;
		if (!WriteFile(h, p + off, chunk, &written, NULL)) {
			ret = -OSSUP_EIO;
			goto out_h;
		}
		off += (size_t)written;
	}

out_h:
	CloseHandle(h);
	return ret;
}

int ossup_pal_remove_file(const char *path)
{
	if (!path)
		return -OSSUP_EINVAL;
	if (!DeleteFileA(path) && GetLastError() != ERROR_FILE_NOT_FOUND)
		return -OSSUP_EIO;
	return OSSUP_OK;
}

int ossup_pal_mutex_init(struct ossup_mutex *mtx)
{
	InitializeCriticalSection((CRITICAL_SECTION *)mtx->opaque);
	return OSSUP_OK;
}

void ossup_pal_mutex_destroy(struct ossup_mutex *mtx)
{
	DeleteCriticalSection((CRITICAL_SECTION *)mtx->opaque);
}

void ossup_pal_mutex_lock(struct ossup_mutex *mtx)
{
	EnterCriticalSection((CRITICAL_SECTION *)mtx->opaque);
}

void ossup_pal_mutex_unlock(struct ossup_mutex *mtx)
{
	LeaveCriticalSection((CRITICAL_SECTION *)mtx->opaque);
}

struct win_thr_ctx {
	ossup_thread_fn fn;
	void *arg;
};

static DWORD WINAPI win_thr_trampoline(LPVOID p)
{
	struct win_thr_ctx ctx = *(struct win_thr_ctx *)p;
	free(p);
	ctx.fn(ctx.arg);
	return 0;
}

int ossup_pal_thread_spawn(ossup_thread_t *out, ossup_thread_fn fn,
			   void *arg, bool detached)
{
	struct win_thr_ctx *ctx = malloc(sizeof(*ctx));
	HANDLE h;

	if (!ctx)
		return -OSSUP_ENOMEM;
	ctx->fn = fn;
	ctx->arg = arg;

	h = CreateThread(NULL, 0, win_thr_trampoline, ctx, 0, NULL);
	if (!h) {
		free(ctx);
		return -OSSUP_EIO;
	}
	if (detached) {
		CloseHandle(h);
		if (out)
			*out = NULL;
	} else if (out) {
		*out = h;
	}
	return OSSUP_OK;
}

void ossup_pal_thread_join(ossup_thread_t thr)
{
	if (!thr)
		return;
	WaitForSingleObject((HANDLE)thr, INFINITE);
	CloseHandle((HANDLE)thr);
}

uint64_t ossup_pal_monotonic_sec(void)
{
	return (uint64_t)(GetTickCount64() / 1000ULL);
}

int ossup_pal_random_bytes(uint8_t *out, size_t len)
{
	if (!out || len == 0)
		return -OSSUP_EINVAL;
	return RAND_bytes(out, (int)len) == 1 ? OSSUP_OK : -OSSUP_EIO;
}

int ossup_pal_net_init(void)
{
	static bool inited;
	WSADATA wsa;

	if (inited)
		return OSSUP_OK;
	if (WSAStartup(MAKEWORD(2, 2), &wsa) != 0)
		return -OSSUP_ENET;
	inited = true;
	return OSSUP_OK;
}

void ossup_pal_sock_close(ossup_sock_t s)
{
	if (s != OSSUP_INVALID_SOCK)
		closesocket((SOCKET)s);
}

void ossup_pal_sock_set_timeouts(ossup_sock_t s, uint32_t ms)
{
	DWORD t = (DWORD)ms;
	setsockopt((SOCKET)s, SOL_SOCKET, SO_RCVTIMEO, (const char *)&t, sizeof(t));
	setsockopt((SOCKET)s, SOL_SOCKET, SO_SNDTIMEO, (const char *)&t, sizeof(t));
}

int ossup_pal_sock_send_all(ossup_sock_t s, const void *buf, size_t len)
{
	const char *p = buf;
	size_t off = 0;

	while (off < len) {
		int chunk = (len - off > 65536) ? 65536 : (int)(len - off);
		int n = send((SOCKET)s, p + off, chunk, 0);
		if (n <= 0)
			return -OSSUP_ENET;
		off += (size_t)n;
	}
	return OSSUP_OK;
}

int ossup_pal_sock_recv(ossup_sock_t s, void *buf, size_t cap, size_t *out_len)
{
	int chunk = cap > 65536 ? 65536 : (int)cap;
	int n = recv((SOCKET)s, (char *)buf, chunk, 0);

	if (n < 0)
		return -OSSUP_ENET;
	*out_len = (size_t)n;
	return OSSUP_OK;
}

int ossup_pal_tcp_listen_loopback(uint16_t *out_port, ossup_sock_t *out_sock)
{
	struct sockaddr_in sin;
	int slen = sizeof(sin);
	SOCKET fd;

	fd = socket(AF_INET, SOCK_STREAM, 0);
	if (fd == INVALID_SOCKET)
		return -OSSUP_ENET;

	memset(&sin, 0, sizeof(sin));
	sin.sin_family = AF_INET;
	sin.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
	sin.sin_port = 0;

	if (bind(fd, (struct sockaddr *)&sin, sizeof(sin)) != 0 ||
	    listen(fd, 64) != 0 ||
	    getsockname(fd, (struct sockaddr *)&sin, &slen) != 0) {
		closesocket(fd);
		return -OSSUP_ENET;
	}

	*out_port = ntohs(sin.sin_port);
	*out_sock = (ossup_sock_t)fd;
	return OSSUP_OK;
}

int ossup_pal_tcp_accept(ossup_sock_t listen_sock, int timeout_ms,
			 ossup_sock_t *out_client)
{
	WSAPOLLFD pfd;
	SOCKET c;
	int rc;

	pfd.fd = (SOCKET)listen_sock;
	pfd.events = POLLRDNORM;
	pfd.revents = 0;

	rc = WSAPoll(&pfd, 1, timeout_ms);
	if (rc == 0)
		return -OSSUP_ERANGE;
	if (rc < 0)
		return -OSSUP_ENET;

	c = accept((SOCKET)listen_sock, NULL, NULL);
	if (c == INVALID_SOCKET)
		return -OSSUP_ENET;
	*out_client = (ossup_sock_t)c;
	return OSSUP_OK;
}

static int connect_with_timeout(SOCKET fd, const struct sockaddr *sa,
				int salen, uint32_t timeout_ms)
{
	u_long nb = 1;
	int rc, so_err = 0, elen = sizeof(so_err);
	WSAPOLLFD pfd;
	BOOL one = TRUE;

	ioctlsocket(fd, FIONBIO, &nb);
	rc = connect(fd, sa, salen);
	if (rc != 0 && WSAGetLastError() != WSAEWOULDBLOCK)
		return -OSSUP_ENET;

	if (rc != 0) {
		pfd.fd = fd;
		pfd.events = POLLWRNORM;
		pfd.revents = 0;
		if (WSAPoll(&pfd, 1, (int)timeout_ms) <= 0)
			return -OSSUP_ENET;
		if (getsockopt(fd, SOL_SOCKET, SO_ERROR,
			       (char *)&so_err, &elen) != 0 || so_err != 0)
			return -OSSUP_ENET;
	}

	nb = 0;
	ioctlsocket(fd, FIONBIO, &nb);
	setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, (const char *)&one, sizeof(one));
	return OSSUP_OK;
}

int ossup_pal_tcp_connect_v4(uint32_t src_ip_be, uint32_t dst_ip_be,
			     uint16_t port, uint32_t timeout_ms,
			     ossup_sock_t *out_sock)
{
	struct sockaddr_in src, dst;
	SOCKET fd = socket(AF_INET, SOCK_STREAM, 0);

	if (fd == INVALID_SOCKET)
		return -OSSUP_ENET;

	if (src_ip_be != 0) {
		memset(&src, 0, sizeof(src));
		src.sin_family = AF_INET;
		src.sin_addr.s_addr = src_ip_be;
		if (bind(fd, (struct sockaddr *)&src, sizeof(src)) != 0) {
			closesocket(fd);
			return -OSSUP_ENET;
		}
	}

	memset(&dst, 0, sizeof(dst));
	dst.sin_family = AF_INET;
	dst.sin_addr.s_addr = dst_ip_be;
	dst.sin_port = htons(port);

	if (connect_with_timeout(fd, (struct sockaddr *)&dst, sizeof(dst),
				 timeout_ms) < 0) {
		closesocket(fd);
		return -OSSUP_ENET;
	}
	*out_sock = (ossup_sock_t)fd;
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
		SOCKET fd = socket(it->ai_family, it->ai_socktype, it->ai_protocol);
		if (fd == INVALID_SOCKET)
			continue;
		if (connect_with_timeout(fd, it->ai_addr, (int)it->ai_addrlen,
					 timeout_ms) == OSSUP_OK) {
			*out_sock = (ossup_sock_t)fd;
			ret = OSSUP_OK;
			break;
		}
		closesocket(fd);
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
	WSAPOLLFD pfd;
	int n, ret = -OSSUP_ENET;
	SOCKET fd = socket(AF_INET, SOCK_DGRAM, 0);

	if (fd == INVALID_SOCKET)
		return -OSSUP_ENET;

	if (src_ip_be != 0) {
		memset(&src, 0, sizeof(src));
		src.sin_family = AF_INET;
		src.sin_addr.s_addr = src_ip_be;
		if (bind(fd, (struct sockaddr *)&src, sizeof(src)) != 0)
			goto out;
	}

	memset(&dst, 0, sizeof(dst));
	dst.sin_family = AF_INET;
	dst.sin_addr.s_addr = dst_ip_be;
	dst.sin_port = htons(port);

	if (connect(fd, (struct sockaddr *)&dst, sizeof(dst)) != 0)
		goto out;
	if (send(fd, (const char *)req, (int)req_len, 0) != (int)req_len)
		goto out;

	pfd.fd = fd;
	pfd.events = POLLRDNORM;
	pfd.revents = 0;
	if (WSAPoll(&pfd, 1, (int)timeout_ms) <= 0)
		goto out;

	n = recv(fd, (char *)resp, (int)resp_cap, 0);
	if (n <= 0)
		goto out;
	*resp_len = (size_t)n;
	ret = OSSUP_OK;

out:
	closesocket(fd);
	return ret;
}

int ossup_pal_relay_bidirectional(ossup_sock_t a, ossup_sock_t b)
{
	uint8_t buf[PAL_RELAY_CHUNK];
	bool a_eof = false, b_eof = false;

	while (!a_eof || !b_eof) {
		WSAPOLLFD pfds[2];
		int rc;

		pfds[0].fd = a_eof ? INVALID_SOCKET : (SOCKET)a;
		pfds[0].events = POLLRDNORM;
		pfds[0].revents = 0;
		pfds[1].fd = b_eof ? INVALID_SOCKET : (SOCKET)b;
		pfds[1].events = POLLRDNORM;
		pfds[1].revents = 0;

		rc = WSAPoll(pfds, 2, 30000);
		if (rc <= 0)
			break;

		if (pfds[0].revents & (POLLRDNORM | POLLHUP | POLLERR)) {
			int n = recv((SOCKET)a, (char *)buf, (int)sizeof(buf), 0);
			if (n <= 0) {
				a_eof = true;
				shutdown((SOCKET)b, SD_SEND);
			} else if (ossup_pal_sock_send_all(b, buf, (size_t)n) < 0) {
				break;
			}
		}
		if (pfds[1].revents & (POLLRDNORM | POLLHUP | POLLERR)) {
			int n = recv((SOCKET)b, (char *)buf, (int)sizeof(buf), 0);
			if (n <= 0) {
				b_eof = true;
				shutdown((SOCKET)a, SD_SEND);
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

int ossup_pal_detect_source_ipv4(uint32_t *out_ip_be)
{
	FILE *fp = _popen("route print -4 0.0.0.0", "r");
	struct ossup_buf out = OSSUP_BUF_INIT;
	char chunk[1024];
	size_t n;
	int ret;

	if (!fp)
		return -OSSUP_ENOENT;
	while ((n = fread(chunk, 1, sizeof(chunk), fp)) > 0) {
		if (ossup_buf_append(&out, chunk, n) < 0)
			break;
	}
	_pclose(fp);

	ret = ossup_parse_win_route(out.data ? out.data : "", out_ip_be);
	ossup_buf_free(&out);
	return ret;
}

struct ossup_proc {
	HANDLE proc;
	HANDLE read_pipe;
	bool waited;
	int exit_code;
};

int ossup_pal_temp_dir(char *out, size_t cap)
{
	DWORD n;

	if (!out || cap < 4)
		return -OSSUP_EINVAL;
	n = GetTempPathA((DWORD)cap, out);
	if (n == 0 || n >= cap)
		return -OSSUP_ENOSPC;
	while (n > 1 && (out[n - 1] == '\\' || out[n - 1] == '/'))
		out[--n] = '\0';
	return OSSUP_OK;
}

static int append_ch(struct ossup_buf *cmd, char c)
{
	return ossup_buf_append(cmd, &c, 1);
}

static int append_win_arg(struct ossup_buf *cmd, const char *arg)
{
	const char *p;
	int ret;

	if (cmd->len > 0) {
		ret = append_ch(cmd, ' ');
		if (ret < 0)
			return ret;
	}
	ret = append_ch(cmd, '"');
	if (ret < 0)
		return ret;
	for (p = arg; *p; p++) {
		if (*p == '"') {
			ret = ossup_buf_append(cmd, "\\\"", 2);
			if (ret < 0)
				return ret;
		} else {
			ret = append_ch(cmd, *p);
			if (ret < 0)
				return ret;
		}
	}
	return append_ch(cmd, '"');
}

int ossup_pal_proc_spawn(const char *const *argv, struct ossup_proc **out)
{
	SECURITY_ATTRIBUTES sa;
	STARTUPINFOA si;
	PROCESS_INFORMATION pi;
	HANDLE rd = NULL, wr = NULL;
	struct ossup_buf cmd = OSSUP_BUF_INIT;
	struct ossup_proc *p = NULL;
	size_t i;
	int ret = OSSUP_OK;

	if (!argv || !argv[0] || !out)
		return -OSSUP_EINVAL;
	*out = NULL;

	for (i = 0; argv[i]; i++) {
		ret = append_win_arg(&cmd, argv[i]);
		if (ret < 0)
			goto out_err;
	}

	memset(&sa, 0, sizeof(sa));
	sa.nLength = sizeof(sa);
	sa.bInheritHandle = TRUE;
	if (!CreatePipe(&rd, &wr, &sa, 0)) {
		ret = -OSSUP_EIO;
		goto out_err;
	}
	SetHandleInformation(rd, HANDLE_FLAG_INHERIT, 0);

	memset(&si, 0, sizeof(si));
	si.cb = sizeof(si);
	si.dwFlags = STARTF_USESTDHANDLES;
	si.hStdOutput = wr;
	si.hStdError = wr;
	si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);

	memset(&pi, 0, sizeof(pi));
	if (!CreateProcessA(NULL, cmd.data, NULL, NULL, TRUE,
			    CREATE_NO_WINDOW, NULL, NULL, &si, &pi)) {
		ret = -OSSUP_EIO;
		goto out_err;
	}
	CloseHandle(pi.hThread);
	CloseHandle(wr);
	wr = NULL;

	p = calloc(1, sizeof(*p));
	if (!p) {
		TerminateProcess(pi.hProcess, 1);
		CloseHandle(pi.hProcess);
		ret = -OSSUP_ENOMEM;
		goto out_err;
	}
	p->proc = pi.hProcess;
	p->read_pipe = rd;
	ossup_buf_free(&cmd);
	*out = p;
	return OSSUP_OK;

out_err:
	if (wr)
		CloseHandle(wr);
	if (rd)
		CloseHandle(rd);
	ossup_buf_free(&cmd);
	return ret;
}

int ossup_pal_proc_read(struct ossup_proc *p, void *buf, size_t cap,
			size_t *out_len)
{
	DWORD got = 0;
	DWORD want = cap > 65536 ? 65536 : (DWORD)cap;

	if (!p || !buf || !out_len)
		return -OSSUP_EINVAL;
	if (!ReadFile(p->read_pipe, buf, want, &got, NULL)) {
		if (GetLastError() == ERROR_BROKEN_PIPE) {
			*out_len = 0;
			return OSSUP_OK;
		}
		return -OSSUP_EIO;
	}
	*out_len = (size_t)got;
	return OSSUP_OK;
}

int ossup_pal_proc_kill(struct ossup_proc *p)
{
	if (!p || p->waited)
		return OSSUP_OK;
	TerminateProcess(p->proc, 1);
	return OSSUP_OK;
}

int ossup_pal_proc_wait(struct ossup_proc *p, int *out_exit_code)
{
	DWORD code = 0;

	if (!p)
		return -OSSUP_EINVAL;
	if (!p->waited) {
		WaitForSingleObject(p->proc, INFINITE);
		GetExitCodeProcess(p->proc, &code);
		p->waited = true;
		p->exit_code = (int)code;
	}
	if (out_exit_code)
		*out_exit_code = p->exit_code;
	return OSSUP_OK;
}

void ossup_pal_proc_free(struct ossup_proc *p)
{
	if (!p)
		return;
	if (p->read_pipe)
		CloseHandle(p->read_pipe);
	if (!p->waited)
		(void)ossup_pal_proc_wait(p, NULL);
	if (p->proc)
		CloseHandle(p->proc);
	free(p);
}

int ossup_pal_gb18030_to_utf8(const uint8_t *src, size_t len,
			      struct ossup_buf *out)
{
	UINT cp = 54936; /* GB18030 */
	int wlen, ulen;
	WCHAR *wbuf = NULL;
	int ret = OSSUP_OK;

	if (!out || (!src && len))
		return -OSSUP_EINVAL;
	ossup_buf_reset(out);
	if (len == 0)
		return OSSUP_OK;

	wlen = MultiByteToWideChar(cp, 0, (const char *)src, (int)len, NULL, 0);
	if (wlen <= 0) {
		cp = 936; /* GBK fallback */
		wlen = MultiByteToWideChar(cp, 0, (const char *)src, (int)len, NULL, 0);
	}
	if (wlen <= 0)
		return -OSSUP_EIO;

	wbuf = malloc((size_t)wlen * sizeof(WCHAR));
	if (!wbuf)
		return -OSSUP_ENOMEM;
	MultiByteToWideChar(cp, 0, (const char *)src, (int)len, wbuf, wlen);

	ulen = WideCharToMultiByte(CP_UTF8, 0, wbuf, wlen, NULL, 0, NULL, NULL);
	if (ulen <= 0) {
		ret = -OSSUP_EIO;
		goto out_free;
	}
	ret = ossup_buf_reserve(out, (size_t)ulen);
	if (ret < 0)
		goto out_free;
	WideCharToMultiByte(CP_UTF8, 0, wbuf, wlen, out->data, ulen, NULL, NULL);
	out->len = (size_t)ulen;
	out->data[out->len] = '\0';

out_free:
	free(wbuf);
	return ret;
}
