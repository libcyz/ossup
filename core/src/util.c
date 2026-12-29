/* SPDX-License-Identifier: Apache-2.0 */
#include "internal/client.h"
#include "internal/pal.h"
#include "ossup.h"

#include <ctype.h>
#include <stdio.h>
#include <string.h>

static const char B64_ENC[] =
	"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/* Reverse lookup: 0..63 valid, -2 '=' padding, -1 invalid. */
static int b64_val(unsigned char c)
{
	if (c >= 'A' && c <= 'Z')
		return c - 'A';
	if (c >= 'a' && c <= 'z')
		return c - 'a' + 26;
	if (c >= '0' && c <= '9')
		return c - '0' + 52;
	if (c == '+')
		return 62;
	if (c == '/')
		return 63;
	if (c == '=')
		return -2;
	return -1;
}

const char *ossup_strerror(int err)
{
	int code = err < 0 ? -err : err;

	switch (code) {
	case OSSUP_OK:     return "ok";
	case OSSUP_EINVAL: return "invalid argument";
	case OSSUP_ENOMEM: return "out of memory";
	case OSSUP_EIO:    return "i/o error";
	case OSSUP_ENET:   return "network error";
	case OSSUP_EAUTH:  return "authentication failed";
	case OSSUP_ENOENT: return "not found";
	case OSSUP_EPARSE: return "parse error";
	case OSSUP_ERANGE: return "range error";
	case OSSUP_ENOSPC: return "buffer too small";
	default:           return "unknown error";
	}
}

/*
 * Standard RFC 4648 Base64 encoder writing directly into caller storage.
 * Packs every 3 input bytes (24 bits) into four 6-bit alphabet indices.
 */
int ossup_b64_encode(const uint8_t *src, size_t src_len,
		     char *dst, size_t dst_cap, size_t *out_len)
{
	size_t need, i = 0, o = 0;

	if ((!src && src_len) || !dst)
		return -OSSUP_EINVAL;

	if (src_len > (SIZE_MAX - 2) / 4 * 3)
		return -OSSUP_ENOSPC;
	need = ((src_len + 2) / 3) * 4;
	if (need + 1 > dst_cap)
		return -OSSUP_ENOSPC;

	while (i + 3 <= src_len) {
		uint32_t v = ((uint32_t)src[i] << 16) |
			     ((uint32_t)src[i + 1] << 8) |
			     (uint32_t)src[i + 2];
		dst[o++] = B64_ENC[(v >> 18) & 0x3f];
		dst[o++] = B64_ENC[(v >> 12) & 0x3f];
		dst[o++] = B64_ENC[(v >> 6) & 0x3f];
		dst[o++] = B64_ENC[v & 0x3f];
		i += 3;
	}

	if (i < src_len) {
		uint32_t v = (uint32_t)src[i] << 16;
		if (i + 1 < src_len)
			v |= (uint32_t)src[i + 1] << 8;

		dst[o++] = B64_ENC[(v >> 18) & 0x3f];
		dst[o++] = B64_ENC[(v >> 12) & 0x3f];
		dst[o++] = (i + 1 < src_len) ? B64_ENC[(v >> 6) & 0x3f] : '=';
		dst[o++] = '=';
	}

	dst[o] = '\0';
	if (out_len)
		*out_len = o;
	return OSSUP_OK;
}

/*
 * Standard RFC 4648 Base64 decoder with strict character validation.
 * Appends a NUL terminator when dst_cap leaves room so text secrets can be
 * consumed directly as C strings.
 */
int ossup_b64_decode(const char *src, size_t src_len,
		     uint8_t *dst, size_t dst_cap, size_t *out_len)
{
	size_t i = 0, o = 0;

	if ((!src && src_len) || !dst)
		return -OSSUP_EINVAL;

	while (src_len && isspace((unsigned char)src[src_len - 1]))
		src_len--;
	while (src_len && isspace((unsigned char)*src)) {
		src++;
		src_len--;
	}

	if (src_len == 0) {
		if (dst_cap)
			dst[0] = '\0';
		if (out_len)
			*out_len = 0;
		return OSSUP_OK;
	}

	if (src_len % 4 != 0)
		return -OSSUP_EPARSE;

	while (i < src_len) {
		int a = b64_val((unsigned char)src[i]);
		int b = b64_val((unsigned char)src[i + 1]);
		int c = b64_val((unsigned char)src[i + 2]);
		int d = b64_val((unsigned char)src[i + 3]);
		uint32_t v;

		if (a < 0 || b < 0 || c == -1 || d == -1)
			return -OSSUP_EPARSE;
		/* Padding '=' may only appear in the final 4-char quantum. */
		if ((c == -2 || d == -2) && i + 4 != src_len)
			return -OSSUP_EPARSE;
		if (c == -2 && d != -2)
			return -OSSUP_EPARSE;

		v = ((uint32_t)a << 18) | ((uint32_t)b << 12) |
		    ((uint32_t)(c == -2 ? 0 : c) << 6) |
		    (uint32_t)(d == -2 ? 0 : d);

		if (o >= dst_cap)
			return -OSSUP_ENOSPC;
		dst[o++] = (uint8_t)((v >> 16) & 0xff);

		if (c != -2) {
			if (o >= dst_cap)
				return -OSSUP_ENOSPC;
			dst[o++] = (uint8_t)((v >> 8) & 0xff);
		}
		if (d != -2) {
			if (o >= dst_cap)
				return -OSSUP_ENOSPC;
			dst[o++] = (uint8_t)(v & 0xff);
		}
		i += 4;
	}

	if (o < dst_cap)
		dst[o] = '\0';
	if (out_len)
		*out_len = o;
	return OSSUP_OK;
}

bool ossup_eq_ci_n(const char *a, const char *b, size_t n)
{
	size_t i;

	for (i = 0; i < n; i++) {
		if (tolower((unsigned char)a[i]) != tolower((unsigned char)b[i]))
			return false;
	}
	return true;
}

int ossup_hex_random(char *out, size_t nbytes)
{
	uint8_t rnd[32];
	size_t i;
	int ret;

	if (!out || nbytes == 0 || nbytes > sizeof(rnd))
		return -OSSUP_EINVAL;
	ret = ossup_pal_random_bytes(rnd, nbytes);
	if (ret < 0)
		return ret;
	for (i = 0; i < nbytes; i++)
		snprintf(out + i * 2, 3, "%02x", rnd[i]);
	out[nbytes * 2] = '\0';
	return OSSUP_OK;
}

const char *ossup_http_find_header(const char *head, const char *name,
				   char *out, size_t cap)
{
	size_t nlen;
	const char *line;

	if (!head || !name || !out || cap == 0)
		return NULL;
	nlen = strlen(name);
	line = strchr(head, '\n');

	while (line) {
		const char *eol, *colon, *v, *vend;
		size_t klen, vlen;

		line++;
		if (*line == '\r' || *line == '\n' || *line == '\0')
			break;
		eol = strchr(line, '\n');
		vend = eol ? eol : line + strlen(line);
		if (vend > line && vend[-1] == '\r')
			vend--;

		colon = memchr(line, ':', (size_t)(vend - line));
		if (colon) {
			klen = (size_t)(colon - line);
			while (klen > 0 &&
			       (line[klen - 1] == ' ' || line[klen - 1] == '\t'))
				klen--;
			if (klen == nlen && ossup_eq_ci_n(line, name, nlen)) {
				v = colon + 1;
				while (v < vend && (*v == ' ' || *v == '\t'))
					v++;
				while (vend > v &&
				       (vend[-1] == ' ' || vend[-1] == '\t'))
					vend--;
				vlen = (size_t)(vend - v);
				if (vlen >= cap)
					vlen = cap - 1;
				memcpy(out, v, vlen);
				out[vlen] = '\0';
				return out;
			}
		}
		line = eol;
	}
	return NULL;
}

/* Strip whitespace, http(s):// scheme, and trailing slashes from endpoint. */
void ossup_normalize_endpoint(const char *raw, char *out, size_t cap)
{
	size_t len, i;

	if (!out || !cap)
		return;
	if (!raw) {
		out[0] = '\0';
		return;
	}

	while (*raw && isspace((unsigned char)*raw))
		raw++;
	len = strlen(raw);
	while (len && isspace((unsigned char)raw[len - 1]))
		len--;

	if (len >= 8 && ossup_eq_ci_n(raw, "https://", 8)) {
		raw += 8;
		len -= 8;
	} else if (len >= 7 && ossup_eq_ci_n(raw, "http://", 7)) {
		raw += 7;
		len -= 7;
	}

	while (len && raw[len - 1] == '/')
		len--;

	if (len >= cap)
		len = cap - 1;
	for (i = 0; i < len; i++)
		out[i] = (char)tolower((unsigned char)raw[i]);
	out[len] = '\0';
}

/*
 * Derive OSS v4 signing region from a standard endpoint without regex:
 *   "oss-cn-hangzhou[-internal].aliyuncs.com" -> "cn-hangzhou"
 * Rejects accelerate and custom domains (-OSSUP_ENOENT) so caller falls back.
 */
int ossup_region_from_endpoint(const char *endpoint, char *out, size_t cap)
{
	static const char prefix[] = "oss-";
	static const char suffix[] = ".aliyuncs.com";
	static const char internal[] = "-internal";
	char host[256];
	size_t len, rlen, i;
	const char *r;

	if (!out || cap < 2)
		return -OSSUP_EINVAL;
	out[0] = '\0';
	if (!endpoint)
		return -OSSUP_ENOENT;

	ossup_normalize_endpoint(endpoint, host, sizeof(host));
	len = strlen(host);

	if (len <= sizeof(prefix) - 1 + sizeof(suffix) - 1)
		return -OSSUP_ENOENT;
	if (memcmp(host, prefix, sizeof(prefix) - 1) != 0)
		return -OSSUP_ENOENT;
	if (memcmp(host + len - (sizeof(suffix) - 1), suffix,
		   sizeof(suffix) - 1) != 0)
		return -OSSUP_ENOENT;

	r = host + (sizeof(prefix) - 1);
	rlen = len - (sizeof(prefix) - 1) - (sizeof(suffix) - 1);

	if (rlen > sizeof(internal) - 1 &&
	    memcmp(r + rlen - (sizeof(internal) - 1), internal,
		   sizeof(internal) - 1) == 0)
		rlen -= sizeof(internal) - 1;

	/* Standard OSS regions start with a 2-letter area code ("cn-", "us-"). */
	if (rlen < 4 || !islower((unsigned char)r[0]) ||
	    !islower((unsigned char)r[1]) || r[2] != '-')
		return -OSSUP_ENOENT;

	for (i = 0; i < rlen; i++) {
		unsigned char ch = (unsigned char)r[i];
		if (!islower(ch) && !isdigit(ch) && ch != '-')
			return -OSSUP_ENOENT;
	}

	if (rlen + 1 > cap)
		return -OSSUP_ENOSPC;
	memcpy(out, r, rlen);
	out[rlen] = '\0';
	return OSSUP_OK;
}
