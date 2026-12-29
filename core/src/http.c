/* SPDX-License-Identifier: Apache-2.0 */
#include "internal/buf.h"
#include "internal/client.h"
#include "ossup.h"

#include <ctype.h>
#include <curl/curl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

static bool curl_inited;

static size_t write_cb(char *ptr, size_t size, size_t nmemb, void *userdata)
{
	struct ossup_buf *b = userdata;
	size_t n = size * nmemb;

	if (ossup_buf_append(b, ptr, n) < 0)
		return 0;
	return n;
}

/* Parse total size from HTTP 206 "Content-Range: bytes S-E/TOTAL" header. */
static size_t header_cb(char *ptr, size_t size, size_t nmemb, void *userdata)
{
	uint64_t *total = userdata;
	size_t n = size * nmemb;
	const char *slash, *end;
	char num[32];
	size_t digits = 0;

	if (n < 14 || !ossup_eq_ci_n(ptr, "content-range:", 14))
		return n;
	slash = memchr(ptr, '/', n);
	if (!slash)
		return n;
	slash++;
	end = ptr + n;
	while (slash < end && *slash >= '0' && *slash <= '9' &&
	       digits < sizeof(num) - 1)
		num[digits++] = *slash++;
	if (digits > 0) {
		num[digits] = '\0';
		*total = strtoull(num, NULL, 10);
	}
	return n;
}

/*
 * Create a persistent OSS client with a reusable libcurl easy handle so
 * consecutive directory listings and Range previews reuse TLS connections.
 */
struct ossup_client *ossup_client_create(const struct ossup_cfg *cfg)
{
	struct ossup_client *c;

	if (!cfg)
		return NULL;

	if (!curl_inited) {
		if (curl_global_init(CURL_GLOBAL_DEFAULT) != CURLE_OK)
			return NULL;
		curl_inited = true;
	}

	c = calloc(1, sizeof(*c));
	if (!c)
		return NULL;

	c->cfg = *cfg;
	c->cfg.accounts = NULL;
	c->cfg.account_count = 0;
	ossup_normalize_endpoint(cfg->endpoint, c->cfg.endpoint,
				 sizeof(c->cfg.endpoint));

	c->curl = curl_easy_init();
	if (!c->curl) {
		free(c);
		return NULL;
	}

	curl_easy_setopt(c->curl, CURLOPT_WRITEFUNCTION, write_cb);
	curl_easy_setopt(c->curl, CURLOPT_WRITEDATA, &c->resp_buf);
	curl_easy_setopt(c->curl, CURLOPT_NOSIGNAL, 1L);
	curl_easy_setopt(c->curl, CURLOPT_CONNECTTIMEOUT, 10L);
	curl_easy_setopt(c->curl, CURLOPT_TIMEOUT, 30L);
	curl_easy_setopt(c->curl, CURLOPT_TCP_KEEPALIVE, 1L);
	curl_easy_setopt(c->curl, CURLOPT_HTTP_VERSION, CURL_HTTP_VERSION_2TLS);
	curl_easy_setopt(c->curl, CURLOPT_USERAGENT, "libossup/0.1");
	return c;
}

void ossup_client_destroy(struct ossup_client *c)
{
	if (!c)
		return;
	if (c->curl)
		curl_easy_cleanup(c->curl);
	ossup_buf_free(&c->resp_buf);
	ossup_buf_free(&c->scratch);
	free(c);
}

int ossup_client_set_proxy(struct ossup_client *c, const char *proxy_url)
{
	if (!c)
		return -OSSUP_EINVAL;
	ossup_strlcpy(c->proxy_url, proxy_url ? proxy_url : "",
		      sizeof(c->proxy_url));
	return OSSUP_OK;
}

int ossup_client_set_endpoint(struct ossup_client *c, const char *endpoint)
{
	if (!c || !endpoint)
		return -OSSUP_EINVAL;
	ossup_normalize_endpoint(endpoint, c->cfg.endpoint,
				 sizeof(c->cfg.endpoint));
	return OSSUP_OK;
}

int ossup_client_set_timeout(struct ossup_client *c, uint32_t connect_sec,
			     uint32_t total_sec)
{
	if (!c || !c->curl)
		return -OSSUP_EINVAL;
	if (connect_sec > 0)
		curl_easy_setopt(c->curl, CURLOPT_CONNECTTIMEOUT,
				 (long)connect_sec);
	if (total_sec > 0)
		curl_easy_setopt(c->curl, CURLOPT_TIMEOUT, (long)total_sec);
	return OSSUP_OK;
}

const char *ossup_client_last_error(const struct ossup_client *c)
{
	return c ? c->last_err : "";
}

/*
 * Build virtual-hosted OSS URL and V4 (or V1 fallback) signed HTTP headers.
 * Shared by ossup_http_do, stream_proxy, and libcurl transfer fallback.
 */
int ossup_http_build_signed(const struct ossup_cfg *cfg, const char *method,
			    const char *bucket, const char *key,
			    const char *canon_query, struct ossup_buf *out_url,
			    struct curl_slist **out_hdrs)
{
	char region[64], date_val[48], auth_val[512], line[600];
	struct curl_slist *hdrs = NULL;
	time_t now = time(NULL);
	int ret;

	ossup_buf_reset(out_url);
	if (bucket && bucket[0])
		ret = ossup_buf_appendf(out_url, "https://%s.%s/",
					bucket, cfg->endpoint);
	else
		ret = ossup_buf_appendf(out_url, "https://%s/", cfg->endpoint);
	if (ret < 0)
		return ret;

	if (key && key[0]) {
		ret = ossup_uri_escape(out_url, key, false);
		if (ret < 0)
			return ret;
	}
	if (canon_query && canon_query[0]) {
		ret = ossup_buf_appendf(out_url, "?%s", canon_query);
		if (ret < 0)
			return ret;
	}

	if (ossup_region_from_endpoint(cfg->endpoint, region,
				       sizeof(region)) == OSSUP_OK) {
		ret = ossup_sign_v4_header(cfg->access_key_id,
					   cfg->access_key_secret, region,
					   method, bucket, key,
					   canon_query ? canon_query : "", now,
					   date_val, sizeof(date_val),
					   auth_val, sizeof(auth_val));
		if (ret < 0)
			return ret;
		snprintf(line, sizeof(line), "x-oss-date: %s", date_val);
		hdrs = curl_slist_append(hdrs, line);
		hdrs = curl_slist_append(hdrs,
					 "x-oss-content-sha256: UNSIGNED-PAYLOAD");
	} else {
		ret = ossup_sign_v1_header(cfg->access_key_id,
					   cfg->access_key_secret,
					   method, bucket, key, now,
					   date_val, sizeof(date_val),
					   auth_val, sizeof(auth_val));
		if (ret < 0)
			return ret;
		snprintf(line, sizeof(line), "Date: %s", date_val);
		hdrs = curl_slist_append(hdrs, line);
	}

	snprintf(line, sizeof(line), "Authorization: %s", auth_val);
	hdrs = curl_slist_append(hdrs, line);
	*out_hdrs = hdrs;
	return OSSUP_OK;
}

/*
 * Execute a signed OSS HTTP request using the client's Keep-Alive handle.
 * Response bytes remain owned by `c->resp_buf` until the next request.
 */
int ossup_http_do(struct ossup_client *c, const struct ossup_http_req *req,
		  struct ossup_http_resp *resp)
{
	struct ossup_buf query = OSSUP_BUF_INIT;
	struct curl_slist *hdrs = NULL;
	char hdr_line[128];
	CURLcode cc;
	curl_off_t cl = -1;
	uint64_t range_total = 0;
	long status = 0;
	int ret;

	if (!c || !req || !resp || !c->cfg.endpoint[0])
		return -OSSUP_EINVAL;

	memset(resp, 0, sizeof(*resp));
	c->last_err[0] = '\0';
	ossup_buf_reset(&c->resp_buf);

	ret = ossup_build_canonical_query(&query, req->query, req->query_len);
	if (ret < 0)
		goto out;

	ret = ossup_http_build_signed(&c->cfg, req->method, req->bucket,
				      req->key, query.data, &c->scratch, &hdrs);
	if (ret < 0)
		goto out;

	if (req->has_range) {
		snprintf(hdr_line, sizeof(hdr_line), "Range: bytes=%llu-%llu",
			 (unsigned long long)req->range_start,
			 (unsigned long long)req->range_end);
		hdrs = curl_slist_append(hdrs, hdr_line);
	}

	curl_easy_setopt(c->curl, CURLOPT_URL, c->scratch.data);
	curl_easy_setopt(c->curl, CURLOPT_CUSTOMREQUEST, req->method);
	curl_easy_setopt(c->curl, CURLOPT_NOBODY,
			 strcmp(req->method, "HEAD") == 0 ? 1L : 0L);
	curl_easy_setopt(c->curl, CURLOPT_HTTPHEADER, hdrs);
	/* Use gzip/deflate on full responses (e.g. ListObjectsV2 XML), but keep
	 * Range requests raw so byte offsets stay exact for ZIP/text slicing. */
	curl_easy_setopt(c->curl, CURLOPT_ACCEPT_ENCODING,
			 req->has_range ? NULL : "");
	curl_easy_setopt(c->curl, CURLOPT_HEADERFUNCTION, header_cb);
	curl_easy_setopt(c->curl, CURLOPT_HEADERDATA, &range_total);
	curl_easy_setopt(c->curl, CURLOPT_PROXY,
			 c->proxy_url[0] ? c->proxy_url : "");

	cc = curl_easy_perform(c->curl);
	if (cc != CURLE_OK) {
		ossup_strlcpy(c->last_err, curl_easy_strerror(cc),
			      sizeof(c->last_err));
		ret = -OSSUP_ENET;
		goto out;
	}

	curl_easy_getinfo(c->curl, CURLINFO_RESPONSE_CODE, &status);
	curl_easy_getinfo(c->curl, CURLINFO_CONTENT_LENGTH_DOWNLOAD_T, &cl);
	resp->status = status;
	resp->content_length = cl > 0 ? (uint64_t)cl : c->resp_buf.len;
	resp->total_size = range_total > 0 ? range_total : resp->content_length;
	resp->body = c->resp_buf.data ? c->resp_buf.data : "";
	resp->body_len = c->resp_buf.len;

	if (status >= 400) {
		ossup_parse_error_xml(resp->body, resp->body_len,
				      c->last_err, sizeof(c->last_err));
		if (!c->last_err[0])
			snprintf(c->last_err, sizeof(c->last_err),
				 "HTTP %ld", status);
		if (status == 403)
			ret = -OSSUP_EAUTH;
		else if (status == 404)
			ret = -OSSUP_ENOENT;
		else if (status == 416)
			ret = -OSSUP_ERANGE;
		else
			ret = -OSSUP_ENET;
	}

out:
	curl_slist_free_all(hdrs);
	ossup_buf_free(&query);
	return ret;
}

int ossup_presign_url(struct ossup_client *c, const char *bucket,
		      const char *key, uint32_t expires_sec,
		      char *out_url, size_t cap)
{
	char region[64];
	int ret;

	if (!c || !c->cfg.endpoint[0])
		return -OSSUP_EINVAL;

	ret = ossup_region_from_endpoint(c->cfg.endpoint, region,
					 sizeof(region));
	if (ret < 0)
		return ret;

	return ossup_sign_v4_query(c->cfg.access_key_id,
				   c->cfg.access_key_secret, region,
				   c->cfg.endpoint, "GET", bucket, key,
				   time(NULL), expires_sec, out_url, cap);
}
