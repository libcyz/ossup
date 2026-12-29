/* SPDX-License-Identifier: Apache-2.0 */
#ifndef OSSUP_INTERNAL_CLIENT_H
#define OSSUP_INTERNAL_CLIENT_H

#include "internal/buf.h"
#include "ossup.h"

#include <curl/curl.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <time.h>

struct ossup_query_kv {
	const char *key;
	const char *val;
};

struct ossup_client {
	struct ossup_cfg cfg;
	CURL *curl;
	struct ossup_buf resp_buf;
	struct ossup_buf scratch;
	char proxy_url[256];
	char last_err[512];
};

struct ossup_http_req {
	const char *method;
	const char *bucket;
	const char *key;
	const struct ossup_query_kv *query;
	size_t query_len;
	bool has_range;
	uint64_t range_start;
	uint64_t range_end;
};

struct ossup_http_resp {
	long status;
	uint64_t content_length;
	uint64_t total_size;
	const char *body;
	size_t body_len;
};

typedef int (*ossup_range_read_fn)(void *ctx, uint64_t offset, size_t len,
				   struct ossup_buf *out);

int ossup_uri_escape(struct ossup_buf *out, const char *s, bool encode_slash);

int ossup_build_canonical_query(struct ossup_buf *out,
				const struct ossup_query_kv *qv, size_t qlen);

int ossup_sign_v4_header(const char *ak, const char *sk, const char *region,
			 const char *method, const char *bucket,
			 const char *key, const char *canonical_query,
			 time_t now_utc, char *out_oss_date, size_t date_cap,
			 char *out_auth, size_t auth_cap);

int ossup_sign_v4_query(const char *ak, const char *sk, const char *region,
			const char *endpoint, const char *method,
			const char *bucket, const char *key,
			time_t now_utc, uint32_t expires_sec,
			char *out_url, size_t url_cap);

int ossup_sign_v1_header(const char *ak, const char *sk, const char *method,
			 const char *bucket, const char *key, time_t now_utc,
			 char *out_http_date, size_t date_cap,
			 char *out_auth, size_t auth_cap);

int ossup_http_do(struct ossup_client *c, const struct ossup_http_req *req,
		  struct ossup_http_resp *resp);
int ossup_http_build_signed(const struct ossup_cfg *cfg, const char *method,
			    const char *bucket, const char *key,
			    const char *canon_query, struct ossup_buf *out_url,
			    struct curl_slist **out_hdrs);

bool ossup_eq_ci_n(const char *a, const char *b, size_t n);
int ossup_hex_random(char *out, size_t nbytes);
const char *ossup_http_find_header(const char *head, const char *name,
				   char *out, size_t cap);

static inline uint16_t ossup_rd_le16(const uint8_t *p)
{
	return (uint16_t)((uint16_t)p[0] | ((uint16_t)p[1] << 8));
}

static inline uint32_t ossup_rd_le32(const uint8_t *p)
{
	return (uint32_t)p[0] | ((uint32_t)p[1] << 8) |
	       ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

static inline uint64_t ossup_rd_le64(const uint8_t *p)
{
	return (uint64_t)ossup_rd_le32(p) |
	       ((uint64_t)ossup_rd_le32(p + 4) << 32);
}

int ossup_parse_buckets_xml(const char *xml, size_t len,
			    struct ossup_bucket_list *out);
int ossup_parse_objects_xml(const char *xml, size_t len,
			    struct ossup_object_list *out);
void ossup_parse_error_xml(const char *xml, size_t len,
			   char *out, size_t cap);

int ossup_zip_open_reader(ossup_range_read_fn read_fn, void *ctx,
			  uint64_t archive_size, const char *bucket,
			  const char *key, struct ossup_zip **out);
int ossup_zip_read_reader(ossup_range_read_fn read_fn, void *ctx,
			  const struct ossup_zip *z, size_t idx,
			  size_t max_bytes, struct ossup_bytes *out);

/* Direct tunnel & stream proxy internals exposed for offline unit testing */
int ossup_dns_build_query(uint16_t id, const char *host,
			  uint8_t *out, size_t cap, size_t *out_len);
int ossup_dns_parse_answer(const uint8_t *msg, size_t len, uint16_t id,
			   uint32_t *out_ip_be);
int ossup_parse_connect_req(const char *head, char *host, size_t host_cap,
			    uint16_t *out_port);
bool ossup_check_proxy_auth(const char *head, const char *expected_auth);

struct ossup_http_range {
	bool has_range;
	uint64_t start;
	uint64_t end;
};

int ossup_parse_http_range(const char *header_val, uint64_t total_size,
			   struct ossup_http_range *out);

typedef int (*ossup_stream_emit_fn)(void *emit_ctx, const uint8_t *data,
				    size_t len);
typedef int (*ossup_stream_backend_fn)(void *ctx, const char *bucket,
				       const char *key, uint64_t start,
				       uint64_t end, ossup_stream_emit_fn emit,
				       void *emit_ctx);

void ossup_stream_proxy_set_backend(struct ossup_stream_proxy *p,
				    ossup_stream_backend_fn fn, void *ctx);

/* Transfer progress parser exposed for offline unit testing */
struct ossup_progress_line {
	bool is_progress;
	bool has_percent;
	bool has_total;
	bool has_ok;
	double percent;
	uint64_t total_num;
	uint64_t ok_num;
	char speed[32];
};

void ossup_parse_transfer_line(const char *line,
			       struct ossup_progress_line *out);

#endif /* OSSUP_INTERNAL_CLIENT_H */
