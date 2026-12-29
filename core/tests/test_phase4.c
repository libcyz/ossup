/* SPDX-License-Identifier: Apache-2.0 */
#include "internal/buf.h"
#include "internal/client.h"
#include "internal/pal.h"
#include "ossup.h"

#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static uint32_t ip4(uint8_t a, uint8_t b, uint8_t c, uint8_t d)
{
	uint8_t oct[4] = { a, b, c, d };
	uint32_t v;

	memcpy(&v, oct, sizeof(v));
	return v;
}

static void test_route_table_parsers(void)
{
	const char *linux_tbl =
		"Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n"
		"wlp0s20f3\t00000000\t01CCA8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n"
		"enp0s31f6\t00000000\t0101A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n"
		"wlp0s20f3\t00CCA8C0\t00000000\t0001\t0\t0\t600\t00FEFFFF\t0\t0\t0\n";
	const char *win_tbl =
		"IPv4 Route Table\n"
		"===========================================================================\n"
		"Active Routes:\n"
		"Network Destination        Netmask          Gateway       Interface  Metric\n"
		"          0.0.0.0          0.0.0.0         On-link       198.18.0.1      0\n"
		"          0.0.0.0          0.0.0.0      192.168.1.1    192.168.1.23     35\n";
	uint32_t gw = 0, iface = 0;

	assert(ossup_is_fake_ipv4(ip4(198, 18, 0, 1)));
	assert(ossup_is_fake_ipv4(ip4(198, 19, 255, 254)));
	assert(!ossup_is_fake_ipv4(ip4(192, 168, 1, 1)));
	assert(!ossup_is_fake_ipv4(ip4(47, 92, 17, 55)));

	assert(ossup_parse_linux_route(linux_tbl, &gw) == OSSUP_OK);
	assert(gw == ip4(192, 168, 1, 1));

	assert(ossup_parse_win_route(win_tbl, &iface) == OSSUP_OK);
	assert(iface == ip4(192, 168, 1, 23));
	printf("  PASS  test_route_table_parsers\n");
}

static void test_dns_query_and_answer(void)
{
	uint8_t msg[512];
	size_t qlen = 0;
	uint32_t resolved = 0;
	/* CNAME with compression pointer 0xc00c + A 47.92.17.55 */
	const uint8_t cname_rr[] = {
		0xc0, 0x0c, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2, 0xc0, 0x0c
	};
	const uint8_t a_rr[] = {
		0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 47, 92, 17, 55
	};
	const uint8_t fake_rr[] = {
		0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 1, 0, 4, 198, 18, 0, 31
	};

	assert(ossup_dns_build_query(0x1234, "b.oss-cn-hangzhou.aliyuncs.com",
				     msg, sizeof(msg), &qlen) == OSSUP_OK);
	msg[2] = 0x81;
	msg[3] = 0x80;
	msg[7] = 2; /* ANCOUNT = 2 */
	memcpy(msg + qlen, cname_rr, sizeof(cname_rr));
	memcpy(msg + qlen + sizeof(cname_rr), a_rr, sizeof(a_rr));

	assert(ossup_dns_parse_answer(msg, qlen + sizeof(cname_rr) + sizeof(a_rr),
				      0x1234, &resolved) == OSSUP_OK);
	assert(resolved == ip4(47, 92, 17, 55));

	/* Wrong transaction ID rejected */
	assert(ossup_dns_parse_answer(msg, qlen + sizeof(cname_rr) + sizeof(a_rr),
				      0x1235, &resolved) == -OSSUP_EPARSE);

	/* Fake-IP 198.18.0.31 rejected */
	msg[7] = 1;
	memcpy(msg + qlen, fake_rr, sizeof(fake_rr));
	assert(ossup_dns_parse_answer(msg, qlen + sizeof(fake_rr),
				      0x1234, &resolved) == -OSSUP_ENOENT);

	/* NXDOMAIN RCODE=3 rejected */
	msg[3] = 0x83;
	assert(ossup_dns_parse_answer(msg, qlen + sizeof(fake_rr),
				      0x1234, &resolved) == -OSSUP_EPARSE);
	printf("  PASS  test_dns_query_and_answer\n");
}

static void test_connect_and_http_range_parsers(void)
{
	char host[128];
	uint16_t port = 0;
	struct ossup_http_range hr;

	assert(ossup_parse_connect_req(
		"CONNECT b.oss-cn-wulanchabu.aliyuncs.com:443 HTTP/1.1\r\nHost: x\r\n\r\n",
		host, sizeof(host), &port) == OSSUP_OK);
	assert(strcmp(host, "b.oss-cn-wulanchabu.aliyuncs.com") == 0);
	assert(port == 443);

	assert(ossup_parse_connect_req("GET / HTTP/1.1\r\n\r\n",
				       host, sizeof(host), &port) < 0);
	assert(ossup_parse_connect_req("CONNECT no-port HTTP/1.1\r\n\r\n",
				       host, sizeof(host), &port) < 0);

	assert(ossup_check_proxy_auth(
		"CONNECT a:443 HTTP/1.1\r\nproxy-authorization: Basic abc123\r\n\r\n",
		"Basic abc123"));
	assert(!ossup_check_proxy_auth(
		"CONNECT a:443 HTTP/1.1\r\nproxy-authorization: Basic wrong\r\n\r\n",
		"Basic abc123"));

	assert(ossup_parse_http_range("bytes=10-29", 100, &hr) == OSSUP_OK);
	assert(hr.has_range && hr.start == 10 && hr.end == 29);

	assert(ossup_parse_http_range("bytes=50-", 100, &hr) == OSSUP_OK);
	assert(hr.has_range && hr.start == 50 && hr.end == 99);

	assert(ossup_parse_http_range("bytes=-15", 100, &hr) == OSSUP_OK);
	assert(hr.has_range && hr.start == 85 && hr.end == 99);

	assert(ossup_parse_http_range("bytes=90-500", 100, &hr) == OSSUP_OK);
	assert(hr.has_range && hr.start == 90 && hr.end == 99);

	assert(ossup_parse_http_range("bytes=100-120", 100, &hr) == -OSSUP_ERANGE);
	assert(ossup_parse_http_range("bytes=30-10", 100, &hr) == -OSSUP_ERANGE);
	printf("  PASS  test_connect_and_http_range_parsers\n");
}

struct echo_ctx {
	ossup_sock_t listen_sock;
};

static void *echo_once_thread(void *arg)
{
	struct echo_ctx *ec = arg;
	ossup_sock_t c = OSSUP_INVALID_SOCK;
	char buf[128];
	size_t got = 0;

	if (ossup_pal_tcp_accept(ec->listen_sock, 3000, &c) == OSSUP_OK) {
		if (ossup_pal_sock_recv(c, buf, sizeof(buf), &got) == OSSUP_OK &&
		    got > 0)
			(void)ossup_pal_sock_send_all(c, buf, got);
		ossup_pal_sock_close(c);
	}
	return NULL;
}

static void http_roundtrip(uint16_t port, const char *req,
			   char *out, size_t out_cap)
{
	ossup_sock_t s = OSSUP_INVALID_SOCK;
	size_t total = 0, got = 0;

	assert(ossup_pal_tcp_connect_v4(0, ip4(127, 0, 0, 1), port, 3000, &s) == OSSUP_OK);
	assert(ossup_pal_sock_send_all(s, req, strlen(req)) == OSSUP_OK);
	while (total + 1 < out_cap) {
		if (ossup_pal_sock_recv(s, out + total, out_cap - 1 - total, &got) < 0 ||
		    got == 0)
			break;
		total += got;
	}
	out[total] = '\0';
	ossup_pal_sock_close(s);
}

static void test_direct_tunnel_loopback_e2e(void)
{
	struct ossup_direct_tunnel *t = NULL;
	const char *purl;
	const char *at, *colon;
	char userpass[64], b64[128], req[512], resp[512];
	size_t b64_len = 0, got = 0;
	uint16_t proxy_port = 0, echo_port = 0;
	struct echo_ctx ec = { OSSUP_INVALID_SOCK };
	ossup_thread_t echo_thr;
	ossup_sock_t s = OSSUP_INVALID_SOCK;

	assert(ossup_direct_start(&t) == OSSUP_OK);
	purl = ossup_direct_proxy_url(t);
	assert(strncmp(purl, "http://ossup:", 13) == 0);

	at = strchr(purl, '@');
	assert(at != NULL);
	colon = strrchr(at, ':');
	assert(colon != NULL);
	proxy_port = (uint16_t)strtoul(colon + 1, NULL, 10);
	assert(proxy_port > 0);

	/* Extract user:pass from proxy URL and encode Basic auth */
	assert((size_t)(at - (purl + 7)) < sizeof(userpass));
	memcpy(userpass, purl + 7, (size_t)(at - (purl + 7)));
	userpass[at - (purl + 7)] = '\0';
	assert(ossup_b64_encode((const uint8_t *)userpass, strlen(userpass),
				b64, sizeof(b64), &b64_len) == OSSUP_OK);

	/* Unauthenticated CONNECT -> 407 */
	http_roundtrip(proxy_port, "CONNECT 127.0.0.1:443 HTTP/1.1\r\n\r\n",
		       resp, sizeof(resp));
	assert(strstr(resp, "407 Proxy Authentication Required") != NULL);

	/* Non-CONNECT method -> 405 */
	http_roundtrip(proxy_port, "GET http://example.com/ HTTP/1.1\r\n\r\n",
		       resp, sizeof(resp));
	assert(strstr(resp, "405 Method Not Allowed") != NULL);

	/* Authenticated CONNECT tunnel to a local echo server */
	assert(ossup_pal_tcp_listen_loopback(&echo_port, &ec.listen_sock) == OSSUP_OK);
	assert(ossup_pal_thread_spawn(&echo_thr, echo_once_thread, &ec, false) == OSSUP_OK);

	assert(ossup_pal_tcp_connect_v4(0, ip4(127, 0, 0, 1), proxy_port,
					3000, &s) == OSSUP_OK);
	snprintf(req, sizeof(req),
		 "CONNECT 127.0.0.1:%u HTTP/1.1\r\n"
		 "Host: 127.0.0.1:%u\r\n"
		 "Proxy-Authorization: Basic %s\r\n\r\n",
		 (unsigned)echo_port, (unsigned)echo_port, b64);
	assert(ossup_pal_sock_send_all(s, req, strlen(req)) == OSSUP_OK);
	assert(ossup_pal_sock_recv(s, resp, sizeof(resp) - 1, &got) == OSSUP_OK);
	resp[got] = '\0';
	assert(strstr(resp, "200 Connection Established") != NULL);

	assert(ossup_pal_sock_send_all(s, "hello-libossup-tunnel", 21) == OSSUP_OK);
	assert(ossup_pal_sock_recv(s, resp, sizeof(resp) - 1, &got) == OSSUP_OK);
	resp[got] = '\0';
	assert(strcmp(resp, "hello-libossup-tunnel") == 0);

	ossup_pal_sock_close(s);
	ossup_pal_thread_join(echo_thr);
	ossup_pal_sock_close(ec.listen_sock);
	ossup_direct_stop(t);
	printf("  PASS  test_direct_tunnel_loopback_e2e\n");
}

static int mock_media_backend(void *ctx, const char *bucket, const char *key,
			      uint64_t start, uint64_t end,
			      ossup_stream_emit_fn emit, void *emit_ctx)
{
	const uint8_t *blob = ctx;
	(void)bucket;
	(void)key;
	return emit(emit_ctx, blob + (size_t)start, (size_t)(end - start + 1ULL));
}

static void test_stream_proxy_loopback_e2e(void)
{
	struct ossup_cfg cfg;
	struct ossup_stream_proxy *p = NULL;
	uint8_t media[100];
	char url[256], req[512], resp[1024];
	const char *path, *colon, *body;
	uint16_t port;
	size_t i;

	for (i = 0; i < sizeof(media); i++)
		media[i] = (uint8_t)('A' + (i % 26));

	ossup_cfg_init(&cfg);
	assert(ossup_stream_proxy_start(&cfg, NULL, &p) == OSSUP_OK);
	ossup_stream_proxy_set_backend(p, mock_media_backend, media);

	assert(ossup_stream_proxy_register(p, "demo-bkt", "video/reel.mp4",
					   sizeof(media), url,
					   sizeof(url)) == OSSUP_OK);
	colon = strrchr(url, ':');
	assert(colon != NULL);
	port = (uint16_t)strtoul(colon + 1, NULL, 10);
	path = strchr(colon, '/');
	assert(path != NULL);

	/* HEAD request */
	snprintf(req, sizeof(req), "HEAD %s HTTP/1.1\r\nHost: localhost\r\n\r\n", path);
	http_roundtrip(port, req, resp, sizeof(resp));
	assert(strstr(resp, "200 OK") != NULL);
	assert(strstr(resp, "Accept-Ranges: bytes") != NULL);
	assert(strstr(resp, "Content-Length: 100") != NULL);

	/* Range: bytes=10-29 -> 206 Partial Content with exact 20 bytes */
	snprintf(req, sizeof(req),
		 "GET %s HTTP/1.1\r\nHost: localhost\r\nRange: bytes=10-29\r\n\r\n",
		 path);
	http_roundtrip(port, req, resp, sizeof(resp));
	assert(strstr(resp, "206 Partial Content") != NULL);
	assert(strstr(resp, "Content-Range: bytes 10-29/100") != NULL);
	body = strstr(resp, "\r\n\r\n");
	assert(body != NULL);
	body += 4;
	assert(strlen(body) == 20);
	assert(memcmp(body, media + 10, 20) == 0);

	/* Suffix Range: bytes=-15 -> last 15 bytes */
	snprintf(req, sizeof(req),
		 "GET %s HTTP/1.1\r\nHost: localhost\r\nRange: bytes=-15\r\n\r\n",
		 path);
	http_roundtrip(port, req, resp, sizeof(resp));
	assert(strstr(resp, "206 Partial Content") != NULL);
	assert(strstr(resp, "Content-Range: bytes 85-99/100") != NULL);
	body = strstr(resp, "\r\n\r\n") + 4;
	assert(strlen(body) == 15);
	assert(memcmp(body, media + 85, 15) == 0);

	/* Out-of-bounds Range -> 416 */
	snprintf(req, sizeof(req),
		 "GET %s HTTP/1.1\r\nHost: localhost\r\nRange: bytes=200-300\r\n\r\n",
		 path);
	http_roundtrip(port, req, resp, sizeof(resp));
	assert(strstr(resp, "416 Range Not Satisfiable") != NULL);

	/* Bad token -> 403 Forbidden */
	http_roundtrip(port,
		       "GET /s/00000000000000000000000000000000/1 HTTP/1.1\r\n\r\n",
		       resp, sizeof(resp));
	assert(strstr(resp, "403 Forbidden") != NULL);

	ossup_stream_proxy_stop(p);
	printf("  PASS  test_stream_proxy_loopback_e2e\n");
}

int main(void)
{
	printf("Running libossup Phase 4 tests...\n");
	test_route_table_parsers();
	test_dns_query_and_answer();
	test_connect_and_http_range_parsers();
	test_direct_tunnel_loopback_e2e();
	test_stream_proxy_loopback_e2e();
	printf("All 5 Phase 4 tests passed.\n");
	return 0;
}
