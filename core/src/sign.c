/* SPDX-License-Identifier: Apache-2.0 */
#define _POSIX_C_SOURCE 200809L

#include "internal/buf.h"
#include "internal/client.h"
#include "ossup.h"

#include <openssl/hmac.h>
#include <openssl/sha.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MAX_QUERY_PARAMS 16

static const char HEX[] = "0123456789abcdef";

static void to_hex_lower(const uint8_t *src, size_t n, char *dst)
{
	size_t i;

	for (i = 0; i < n; i++) {
		dst[i * 2]     = HEX[src[i] >> 4];
		dst[i * 2 + 1] = HEX[src[i] & 0x0f];
	}
	dst[n * 2] = '\0';
}

static bool utc_tm(time_t t, struct tm *out)
{
#ifdef _WIN32
	return gmtime_s(out, &t) == 0;
#else
	return gmtime_r(&t, out) != NULL;
#endif
}

static bool is_unreserved(unsigned char c)
{
	return (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') ||
	       (c >= '0' && c <= '9') || c == '-' || c == '.' ||
	       c == '_' || c == '~';
}

/* RFC 3986 percent-encoding using uppercase hex; optionally keeps '/' raw. */
int ossup_uri_escape(struct ossup_buf *out, const char *s, bool encode_slash)
{
	static const char UHEX[] = "0123456789ABCDEF";
	const unsigned char *p = (const unsigned char *)s;
	int ret;

	if (!out || !s)
		return -OSSUP_EINVAL;

	for (; *p; p++) {
		if (is_unreserved(*p) || (*p == '/' && !encode_slash)) {
			ret = ossup_buf_append(out, p, 1);
		} else {
			char esc[3] = { '%', UHEX[*p >> 4], UHEX[*p & 0x0f] };
			ret = ossup_buf_append(out, esc, 3);
		}
		if (ret < 0)
			return ret;
	}
	return OSSUP_OK;
}

struct enc_pair {
	struct ossup_buf k;
	struct ossup_buf v;
};

static int cmp_pair(const void *a, const void *b)
{
	const struct enc_pair *pa = a;
	const struct enc_pair *pb = b;
	const char *ka = pa->k.data ? pa->k.data : "";
	const char *kb = pb->k.data ? pb->k.data : "";

	return strcmp(ka, kb);
}

/*
 * Encode and sort query parameters lexicographically by key per OSS v4 rules.
 * Valueless keys omit '='; caller owns and reuses `out`.
 */
int ossup_build_canonical_query(struct ossup_buf *out,
				const struct ossup_query_kv *qv, size_t qlen)
{
	struct enc_pair pairs[MAX_QUERY_PARAMS];
	size_t i, n = 0;
	int ret = OSSUP_OK;

	ossup_buf_reset(out);
	if (!qv || !qlen)
		return OSSUP_OK;
	if (qlen > MAX_QUERY_PARAMS)
		return -OSSUP_EINVAL;

	memset(pairs, 0, sizeof(pairs));
	for (i = 0; i < qlen; i++) {
		if (!qv[i].key || !qv[i].key[0])
			continue;
		ret = ossup_uri_escape(&pairs[n].k, qv[i].key, true);
		if (ret < 0)
			goto out_free;
		if (qv[i].val && qv[i].val[0]) {
			ret = ossup_uri_escape(&pairs[n].v, qv[i].val, true);
			if (ret < 0)
				goto out_free;
		}
		n++;
	}

	qsort(pairs, n, sizeof(pairs[0]), cmp_pair);

	for (i = 0; i < n; i++) {
		if (i > 0) {
			ret = ossup_buf_append(out, "&", 1);
			if (ret < 0)
				goto out_free;
		}
		ret = ossup_buf_append(out, pairs[i].k.data, pairs[i].k.len);
		if (ret < 0)
			goto out_free;
		if (pairs[i].v.len > 0) {
			ret = ossup_buf_append(out, "=", 1);
			if (ret == OSSUP_OK)
				ret = ossup_buf_append(out, pairs[i].v.data,
						       pairs[i].v.len);
			if (ret < 0)
				goto out_free;
		}
	}

out_free:
	for (i = 0; i < n; i++) {
		ossup_buf_free(&pairs[i].k);
		ossup_buf_free(&pairs[i].v);
	}
	return ret;
}

static int hmac_sha256(const void *key, size_t key_len,
		       const void *msg, size_t msg_len, uint8_t out[32])
{
	unsigned int out_len = 0;

	if (!HMAC(EVP_sha256(), key, (int)key_len,
		  (const unsigned char *)msg, msg_len, out, &out_len) ||
	    out_len != 32)
		return -OSSUP_EAUTH;
	return OSSUP_OK;
}

static int derive_v4_sig(const char *sk, const char *date8, const char *region,
			 const char *datetime, const char *scope,
			 const char *canon_req, size_t canon_len,
			 char out_sig[65])
{
	uint8_t req_hash[32], k_date[32], k_region[32], k_svc[32], k_sign[32];
	uint8_t sig[32];
	char req_hex[65], init_key[160], sts[256];
	int n, ret;

	SHA256((const unsigned char *)canon_req, canon_len, req_hash);
	to_hex_lower(req_hash, sizeof(req_hash), req_hex);

	n = snprintf(sts, sizeof(sts), "OSS4-HMAC-SHA256\n%s\n%s\n%s",
		     datetime, scope, req_hex);
	if (n < 0 || (size_t)n >= sizeof(sts))
		return -OSSUP_ENOSPC;

	n = snprintf(init_key, sizeof(init_key), "aliyun_v4%s", sk);
	if (n < 0 || (size_t)n >= sizeof(init_key))
		return -OSSUP_ENOSPC;

	/* 4-step key chain: date -> region -> "oss" -> "aliyun_v4_request" */
	ret = hmac_sha256(init_key, (size_t)n, date8, 8, k_date);
	if (ret < 0)
		return ret;
	ret = hmac_sha256(k_date, 32, region, strlen(region), k_region);
	if (ret < 0)
		return ret;
	ret = hmac_sha256(k_region, 32, "oss", 3, k_svc);
	if (ret < 0)
		return ret;
	ret = hmac_sha256(k_svc, 32, "aliyun_v4_request", 17, k_sign);
	if (ret < 0)
		return ret;
	ret = hmac_sha256(k_sign, 32, sts, strlen(sts), sig);
	if (ret < 0)
		return ret;

	to_hex_lower(sig, sizeof(sig), out_sig);
	return OSSUP_OK;
}

static int append_canonical_uri(struct ossup_buf *out,
				const char *bucket, const char *key)
{
	int ret = ossup_buf_append(out, "/", 1);

	if (ret < 0)
		return ret;
	if (bucket && bucket[0]) {
		ret = ossup_uri_escape(out, bucket, false);
		if (ret == OSSUP_OK)
			ret = ossup_buf_append(out, "/", 1);
		if (ret < 0)
			return ret;
	}
	if (key && key[0])
		ret = ossup_uri_escape(out, key, false);
	return ret;
}

/*
 * Compute OSS4-HMAC-SHA256 Authorization and x-oss-date headers.
 * Only default-signed x-oss-* headers are signed, keeping AdditionalHeaders empty.
 */
int ossup_sign_v4_header(const char *ak, const char *sk, const char *region,
			 const char *method, const char *bucket,
			 const char *key, const char *canonical_query,
			 time_t now_utc, char *out_oss_date, size_t date_cap,
			 char *out_auth, size_t auth_cap)
{
	struct ossup_buf canon = OSSUP_BUF_INIT;
	struct tm tm_utc;
	char datetime[20], date8[9], scope[128], sig[65];
	int n, ret;

	if (!ak || !sk || !region || !method || !out_oss_date || !out_auth)
		return -OSSUP_EINVAL;
	if (!utc_tm(now_utc, &tm_utc))
		return -OSSUP_EINVAL;

	strftime(datetime, sizeof(datetime), "%Y%m%dT%H%M%SZ", &tm_utc);
	memcpy(date8, datetime, 8);
	date8[8] = '\0';

	n = snprintf(scope, sizeof(scope), "%s/%s/oss/aliyun_v4_request",
		     date8, region);
	if (n < 0 || (size_t)n >= sizeof(scope))
		return -OSSUP_ENOSPC;

	/*
	 * OSS v4 canonical request separates canonical headers from empty
	 * AdditionalHeaders with a blank line (trailing '\n' + '\n' + '\n').
	 */
	ret = ossup_buf_appendf(&canon, "%s\n", method);
	if (ret == OSSUP_OK)
		ret = append_canonical_uri(&canon, bucket, key);
	if (ret == OSSUP_OK)
		ret = ossup_buf_appendf(&canon,
					"\n%s\n"
					"x-oss-content-sha256:UNSIGNED-PAYLOAD\n"
					"x-oss-date:%s\n\n\nUNSIGNED-PAYLOAD",
					canonical_query ? canonical_query : "",
					datetime);
	if (ret < 0)
		goto out;

	ret = derive_v4_sig(sk, date8, region, datetime, scope,
			    canon.data, canon.len, sig);
	if (ret < 0)
		goto out;

	n = snprintf(out_oss_date, date_cap, "%s", datetime);
	if (n < 0 || (size_t)n >= date_cap) {
		ret = -OSSUP_ENOSPC;
		goto out;
	}

	n = snprintf(out_auth, auth_cap,
		     "OSS4-HMAC-SHA256 Credential=%s/%s,Signature=%s",
		     ak, scope, sig);
	if (n < 0 || (size_t)n >= auth_cap)
		ret = -OSSUP_ENOSPC;

out:
	ossup_buf_free(&canon);
	return ret;
}

/* Generate an OSS v4 presigned HTTPS URL (expires_sec clamped to 1..604800). */
int ossup_sign_v4_query(const char *ak, const char *sk, const char *region,
			const char *endpoint, const char *method,
			const char *bucket, const char *key,
			time_t now_utc, uint32_t expires_sec,
			char *out_url, size_t url_cap)
{
	struct ossup_buf canon = OSSUP_BUF_INIT;
	struct ossup_buf query = OSSUP_BUF_INIT;
	struct ossup_buf path = OSSUP_BUF_INIT;
	struct tm tm_utc;
	char datetime[20], date8[9], scope[128], cred[260], exp_s[16], sig[65];
	struct ossup_query_kv qv[4];
	int n, ret;

	if (!ak || !sk || !region || !endpoint || !bucket || !bucket[0] ||
	    !key || !key[0] || !out_url)
		return -OSSUP_EINVAL;
	if (expires_sec == 0 || expires_sec > 604800)
		return -OSSUP_EINVAL;
	if (!utc_tm(now_utc, &tm_utc))
		return -OSSUP_EINVAL;

	strftime(datetime, sizeof(datetime), "%Y%m%dT%H%M%SZ", &tm_utc);
	memcpy(date8, datetime, 8);
	date8[8] = '\0';

	n = snprintf(scope, sizeof(scope), "%s/%s/oss/aliyun_v4_request",
		     date8, region);
	if (n < 0 || (size_t)n >= sizeof(scope))
		return -OSSUP_ENOSPC;
	n = snprintf(cred, sizeof(cred), "%s/%s", ak, scope);
	if (n < 0 || (size_t)n >= sizeof(cred))
		return -OSSUP_ENOSPC;
	snprintf(exp_s, sizeof(exp_s), "%u", expires_sec);

	qv[0] = (struct ossup_query_kv){ "x-oss-credential", cred };
	qv[1] = (struct ossup_query_kv){ "x-oss-date", datetime };
	qv[2] = (struct ossup_query_kv){ "x-oss-expires", exp_s };
	qv[3] = (struct ossup_query_kv){ "x-oss-signature-version",
					 "OSS4-HMAC-SHA256" };

	ret = ossup_build_canonical_query(&query, qv, 4);
	if (ret < 0)
		goto out;

	ret = ossup_buf_appendf(&canon, "%s\n", method ? method : "GET");
	if (ret == OSSUP_OK)
		ret = append_canonical_uri(&canon, bucket, key);
	if (ret == OSSUP_OK)
		ret = ossup_buf_appendf(&canon, "\n%s\n\n\nUNSIGNED-PAYLOAD",
					query.data);
	if (ret < 0)
		goto out;

	ret = derive_v4_sig(sk, date8, region, datetime, scope,
			    canon.data, canon.len, sig);
	if (ret < 0)
		goto out;

	ret = ossup_uri_escape(&path, key, false);
	if (ret < 0)
		goto out;

	n = snprintf(out_url, url_cap, "https://%s.%s/%s?%s&x-oss-signature=%s",
		     bucket, endpoint, path.data ? path.data : "",
		     query.data, sig);
	if (n < 0 || (size_t)n >= url_cap)
		ret = -OSSUP_ENOSPC;

out:
	ossup_buf_free(&path);
	ossup_buf_free(&query);
	ossup_buf_free(&canon);
	return ret;
}

/* Fallback OSS v1 (HMAC-SHA1) signer for custom / accelerate endpoints. */
int ossup_sign_v1_header(const char *ak, const char *sk, const char *method,
			 const char *bucket, const char *key, time_t now_utc,
			 char *out_http_date, size_t date_cap,
			 char *out_auth, size_t auth_cap)
{
	static const char *const WDAY[] = {
		"Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"
	};
	static const char *const MON[] = {
		"Jan", "Feb", "Mar", "Apr", "May", "Jun",
		"Jul", "Aug", "Sep", "Oct", "Nov", "Dec"
	};
	struct ossup_buf sts = OSSUP_BUF_INIT;
	struct tm tm_utc;
	uint8_t digest[20];
	unsigned int dlen = 0;
	char b64[36], date_buf[40];
	int n, ret;

	if (!ak || !sk || !method || !out_http_date || !out_auth)
		return -OSSUP_EINVAL;
	if (!utc_tm(now_utc, &tm_utc))
		return -OSSUP_EINVAL;

	snprintf(date_buf, sizeof(date_buf), "%s, %02d %s %04d %02d:%02d:%02d GMT",
		 WDAY[tm_utc.tm_wday], tm_utc.tm_mday, MON[tm_utc.tm_mon],
		 tm_utc.tm_year + 1900, tm_utc.tm_hour, tm_utc.tm_min,
		 tm_utc.tm_sec);

	ret = ossup_buf_appendf(&sts, "%s\n\n\n%s\n/", method, date_buf);
	if (ret == OSSUP_OK && bucket && bucket[0])
		ret = ossup_buf_appendf(&sts, "%s/", bucket);
	if (ret == OSSUP_OK && key && key[0])
		ret = ossup_buf_append_str(&sts, key);
	if (ret < 0)
		goto out;

	if (!HMAC(EVP_sha1(), sk, (int)strlen(sk),
		  (const unsigned char *)sts.data, sts.len, digest, &dlen) ||
	    dlen != 20) {
		ret = -OSSUP_EAUTH;
		goto out;
	}

	ret = ossup_b64_encode(digest, 20, b64, sizeof(b64), NULL);
	if (ret < 0)
		goto out;

	n = snprintf(out_http_date, date_cap, "%s", date_buf);
	if (n < 0 || (size_t)n >= date_cap) {
		ret = -OSSUP_ENOSPC;
		goto out;
	}
	n = snprintf(out_auth, auth_cap, "OSS %s:%s", ak, b64);
	if (n < 0 || (size_t)n >= auth_cap)
		ret = -OSSUP_ENOSPC;

out:
	ossup_buf_free(&sts);
	return ret;
}
