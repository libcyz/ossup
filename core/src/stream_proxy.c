/* SPDX-License-Identifier: Apache-2.0 */
#include "internal/buf.h"
#include "internal/client.h"
#include "internal/pal.h"
#include "ossup.h"

#include <ctype.h>
#include <curl/curl.h>
#include <openssl/crypto.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define STREAM_SLOTS    32U
#define STREAM_MAX_HDR  8192U

struct stream_entry {
	uint32_t id;
	char bucket[128];
	char key[1024];
	uint64_t size;
	bool valid;
};

struct ossup_stream_proxy {
	struct ossup_cfg cfg;
	char upstream_proxy[256];
	char token[33];
	uint16_t port;
	ossup_sock_t listen_sock;
	ossup_thread_t accept_thr;
	atomic_int running;

	struct ossup_mutex mtx;
	struct stream_entry slots[STREAM_SLOTS];
	uint32_t next_id;

	ossup_stream_backend_fn test_backend;
	void *test_backend_ctx;
};

struct stream_conn_ctx {
	struct ossup_stream_proxy *proxy;
	ossup_sock_t client;
};

struct sock_emit_ctx {
	ossup_sock_t sock;
	bool failed;
};

/*
 * Parse an HTTP Range value ("bytes=S-E", "bytes=S-", or "bytes=-N") against
 * total_size. Returns -OSSUP_ERANGE when the byte range cannot be satisfied.
 */
int ossup_parse_http_range(const char *val, uint64_t total_size,
			   struct ossup_http_range *out)
{
	const char *p, *dash;
	char *endp = NULL;

	if (!out)
		return -OSSUP_EINVAL;
	memset(out, 0, sizeof(*out));

	if (!val || !val[0])
		return OSSUP_OK;
	while (*val == ' ' || *val == '\t')
		val++;
	if (!ossup_eq_ci_n(val, "bytes=", 6))
		return -OSSUP_ERANGE;
	if (total_size == 0)
		return -OSSUP_ERANGE;

	p = val + 6;
	dash = strchr(p, '-');
	if (!dash)
		return -OSSUP_ERANGE;

	out->has_range = true;
	if (dash == p) {
		/* Suffix range: bytes=-N */
		uint64_t suffix = strtoull(dash + 1, &endp, 10);
		if (!endp || endp == dash + 1 || suffix == 0)
			return -OSSUP_ERANGE;
		out->start = suffix >= total_size ? 0 : total_size - suffix;
		out->end = total_size - 1ULL;
		return OSSUP_OK;
	}

	out->start = strtoull(p, &endp, 10);
	if (!endp || endp != dash || out->start >= total_size)
		return -OSSUP_ERANGE;

	if (dash[1] == '\0' || dash[1] == '\r' || dash[1] == '\n' || dash[1] == ',') {
		out->end = total_size - 1ULL;
	} else {
		out->end = strtoull(dash + 1, &endp, 10);
		if (!endp || endp == dash + 1 || out->end < out->start)
			return -OSSUP_ERANGE;
		if (out->end >= total_size)
			out->end = total_size - 1ULL;
	}
	return OSSUP_OK;
}

static void reply_status(ossup_sock_t s, const char *status, const char *extra)
{
	char buf[320];
	int n = snprintf(buf, sizeof(buf),
			 "HTTP/1.1 %s\r\n%sContent-Length: 0\r\n"
			 "Connection: close\r\n\r\n",
			 status, extra ? extra : "");
	if (n > 0)
		(void)ossup_pal_sock_send_all(s, buf, (size_t)n);
}

static int sock_emit(void *ctx, const uint8_t *data, size_t len)
{
	struct sock_emit_ctx *sc = ctx;

	if (len == 0)
		return OSSUP_OK;
	if (ossup_pal_sock_send_all(sc->sock, data, len) < 0) {
		sc->failed = true;
		return -OSSUP_ENET;
	}
	return OSSUP_OK;
}

static size_t curl_stream_cb(char *ptr, size_t size, size_t nmemb, void *ud)
{
	struct sock_emit_ctx *sc = ud;
	size_t n = size * nmemb;

	if (sock_emit(sc, (const uint8_t *)ptr, n) < 0)
		return 0;
	return n;
}

/* Stream a signed OSS byte range directly into client socket without buffering. */
static int stream_from_oss(const struct ossup_cfg *cfg,
			   const char *upstream_proxy,
			   const char *bucket, const char *key,
			   uint64_t start, uint64_t end,
			   struct sock_emit_ctx *emit_ctx)
{
	struct ossup_buf url = OSSUP_BUF_INIT;
	struct curl_slist *hdrs = NULL;
	char line[128];
	CURL *curl = NULL;
	CURLcode cc;
	int ret;

	ret = ossup_http_build_signed(cfg, "GET", bucket, key, NULL,
				      &url, &hdrs);
	if (ret < 0)
		goto out;
	snprintf(line, sizeof(line), "Range: bytes=%llu-%llu",
		 (unsigned long long)start, (unsigned long long)end);
	hdrs = curl_slist_append(hdrs, line);

	curl = curl_easy_init();
	if (!curl) {
		ret = -OSSUP_ENOMEM;
		goto out;
	}
	curl_easy_setopt(curl, CURLOPT_URL, url.data);
	curl_easy_setopt(curl, CURLOPT_HTTPHEADER, hdrs);
	curl_easy_setopt(curl, CURLOPT_WRITEFUNCTION, curl_stream_cb);
	curl_easy_setopt(curl, CURLOPT_WRITEDATA, emit_ctx);
	curl_easy_setopt(curl, CURLOPT_NOSIGNAL, 1L);
	curl_easy_setopt(curl, CURLOPT_CONNECTTIMEOUT, 10L);
	curl_easy_setopt(curl, CURLOPT_TCP_KEEPALIVE, 1L);
	curl_easy_setopt(curl, CURLOPT_FAILONERROR, 1L);
	if (upstream_proxy && upstream_proxy[0])
		curl_easy_setopt(curl, CURLOPT_PROXY, upstream_proxy);

	cc = curl_easy_perform(curl);
	ret = (cc == CURLE_OK) ? OSSUP_OK : -OSSUP_ENET;

out:
	if (curl)
		curl_easy_cleanup(curl);
	curl_slist_free_all(hdrs);
	ossup_buf_free(&url);
	return ret;
}

static void *stream_worker(void *arg)
{
	struct stream_conn_ctx *ctx = arg;
	struct ossup_stream_proxy *p = ctx->proxy;
	ossup_sock_t client = ctx->client;
	char req[STREAM_MAX_HDR + 1];
	char method[16], path[256], range_val[128], resp_hdr[512];
	struct ossup_cfg cfg_copy;
	char proxy_copy[256];
	struct stream_entry entry;
	struct ossup_http_range hr = { 0 };
	ossup_stream_backend_fn backend = NULL;
	void *backend_ctx = NULL;
	size_t have = 0, i;
	uint32_t stream_id = 0;
	bool found = false, is_head = false;
	uint64_t send_start = 0, send_end = 0, content_len = 0;
	int n;

	free(ctx);
	ossup_pal_sock_set_timeouts(client, 15000);

	while (have < STREAM_MAX_HDR) {
		size_t got = 0;

		if (ossup_pal_sock_recv(client, req + have,
					STREAM_MAX_HDR - have, &got) < 0 ||
		    got == 0)
			goto out;
		have += got;
		req[have] = '\0';
		if (strstr(req, "\r\n\r\n"))
			break;
	}

	if (sscanf(req, "%15s %255s", method, path) != 2) {
		reply_status(client, "400 Bad Request", NULL);
		goto out;
	}
	is_head = (strcmp(method, "HEAD") == 0);
	if (!is_head && strcmp(method, "GET") != 0) {
		reply_status(client, "405 Method Not Allowed", NULL);
		goto out;
	}

	/* Authenticate path: /s/<32-hex-token>/<id> */
	if (strncmp(path, "/s/", 3) != 0 || strlen(path) < 37 || path[35] != '/' ||
	    CRYPTO_memcmp(path + 3, p->token, 32) != 0) {
		reply_status(client, "403 Forbidden", NULL);
		goto out;
	}
	stream_id = (uint32_t)strtoul(path + 36, NULL, 10);

	memset(&entry, 0, sizeof(entry));
	ossup_pal_mutex_lock(&p->mtx);
	cfg_copy = p->cfg;
	ossup_strlcpy(proxy_copy, p->upstream_proxy, sizeof(proxy_copy));
	backend = p->test_backend;
	backend_ctx = p->test_backend_ctx;
	for (i = 0; i < STREAM_SLOTS; i++) {
		if (p->slots[i].valid && p->slots[i].id == stream_id) {
			entry = p->slots[i];
			found = true;
			break;
		}
	}
	ossup_pal_mutex_unlock(&p->mtx);

	if (!found) {
		reply_status(client, "404 Not Found", NULL);
		goto out;
	}

	/* Resolve unknown size once via HEAD if caller passed 0. */
	if (entry.size == 0 && !backend) {
		struct ossup_client *tmp = ossup_client_create(&cfg_copy);
		if (tmp) {
			if (proxy_copy[0])
				ossup_client_set_proxy(tmp, proxy_copy);
			(void)ossup_head_object(tmp, entry.bucket, entry.key,
						&entry.size);
			ossup_client_destroy(tmp);
		}
	}

	if (ossup_http_find_header(req, "range", range_val, sizeof(range_val))) {
		if (ossup_parse_http_range(range_val, entry.size, &hr) < 0) {
			char extra[96];
			snprintf(extra, sizeof(extra),
				 "Content-Range: bytes */%llu\r\n",
				 (unsigned long long)entry.size);
			reply_status(client, "416 Range Not Satisfiable", extra);
			goto out;
		}
	}

	if (hr.has_range) {
		send_start = hr.start;
		send_end = hr.end;
		content_len = send_end - send_start + 1ULL;
		n = snprintf(resp_hdr, sizeof(resp_hdr),
			     "HTTP/1.1 206 Partial Content\r\n"
			     "Accept-Ranges: bytes\r\n"
			     "Content-Type: application/octet-stream\r\n"
			     "Content-Range: bytes %llu-%llu/%llu\r\n"
			     "Content-Length: %llu\r\n"
			     "Connection: close\r\n\r\n",
			     (unsigned long long)send_start,
			     (unsigned long long)send_end,
			     (unsigned long long)entry.size,
			     (unsigned long long)content_len);
	} else {
		send_start = 0;
		send_end = entry.size > 0 ? entry.size - 1ULL : 0;
		content_len = entry.size;
		n = snprintf(resp_hdr, sizeof(resp_hdr),
			     "HTTP/1.1 200 OK\r\n"
			     "Accept-Ranges: bytes\r\n"
			     "Content-Type: application/octet-stream\r\n"
			     "Content-Length: %llu\r\n"
			     "Connection: close\r\n\r\n",
			     (unsigned long long)content_len);
	}
	if (n <= 0 || ossup_pal_sock_send_all(client, resp_hdr, (size_t)n) < 0)
		goto out;

	if (is_head || content_len == 0)
		goto out;

	{
		struct sock_emit_ctx emit_ctx = { client, false };
		if (backend)
			(void)backend(backend_ctx, entry.bucket, entry.key,
				      send_start, send_end, sock_emit, &emit_ctx);
		else
			(void)stream_from_oss(&cfg_copy, proxy_copy,
					      entry.bucket, entry.key,
					      send_start, send_end, &emit_ctx);
	}

out:
	ossup_pal_sock_close(client);
	return NULL;
}

static void *stream_accept_loop(void *arg)
{
	struct ossup_stream_proxy *p = arg;

	while (atomic_load(&p->running)) {
		ossup_sock_t client = OSSUP_INVALID_SOCK;
		struct stream_conn_ctx *ctx;
		int rc = ossup_pal_tcp_accept(p->listen_sock, 100, &client);

		if (rc == -OSSUP_ERANGE)
			continue;
		if (rc < 0)
			break;

		ctx = malloc(sizeof(*ctx));
		if (!ctx) {
			ossup_pal_sock_close(client);
			continue;
		}
		ctx->proxy = p;
		ctx->client = client;
		if (ossup_pal_thread_spawn(NULL, stream_worker, ctx, true) < 0) {
			free(ctx);
			ossup_pal_sock_close(client);
		}
	}
	return NULL;
}

/*
 * Start a loopback authenticated HTTP Range streaming server for libmpv or
 * external players so huge private OSS media files seek instantly with ~64 KB RAM.
 */
int ossup_stream_proxy_start(const struct ossup_cfg *cfg,
			     const char *upstream_proxy_url,
			     struct ossup_stream_proxy **out)
{
	struct ossup_stream_proxy *p;
	int ret;

	if (!cfg || !out)
		return -OSSUP_EINVAL;
	*out = NULL;

	ret = ossup_pal_net_init();
	if (ret < 0)
		return ret;

	p = calloc(1, sizeof(*p));
	if (!p)
		return -OSSUP_ENOMEM;
	p->listen_sock = OSSUP_INVALID_SOCK;
	p->cfg = *cfg;
	p->cfg.accounts = NULL;
	p->cfg.account_count = 0;
	ossup_normalize_endpoint(cfg->endpoint, p->cfg.endpoint,
				 sizeof(p->cfg.endpoint));
	if (upstream_proxy_url)
		ossup_strlcpy(p->upstream_proxy, upstream_proxy_url,
			      sizeof(p->upstream_proxy));

	ret = ossup_pal_mutex_init(&p->mtx);
	if (ret < 0) {
		free(p);
		return ret;
	}

	ret = ossup_hex_random(p->token, 16);
	if (ret < 0)
		goto err_mtx;

	ret = ossup_pal_tcp_listen_loopback(&p->port, &p->listen_sock);
	if (ret < 0)
		goto err_mtx;

	atomic_store(&p->running, 1);
	ret = ossup_pal_thread_spawn(&p->accept_thr, stream_accept_loop,
				     p, false);
	if (ret < 0)
		goto err_sock;

	*out = p;
	return OSSUP_OK;

err_sock:
	ossup_pal_sock_close(p->listen_sock);
err_mtx:
	ossup_pal_mutex_destroy(&p->mtx);
	free(p);
	return ret;
}

void ossup_stream_proxy_stop(struct ossup_stream_proxy *p)
{
	if (!p)
		return;
	atomic_store(&p->running, 0);
	ossup_pal_thread_join(p->accept_thr);
	ossup_pal_sock_close(p->listen_sock);
	ossup_pal_mutex_destroy(&p->mtx);
	free(p);
}

int ossup_stream_proxy_set_endpoint(struct ossup_stream_proxy *p,
				    const char *endpoint)
{
	if (!p || !endpoint)
		return -OSSUP_EINVAL;
	ossup_pal_mutex_lock(&p->mtx);
	ossup_normalize_endpoint(endpoint, p->cfg.endpoint,
				 sizeof(p->cfg.endpoint));
	ossup_pal_mutex_unlock(&p->mtx);
	return OSSUP_OK;
}

int ossup_stream_proxy_register(struct ossup_stream_proxy *p,
				const char *bucket, const char *key,
				uint64_t known_size,
				char *out_url, size_t cap)
{
	struct stream_entry *slot;
	uint32_t id;
	int n;

	if (!p || !bucket || !bucket[0] || !key || !key[0] || !out_url || cap < 64)
		return -OSSUP_EINVAL;

	ossup_pal_mutex_lock(&p->mtx);
	id = ++p->next_id;
	slot = &p->slots[id % STREAM_SLOTS];
	slot->id = id;
	ossup_strlcpy(slot->bucket, bucket, sizeof(slot->bucket));
	ossup_strlcpy(slot->key, key, sizeof(slot->key));
	slot->size = known_size;
	slot->valid = true;
	ossup_pal_mutex_unlock(&p->mtx);

	n = snprintf(out_url, cap, "http://127.0.0.1:%u/s/%s/%u",
		     (unsigned)p->port, p->token, (unsigned)id);
	if (n < 0 || (size_t)n >= cap)
		return -OSSUP_ENOSPC;
	return OSSUP_OK;
}

void ossup_stream_proxy_set_backend(struct ossup_stream_proxy *p,
				    ossup_stream_backend_fn fn, void *ctx)
{
	if (!p)
		return;
	ossup_pal_mutex_lock(&p->mtx);
	p->test_backend = fn;
	p->test_backend_ctx = ctx;
	ossup_pal_mutex_unlock(&p->mtx);
}
