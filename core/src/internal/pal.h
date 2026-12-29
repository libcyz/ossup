/* SPDX-License-Identifier: Apache-2.0 */
#ifndef OSSUP_INTERNAL_PAL_H
#define OSSUP_INTERNAL_PAL_H

#include "internal/buf.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef _WIN32
#define OSSUP_PATH_SEP '\\'
typedef uintptr_t ossup_sock_t;
#define OSSUP_INVALID_SOCK ((ossup_sock_t)(~((uintptr_t)0)))
typedef void *ossup_thread_t;
struct ossup_mutex {
	void *opaque[8];
};
#else
#include <pthread.h>
#define OSSUP_PATH_SEP '/'
typedef int ossup_sock_t;
#define OSSUP_INVALID_SOCK (-1)
typedef pthread_t ossup_thread_t;
struct ossup_mutex {
	pthread_mutex_t m;
};
#endif

typedef void *(*ossup_thread_fn)(void *arg);

/* Filesystem helpers */
int ossup_pal_config_dir(char *out, size_t cap);
int ossup_pal_mkdir_p(const char *path);
int ossup_pal_read_file(const char *path, struct ossup_buf *out);
int ossup_pal_write_file_0600(const char *path, const void *data, size_t len);
int ossup_pal_remove_file(const char *path);

/* Synchronization, threads, time, randomness */
int ossup_pal_mutex_init(struct ossup_mutex *mtx);
void ossup_pal_mutex_destroy(struct ossup_mutex *mtx);
void ossup_pal_mutex_lock(struct ossup_mutex *mtx);
void ossup_pal_mutex_unlock(struct ossup_mutex *mtx);
int ossup_pal_thread_spawn(ossup_thread_t *out, ossup_thread_fn fn,
			   void *arg, bool detached);
void ossup_pal_thread_join(ossup_thread_t thr);
uint64_t ossup_pal_monotonic_sec(void);
int ossup_pal_random_bytes(uint8_t *out, size_t len);

/* Cross-platform TCP/UDP sockets & physical NIC discovery */
int ossup_pal_net_init(void);
void ossup_pal_sock_close(ossup_sock_t s);
void ossup_pal_sock_set_timeouts(ossup_sock_t s, uint32_t ms);
int ossup_pal_sock_send_all(ossup_sock_t s, const void *buf, size_t len);
int ossup_pal_sock_recv(ossup_sock_t s, void *buf, size_t cap, size_t *out_len);
int ossup_pal_tcp_listen_loopback(uint16_t *out_port, ossup_sock_t *out_sock);
int ossup_pal_tcp_accept(ossup_sock_t listen_sock, int timeout_ms,
			 ossup_sock_t *out_client);
int ossup_pal_tcp_connect_v4(uint32_t src_ip_be, uint32_t dst_ip_be,
			     uint16_t port, uint32_t timeout_ms,
			     ossup_sock_t *out_sock);
int ossup_pal_tcp_connect_host(const char *host, uint16_t port,
			       uint32_t timeout_ms, ossup_sock_t *out_sock);
int ossup_pal_udp_exchange_v4(uint32_t src_ip_be, uint32_t dst_ip_be,
			      uint16_t port, const uint8_t *req, size_t req_len,
			      uint8_t *resp, size_t resp_cap, size_t *resp_len,
			      uint32_t timeout_ms);
int ossup_pal_relay_bidirectional(ossup_sock_t a, ossup_sock_t b);
int ossup_pal_resolve_system_v4(const char *host, uint32_t *out_ip_be);
int ossup_pal_detect_source_ipv4(uint32_t *out_ip_be);

/* Pure route-table parsers exposed for offline unit testing */
int ossup_parse_linux_route(const char *table, uint32_t *out_gw_be);
int ossup_parse_win_route(const char *table, uint32_t *out_iface_be);
bool ossup_is_fake_ipv4(uint32_t ip_be);

/* Cross-platform subprocess pipe runner (no shell invocation) */
struct ossup_proc;

int ossup_pal_temp_dir(char *out, size_t cap);
int ossup_pal_proc_spawn(const char *const *argv, struct ossup_proc **out);
int ossup_pal_proc_read(struct ossup_proc *p, void *buf, size_t cap,
			size_t *out_len);
int ossup_pal_proc_kill(struct ossup_proc *p);
int ossup_pal_proc_wait(struct ossup_proc *p, int *out_exit_code);
void ossup_pal_proc_free(struct ossup_proc *p);

/* Transcode GB18030/GBK bytes (e.g. Windows ZIP filenames/text) to UTF-8. */
int ossup_pal_gb18030_to_utf8(const uint8_t *src, size_t len,
			      struct ossup_buf *out);

#endif /* OSSUP_INTERNAL_PAL_H */
