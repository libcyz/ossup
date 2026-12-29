/* SPDX-License-Identifier: Apache-2.0 */
#include "internal/buf.h"
#include "internal/client.h"
#include "internal/pal.h"
#include "ossup.h"

#include <ctype.h>
#include <openssl/crypto.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define DNS_CACHE_SLOTS 64U
#define DNS_TTL_SEC     60U
#define SRC_TTL_SEC     10U
#define CONNECT_MS      10000U
#define DNS_TIMEOUT_MS  2000U
#define MAX_HDR_BYTES   16384U

static const uint8_t PUBLIC_DNS[3][4] = {
	{ 223, 5, 5, 5 },     /* AliDNS */
	{ 119, 29, 29, 29 },  /* DNSPod */
	{ 114, 114, 114, 114 },
};

struct dns_slot {
	char host[256];
	uint32_t ip_be;
	uint64_t expires_at;
};

struct ossup_direct_tunnel {
	ossup_sock_t listen_sock;
	ossup_thread_t accept_thr;
	atomic_int running;
	uint16_t port;
	char expected_auth[128];
	char proxy_url[160];

	struct ossup_mutex cache_mtx;
	struct dns_slot dns_cache[DNS_CACHE_SLOTS];
	size_t dns_next;
	uint32_t cached_src_be;
	bool cached_src_ok;
	uint64_t cached_src_at;
};

struct direct_conn_ctx {
	struct ossup_direct_tunnel *tunnel;
	ossup_sock_t client;
};

static uint32_t pack_ipv4_be(uint8_t a, uint8_t b, uint8_t c, uint8_t d)
{
	uint8_t oct[4] = { a, b, c, d };
	uint32_t v;

	memcpy(&v, oct, sizeof(v));
	return v;
}

static bool parse_ipv4_be(const char *s, uint32_t *out_be)
{
	unsigned oct[4];
	int i = 0;
	const char *p = s;

	if (!s || !s[0])
		return false;

	for (i = 0; i < 4; i++) {
		unsigned val = 0;
		int digits = 0;

		while (*p >= '0' && *p <= '9') {
			val = val * 10U + (unsigned)(*p - '0');
			if (val > 255U)
				return false;
			digits++;
			p++;
		}
		if (digits == 0)
			return false;
		oct[i] = val;
		if (i < 3) {
			if (*p != '.')
				return false;
			p++;
		}
	}
	if (*p != '\0')
		return false;

	*out_be = pack_ipv4_be((uint8_t)oct[0], (uint8_t)oct[1],
			       (uint8_t)oct[2], (uint8_t)oct[3]);
	return true;
}

/* RFC 2544 benchmark range (198.18.0.0/15) used by Clash/sing-box TUN fake-ip. */
bool ossup_is_fake_ipv4(uint32_t ip_be)
{
	uint8_t oct[4];

	memcpy(oct, &ip_be, sizeof(oct));
	return oct[0] == 198U && (oct[1] == 18U || oct[1] == 19U);
}

/* Parse Linux /proc/net/route and pick the lowest-metric default gateway. */
int ossup_parse_linux_route(const char *table, uint32_t *out_gw_be)
{
	const char *line = table;
	bool found = false;
	uint32_t best_metric = 0xFFFFFFFFU, best_gw = 0;

	if (!table || !out_gw_be)
		return -OSSUP_EINVAL;

	/* Skip header line */
	line = strchr(line, '\n');
	if (!line)
		return -OSSUP_ENOENT;
	line++;

	while (*line) {
		char iface[64];
		unsigned long dest = 0, gw = 0, flags = 0, ref = 0, use = 0;
		unsigned long metric = 0, mask = 0;
		int n;

		n = sscanf(line, "%63s %lx %lx %lx %lu %lu %lu %lx",
			   iface, &dest, &gw, &flags, &ref, &use, &metric, &mask);
		if (n == 8 && dest == 0 && mask == 0 && (flags & 0x3UL) == 0x3UL) {
			/* /proc/net/route prints gateway in host-order hex (little-endian on x86/arm64). */
			uint32_t gw_be = pack_ipv4_be(
				(uint8_t)(gw & 0xFFUL),
				(uint8_t)((gw >> 8) & 0xFFUL),
				(uint8_t)((gw >> 16) & 0xFFUL),
				(uint8_t)((gw >> 24) & 0xFFUL));
			if (!ossup_is_fake_ipv4(gw_be) &&
			    (!found || (uint32_t)metric < best_metric)) {
				best_metric = (uint32_t)metric;
				best_gw = gw_be;
				found = true;
			}
		}
		line = strchr(line, '\n');
		if (!line)
			break;
		line++;
	}

	if (!found)
		return -OSSUP_ENOENT;
	*out_gw_be = best_gw;
	return OSSUP_OK;
}

/* Parse Windows `route print -4 0.0.0.0` output and skip TUN on-link/fake-ip routes. */
int ossup_parse_win_route(const char *table, uint32_t *out_iface_be)
{
	const char *line = table;
	bool found = false;
	uint32_t best_metric = 0xFFFFFFFFU, best_ip = 0;

	if (!table || !out_iface_be)
		return -OSSUP_EINVAL;

	while (*line) {
		char dst[32], mask[32], gw[32], iface[32];
		unsigned long metric = 0;
		uint32_t gw_be = 0, iface_be = 0;
		int n;

		n = sscanf(line, " %31s %31s %31s %31s %lu",
			   dst, mask, gw, iface, &metric);
		if (n == 5 && strcmp(dst, "0.0.0.0") == 0 &&
		    strcmp(mask, "0.0.0.0") == 0 &&
		    parse_ipv4_be(gw, &gw_be) &&
		    parse_ipv4_be(iface, &iface_be) &&
		    !ossup_is_fake_ipv4(iface_be)) {
			if (!found || (uint32_t)metric < best_metric) {
				best_metric = (uint32_t)metric;
				best_ip = iface_be;
				found = true;
			}
		}
		line = strchr(line, '\n');
		if (!line)
			break;
		line++;
	}

	if (!found)
		return -OSSUP_ENOENT;
	*out_iface_be = best_ip;
	return OSSUP_OK;
}

/* Build an RFC 1035 DNS A-record query directly into a caller-supplied buffer. */
int ossup_dns_build_query(uint16_t id, const char *host,
			  uint8_t *out, size_t cap, size_t *out_len)
{
	size_t pos = 12, hlen;
	const char *p, *end;

	if (!host || !host[0] || !out || !out_len || cap < 32)
		return -OSSUP_EINVAL;

	hlen = strlen(host);
	while (hlen > 0 && host[hlen - 1] == '.')
		hlen--;
	if (hlen == 0 || hlen > 253)
		return -OSSUP_EINVAL;

	memset(out, 0, 12);
	out[0] = (uint8_t)(id >> 8);
	out[1] = (uint8_t)(id & 0xFFU);
	out[2] = 0x01U; /* RD = 1 */
	out[5] = 0x01U; /* QDCOUNT = 1 */

	p = host;
	end = host + hlen;
	while (p < end) {
		const char *dot = memchr(p, '.', (size_t)(end - p));
		size_t llen = dot ? (size_t)(dot - p) : (size_t)(end - p);

		if (llen == 0 || llen > 63 || pos + 1 + llen + 5 > cap)
			return -OSSUP_EINVAL;
		out[pos++] = (uint8_t)llen;
		memcpy(out + pos, p, llen);
		pos += llen;
		p = dot ? dot + 1 : end;
	}

	out[pos++] = 0x00U; /* Root label */
	out[pos++] = 0x00U;
	out[pos++] = 0x01U; /* QTYPE = A */
	out[pos++] = 0x00U;
	out[pos++] = 0x01U; /* QCLASS = IN */

	*out_len = pos;
	return OSSUP_OK;
}

static bool skip_dns_name(const uint8_t *msg, size_t len, size_t *pos)
{
	size_t i = *pos;
	unsigned steps = 0;

	while (i < len && steps++ < 128U) {
		uint8_t b = msg[i];
		if ((b & 0xC0U) == 0xC0U) {
			if (i + 2 > len)
				return false;
			*pos = i + 2;
			return true;
		}
		i++;
		if (b == 0) {
			*pos = i;
			return true;
		}
		if (b > 63U || b > len - i)
			return false;
		i += b;
	}
	return false;
}

/* Parse the first non-fake-ip A record from an RFC 1035 DNS reply. */
int ossup_dns_parse_answer(const uint8_t *msg, size_t len, uint16_t id,
			   uint32_t *out_ip_be)
{
	uint16_t rx_id, qd, an, i;
	size_t pos = 12;

	if (!msg || !out_ip_be || len < 12)
		return -OSSUP_EPARSE;

	rx_id = (uint16_t)(((uint16_t)msg[0] << 8) | msg[1]);
	if (rx_id != id || (msg[3] & 0x0FU) != 0)
		return -OSSUP_EPARSE;

	qd = (uint16_t)(((uint16_t)msg[4] << 8) | msg[5]);
	an = (uint16_t)(((uint16_t)msg[6] << 8) | msg[7]);

	for (i = 0; i < qd; i++) {
		if (!skip_dns_name(msg, len, &pos) || pos + 4 > len)
			return -OSSUP_EPARSE;
		pos += 4;
	}

	for (i = 0; i < an; i++) {
		uint16_t rtype, rdlen;

		if (!skip_dns_name(msg, len, &pos) || pos + 10 > len)
			return -OSSUP_EPARSE;
		rtype = (uint16_t)(((uint16_t)msg[pos] << 8) | msg[pos + 1]);
		rdlen = (uint16_t)(((uint16_t)msg[pos + 8] << 8) | msg[pos + 9]);
		pos += 10;
		if (rdlen > len - pos)
			return -OSSUP_EPARSE;

		if (rtype == 1U && rdlen == 4U) {
			uint32_t ip_be;
			memcpy(&ip_be, msg + pos, 4);
			if (!ossup_is_fake_ipv4(ip_be)) {
				*out_ip_be = ip_be;
				return OSSUP_OK;
			}
		}
		pos += rdlen;
	}
	return -OSSUP_ENOENT;
}

int ossup_parse_connect_req(const char *head, char *host, size_t host_cap,
			    uint16_t *out_port)
{
	const char *eol, *p, *target_end, *colon;
	unsigned long port_v;
	char *endptr = NULL;
	size_t hlen;

	if (!head || !host || host_cap < 2 || !out_port)
		return -OSSUP_EINVAL;

	eol = strstr(head, "\r\n");
	if (!eol)
		eol = strchr(head, '\n');
	if (!eol)
		return -OSSUP_EPARSE;

	if ((size_t)(eol - head) < 10 || !ossup_eq_ci_n(head, "CONNECT ", 8))
		return -OSSUP_EPARSE;

	p = head + 8;
	while (p < eol && *p == ' ')
		p++;
	target_end = p;
	while (target_end < eol && *target_end != ' ')
		target_end++;
	if (target_end <= p)
		return -OSSUP_EPARSE;

	colon = target_end;
	while (colon > p && *colon != ':')
		colon--;
	if (colon <= p || colon + 1 >= target_end)
		return -OSSUP_EPARSE;

	port_v = strtoul(colon + 1, &endptr, 10);
	if (!endptr || endptr != target_end || port_v == 0 || port_v > 65535UL)
		return -OSSUP_EPARSE;

	if (*p == '[' && colon[-1] == ']') {
		p++;
		colon--;
	}
	hlen = (size_t)(colon - p);
	if (hlen == 0 || hlen >= host_cap)
		return -OSSUP_ENOSPC;

	memcpy(host, p, hlen);
	host[hlen] = '\0';
	*out_port = (uint16_t)port_v;
	return OSSUP_OK;
}

bool ossup_check_proxy_auth(const char *head, const char *expected_auth)
{
	char val[256];
	size_t exp_len;

	if (!head || !expected_auth || !expected_auth[0])
		return false;
	if (!ossup_http_find_header(head, "proxy-authorization",
				    val, sizeof(val)))
		return false;
	exp_len = strlen(expected_auth);
	return strlen(val) == exp_len &&
	       CRYPTO_memcmp(val, expected_auth, exp_len) == 0;
}

static bool get_cached_source_ip(struct ossup_direct_tunnel *t, uint32_t *out_be)
{
	uint64_t now = ossup_pal_monotonic_sec();
	uint32_t ip = 0;
	bool ok;

	ossup_pal_mutex_lock(&t->cache_mtx);
	if (t->cached_src_at != 0 && now - t->cached_src_at < SRC_TTL_SEC) {
		ok = t->cached_src_ok;
		ip = t->cached_src_be;
		ossup_pal_mutex_unlock(&t->cache_mtx);
		if (ok)
			*out_be = ip;
		return ok;
	}
	ossup_pal_mutex_unlock(&t->cache_mtx);

	ok = (ossup_pal_detect_source_ipv4(&ip) == OSSUP_OK);

	ossup_pal_mutex_lock(&t->cache_mtx);
	t->cached_src_ok = ok;
	t->cached_src_be = ip;
	t->cached_src_at = now;
	ossup_pal_mutex_unlock(&t->cache_mtx);

	if (ok)
		*out_be = ip;
	return ok;
}

static int resolve_direct_v4(struct ossup_direct_tunnel *t, const char *host,
			     uint32_t src_be, uint32_t *out_ip_be)
{
	char lower[256];
	uint8_t qbuf[512], rbuf[1500];
	size_t i, qlen = 0, rlen = 0;
	uint64_t now = ossup_pal_monotonic_sec();
	uint32_t ip_be = 0;
	bool found = false;

	if (parse_ipv4_be(host, out_ip_be))
		return OSSUP_OK;

	ossup_strlcpy(lower, host, sizeof(lower));
	for (i = 0; lower[i]; i++)
		lower[i] = (char)tolower((unsigned char)lower[i]);

	ossup_pal_mutex_lock(&t->cache_mtx);
	for (i = 0; i < DNS_CACHE_SLOTS; i++) {
		if (t->dns_cache[i].expires_at > now &&
		    strcmp(t->dns_cache[i].host, lower) == 0) {
			*out_ip_be = t->dns_cache[i].ip_be;
			ossup_pal_mutex_unlock(&t->cache_mtx);
			return OSSUP_OK;
		}
	}
	ossup_pal_mutex_unlock(&t->cache_mtx);

	for (i = 0; i < 3; i++) {
		uint8_t id_bytes[2];
		uint16_t id;
		uint32_t srv_be;

		if (ossup_pal_random_bytes(id_bytes, 2) < 0)
			id = (uint16_t)(now ^ (i + 0x5A3CU));
		else
			id = (uint16_t)(((uint16_t)id_bytes[0] << 8) | id_bytes[1]);

		if (ossup_dns_build_query(id, lower, qbuf, sizeof(qbuf), &qlen) < 0)
			return -OSSUP_EINVAL;

		srv_be = pack_ipv4_be(PUBLIC_DNS[i][0], PUBLIC_DNS[i][1],
				      PUBLIC_DNS[i][2], PUBLIC_DNS[i][3]);
		if (ossup_pal_udp_exchange_v4(src_be, srv_be, 53, qbuf, qlen,
					      rbuf, sizeof(rbuf), &rlen,
					      DNS_TIMEOUT_MS) == OSSUP_OK &&
		    ossup_dns_parse_answer(rbuf, rlen, id, &ip_be) == OSSUP_OK) {
			found = true;
			break;
		}
	}

	if (!found && ossup_pal_resolve_system_v4(lower, &ip_be) == OSSUP_OK)
		found = true;

	if (!found)
		return -OSSUP_ENOENT;

	ossup_pal_mutex_lock(&t->cache_mtx);
	i = t->dns_next++ % DNS_CACHE_SLOTS;
	ossup_strlcpy(t->dns_cache[i].host, lower, sizeof(t->dns_cache[i].host));
	t->dns_cache[i].ip_be = ip_be;
	t->dns_cache[i].expires_at = now + DNS_TTL_SEC;
	ossup_pal_mutex_unlock(&t->cache_mtx);

	*out_ip_be = ip_be;
	return OSSUP_OK;
}

static void send_http_reply(ossup_sock_t s, const char *status)
{
	char resp[160];
	int n = snprintf(resp, sizeof(resp),
			 "HTTP/1.1 %s\r\nContent-Length: 0\r\n\r\n", status);
	if (n > 0)
		(void)ossup_pal_sock_send_all(s, resp, (size_t)n);
}

static void *handle_connect_worker(void *arg)
{
	struct direct_conn_ctx *ctx = arg;
	struct ossup_direct_tunnel *t = ctx->tunnel;
	ossup_sock_t client = ctx->client, upstream = OSSUP_INVALID_SOCK;
	char hdr[MAX_HDR_BYTES + 1];
	char host[256];
	uint16_t port = 0;
	size_t have = 0, head_end = 0;
	uint32_t src_be = 0, dst_be = 0;

	free(ctx);
	ossup_pal_sock_set_timeouts(client, 15000);

	while (have < MAX_HDR_BYTES) {
		size_t got = 0;
		char *found;

		if (ossup_pal_sock_recv(client, hdr + have,
					MAX_HDR_BYTES - have, &got) < 0 ||
		    got == 0)
			goto out;
		have += got;
		hdr[have] = '\0';
		found = strstr(hdr, "\r\n\r\n");
		if (found) {
			head_end = (size_t)(found - hdr) + 4;
			break;
		}
	}
	if (head_end == 0) {
		send_http_reply(client, "431 Request Header Fields Too Large");
		goto out;
	}

	if (ossup_parse_connect_req(hdr, host, sizeof(host), &port) < 0) {
		send_http_reply(client, "405 Method Not Allowed");
		goto out;
	}
	if (!ossup_check_proxy_auth(hdr, t->expected_auth)) {
		send_http_reply(client, "407 Proxy Authentication Required");
		goto out;
	}

	if (get_cached_source_ip(t, &src_be) &&
	    resolve_direct_v4(t, host, src_be, &dst_be) == OSSUP_OK) {
		uint8_t first_oct = ((const uint8_t *)&dst_be)[0];
		uint32_t bind_src = (first_oct == 127U) ? 0U : src_be;
		if (ossup_pal_tcp_connect_v4(bind_src, dst_be, port,
					     CONNECT_MS, &upstream) < 0) {
			send_http_reply(client, "502 Bad Gateway");
			goto out;
		}
	} else if (ossup_pal_tcp_connect_host(host, port,
					      CONNECT_MS, &upstream) < 0) {
		send_http_reply(client, "502 Bad Gateway");
		goto out;
	}

	if (ossup_pal_sock_send_all(client,
				    "HTTP/1.1 200 Connection Established\r\n\r\n",
				    39) < 0)
		goto out;

	if (have > head_end &&
	    ossup_pal_sock_send_all(upstream, hdr + head_end,
				    have - head_end) < 0)
		goto out;

	(void)ossup_pal_relay_bidirectional(client, upstream);

out:
	ossup_pal_sock_close(upstream);
	ossup_pal_sock_close(client);
	return NULL;
}

static void *direct_accept_loop(void *arg)
{
	struct ossup_direct_tunnel *t = arg;

	while (atomic_load(&t->running)) {
		ossup_sock_t client = OSSUP_INVALID_SOCK;
		struct direct_conn_ctx *ctx;
		int rc = ossup_pal_tcp_accept(t->listen_sock, 100, &client);

		if (rc == -OSSUP_ERANGE)
			continue;
		if (rc < 0)
			break;

		ctx = malloc(sizeof(*ctx));
		if (!ctx) {
			ossup_pal_sock_close(client);
			continue;
		}
		ctx->tunnel = t;
		ctx->client = client;
		if (ossup_pal_thread_spawn(NULL, handle_connect_worker,
					   ctx, true) < 0) {
			free(ctx);
			ossup_pal_sock_close(client);
		}
	}
	return NULL;
}

/*
 * Start a loopback authenticated HTTP CONNECT tunnel that bypasses TUN proxies
 * by binding outbound DNS + TCP sockets directly to the physical NIC IPv4.
 */
int ossup_direct_start(struct ossup_direct_tunnel **out)
{
	struct ossup_direct_tunnel *t;
	char tok[33], userpass[48], b64[96];
	size_t b64_len = 0;
	int ret;

	if (!out)
		return -OSSUP_EINVAL;
	*out = NULL;

	ret = ossup_pal_net_init();
	if (ret < 0)
		return ret;

	t = calloc(1, sizeof(*t));
	if (!t)
		return -OSSUP_ENOMEM;
	t->listen_sock = OSSUP_INVALID_SOCK;

	ret = ossup_pal_mutex_init(&t->cache_mtx);
	if (ret < 0) {
		free(t);
		return ret;
	}

	ret = ossup_hex_random(tok, 16);
	if (ret < 0)
		goto err_mtx;

	snprintf(userpass, sizeof(userpass), "ossup:%s", tok);
	ret = ossup_b64_encode((const uint8_t *)userpass, strlen(userpass),
			       b64, sizeof(b64), &b64_len);
	if (ret < 0)
		goto err_mtx;
	snprintf(t->expected_auth, sizeof(t->expected_auth), "Basic %s", b64);

	ret = ossup_pal_tcp_listen_loopback(&t->port, &t->listen_sock);
	if (ret < 0)
		goto err_mtx;

	snprintf(t->proxy_url, sizeof(t->proxy_url),
		 "http://ossup:%s@127.0.0.1:%u", tok, (unsigned)t->port);

	atomic_store(&t->running, 1);
	ret = ossup_pal_thread_spawn(&t->accept_thr, direct_accept_loop,
				     t, false);
	if (ret < 0)
		goto err_sock;

	*out = t;
	return OSSUP_OK;

err_sock:
	ossup_pal_sock_close(t->listen_sock);
err_mtx:
	ossup_pal_mutex_destroy(&t->cache_mtx);
	free(t);
	return ret;
}

void ossup_direct_stop(struct ossup_direct_tunnel *t)
{
	if (!t)
		return;
	atomic_store(&t->running, 0);
	ossup_pal_thread_join(t->accept_thr);
	ossup_pal_sock_close(t->listen_sock);
	ossup_pal_mutex_destroy(&t->cache_mtx);
	free(t);
}

const char *ossup_direct_proxy_url(const struct ossup_direct_tunnel *t)
{
	return t ? t->proxy_url : "";
}

int ossup_direct_source_ip(char *out, size_t cap)
{
	uint32_t ip_be = 0;
	uint8_t oct[4];
	int ret, n;

	if (!out || cap < 16)
		return -OSSUP_EINVAL;

	ret = ossup_pal_detect_source_ipv4(&ip_be);
	if (ret < 0)
		return ret;

	memcpy(oct, &ip_be, sizeof(oct));
	n = snprintf(out, cap, "%u.%u.%u.%u", oct[0], oct[1], oct[2], oct[3]);
	if (n < 0 || (size_t)n >= cap)
		return -OSSUP_ENOSPC;
	return OSSUP_OK;
}
