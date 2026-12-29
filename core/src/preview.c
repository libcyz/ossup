/* SPDX-License-Identifier: Apache-2.0 */
#include "internal/buf.h"
#include "internal/client.h"
#include "internal/pal.h"
#include "ossup.h"

#include <ctype.h>
#include <stdlib.h>
#include <string.h>

#define BINARY_SNIFF_LIMIT 4096U

struct ext_kind {
	const char *ext;
	enum ossup_preview_kind kind;
};

static const struct ext_kind EXT_TABLE[] = {
	{ "csv", OSSUP_PREVIEW_CSV },
	{ "tsv", OSSUP_PREVIEW_CSV },
	{ "md", OSSUP_PREVIEW_MARKDOWN },
	{ "mdx", OSSUP_PREVIEW_MARKDOWN },
	{ "markdown", OSSUP_PREVIEW_MARKDOWN },
	{ "txt", OSSUP_PREVIEW_TEXT },
	{ "log", OSSUP_PREVIEW_TEXT },
	{ "srt", OSSUP_PREVIEW_TEXT },
	{ "vtt", OSSUP_PREVIEW_TEXT },
	{ "ini", OSSUP_PREVIEW_TEXT },
	{ "cfg", OSSUP_PREVIEW_TEXT },
	{ "conf", OSSUP_PREVIEW_TEXT },
	{ "c", OSSUP_PREVIEW_CODE },
	{ "h", OSSUP_PREVIEW_CODE },
	{ "cc", OSSUP_PREVIEW_CODE },
	{ "cpp", OSSUP_PREVIEW_CODE },
	{ "cxx", OSSUP_PREVIEW_CODE },
	{ "hpp", OSSUP_PREVIEW_CODE },
	{ "rs", OSSUP_PREVIEW_CODE },
	{ "py", OSSUP_PREVIEW_CODE },
	{ "go", OSSUP_PREVIEW_CODE },
	{ "js", OSSUP_PREVIEW_CODE },
	{ "mjs", OSSUP_PREVIEW_CODE },
	{ "ts", OSSUP_PREVIEW_CODE },
	{ "jsx", OSSUP_PREVIEW_CODE },
	{ "tsx", OSSUP_PREVIEW_CODE },
	{ "json", OSSUP_PREVIEW_CODE },
	{ "jsonl", OSSUP_PREVIEW_CODE },
	{ "yaml", OSSUP_PREVIEW_CODE },
	{ "yml", OSSUP_PREVIEW_CODE },
	{ "toml", OSSUP_PREVIEW_CODE },
	{ "xml", OSSUP_PREVIEW_CODE },
	{ "html", OSSUP_PREVIEW_CODE },
	{ "htm", OSSUP_PREVIEW_CODE },
	{ "css", OSSUP_PREVIEW_CODE },
	{ "sql", OSSUP_PREVIEW_CODE },
	{ "sh", OSSUP_PREVIEW_CODE },
	{ "bash", OSSUP_PREVIEW_CODE },
	{ "zsh", OSSUP_PREVIEW_CODE },
	{ "java", OSSUP_PREVIEW_CODE },
	{ "kt", OSSUP_PREVIEW_CODE },
	{ "swift", OSSUP_PREVIEW_CODE },
	{ "lua", OSSUP_PREVIEW_CODE },
	{ "cmake", OSSUP_PREVIEW_CODE },
	{ "png", OSSUP_PREVIEW_IMAGE },
	{ "jpg", OSSUP_PREVIEW_IMAGE },
	{ "jpeg", OSSUP_PREVIEW_IMAGE },
	{ "webp", OSSUP_PREVIEW_IMAGE },
	{ "gif", OSSUP_PREVIEW_IMAGE },
	{ "bmp", OSSUP_PREVIEW_IMAGE },
	{ "ico", OSSUP_PREVIEW_IMAGE },
	{ "svg", OSSUP_PREVIEW_IMAGE },
	{ "zip", OSSUP_PREVIEW_ZIP },
	{ "jar", OSSUP_PREVIEW_ZIP },
	{ "apk", OSSUP_PREVIEW_ZIP },
	{ "whl", OSSUP_PREVIEW_ZIP },
	{ "mp4", OSSUP_PREVIEW_VIDEO },
	{ "mov", OSSUP_PREVIEW_VIDEO },
	{ "mkv", OSSUP_PREVIEW_VIDEO },
	{ "webm", OSSUP_PREVIEW_VIDEO },
	{ "avi", OSSUP_PREVIEW_VIDEO },
	{ "flv", OSSUP_PREVIEW_VIDEO },
	{ "m4v", OSSUP_PREVIEW_VIDEO },
	{ "mp3", OSSUP_PREVIEW_AUDIO },
	{ "wav", OSSUP_PREVIEW_AUDIO },
	{ "flac", OSSUP_PREVIEW_AUDIO },
	{ "aac", OSSUP_PREVIEW_AUDIO },
	{ "m4a", OSSUP_PREVIEW_AUDIO },
	{ "ogg", OSSUP_PREVIEW_AUDIO },
	{ "opus", OSSUP_PREVIEW_AUDIO },
};

static bool streq_ci(const char *a, const char *b)
{
	while (*a && *b) {
		if (tolower((unsigned char)*a) != tolower((unsigned char)*b))
			return false;
		a++;
		b++;
	}
	return *a == '\0' && *b == '\0';
}

enum ossup_preview_kind ossup_classify_name(const char *name)
{
	const char *base, *dot;
	size_t i;

	if (!name || !name[0])
		return OSSUP_PREVIEW_BINARY;

	base = strrchr(name, '/');
	base = base ? base + 1 : name;

	if (streq_ci(base, "cmakelists.txt") || streq_ci(base, "makefile") ||
	    streq_ci(base, "dockerfile") || streq_ci(base, ".gitignore"))
		return OSSUP_PREVIEW_CODE;
	if (streq_ci(base, "license") || streq_ci(base, "readme"))
		return OSSUP_PREVIEW_TEXT;

	dot = strrchr(base, '.');
	if (!dot || !dot[1])
		return OSSUP_PREVIEW_BINARY;
	dot++;

	for (i = 0; i < sizeof(EXT_TABLE) / sizeof(EXT_TABLE[0]); i++) {
		if (streq_ci(dot, EXT_TABLE[i].ext))
			return EXT_TABLE[i].kind;
	}
	return OSSUP_PREVIEW_BINARY;
}

/*
 * Return the largest prefix length <= len that ends on a complete UTF-8
 * codepoint boundary, avoiding split multi-byte characters on Range cuts.
 */
size_t ossup_utf8_safe_len(const uint8_t *buf, size_t len)
{
	size_t pos, expected;
	uint8_t lead;

	if (!buf || len == 0)
		return 0;

	/* Walk back over at most 3 trailing continuation bytes (10xxxxxx). */
	pos = len - 1;
	while (pos > 0 && len - pos < 4 && (buf[pos] & 0xC0U) == 0x80U)
		pos--;

	lead = buf[pos];
	if ((lead & 0x80U) == 0x00U)
		expected = 1;
	else if ((lead & 0xE0U) == 0xC0U)
		expected = 2;
	else if ((lead & 0xF0U) == 0xE0U)
		expected = 3;
	else if ((lead & 0xF8U) == 0xF0U)
		expected = 4;
	else
		return len;

	return (len - pos < expected) ? pos : len;
}

/* Strict RFC 3629 UTF-8 validator (rejects overlongs, surrogates, >U+10FFFF). */
bool ossup_is_valid_utf8(const uint8_t *buf, size_t len)
{
	size_t i = 0;

	if (!buf && len > 0)
		return false;

	while (i < len) {
		uint8_t b = buf[i];
		if (b <= 0x7FU) {
			i++;
		} else if (b >= 0xC2U && b <= 0xDFU) {
			if (i + 1 >= len || (buf[i + 1] & 0xC0U) != 0x80U)
				return false;
			i += 2;
		} else if (b >= 0xE0U && b <= 0xEFU) {
			uint8_t b1;
			if (i + 2 >= len)
				return false;
			b1 = buf[i + 1];
			if ((b1 & 0xC0U) != 0x80U || (buf[i + 2] & 0xC0U) != 0x80U)
				return false;
			if ((b == 0xE0U && b1 < 0xA0U) || (b == 0xEDU && b1 >= 0xA0U))
				return false;
			i += 3;
		} else if (b >= 0xF0U && b <= 0xF4U) {
			uint8_t b1;
			if (i + 3 >= len)
				return false;
			b1 = buf[i + 1];
			if ((b1 & 0xC0U) != 0x80U ||
			    (buf[i + 2] & 0xC0U) != 0x80U ||
			    (buf[i + 3] & 0xC0U) != 0x80U)
				return false;
			if ((b == 0xF0U && b1 < 0x90U) || (b == 0xF4U && b1 >= 0x90U))
				return false;
			i += 4;
		} else {
			return false;
		}
	}
	return true;
}

static size_t gbk_safe_len(const uint8_t *buf, size_t len)
{
	size_t i = 0;

	while (i < len) {
		if (buf[i] < 0x80U) {
			i++;
		} else if (i + 1 < len) {
			i += 2;
		} else {
			return i; /* Trailing unpaired GBK lead byte */
		}
	}
	return len;
}

/*
 * Normalize raw text bytes to UTF-8: strips UTF-8 BOM, keeps valid UTF-8
 * untouched, and automatically transcodes GB18030/GBK (common on Windows).
 */
int ossup_text_to_utf8(const uint8_t *src, size_t len, bool truncated,
		       struct ossup_bytes *out)
{
	struct ossup_buf conv = OSSUP_BUF_INIT;
	size_t start = 0, clean_len;
	uint8_t *copy;
	int ret;

	if (!out || (!src && len))
		return -OSSUP_EINVAL;
	memset(out, 0, sizeof(*out));

	if (len >= 3 && src[0] == 0xEFU && src[1] == 0xBBU && src[2] == 0xBFU)
		start = 3;
	src += start;
	len -= start;

	clean_len = truncated ? ossup_utf8_safe_len(src, len) : len;
	if (ossup_is_valid_utf8(src, clean_len)) {
		copy = malloc(clean_len + 1);
		if (!copy)
			return -OSSUP_ENOMEM;
		if (clean_len > 0)
			memcpy(copy, src, clean_len);
		copy[clean_len] = '\0';
		out->data = copy;
		out->len = clean_len;
		out->total_size = start + clean_len;
		out->truncated = truncated;
		return OSSUP_OK;
	}

	clean_len = truncated ? gbk_safe_len(src, len) : len;
	ret = ossup_pal_gb18030_to_utf8(src, clean_len, &conv);
	if (ret < 0) {
		ossup_buf_free(&conv);
		return ret;
	}

	if (!conv.data) {
		out->data = calloc(1, 1);
		if (!out->data)
			return -OSSUP_ENOMEM;
	} else {
		out->data = (uint8_t *)conv.data;
		out->len = conv.len;
	}
	out->total_size = start + clean_len; /* Consumed source byte count */
	out->truncated = truncated;
	return OSSUP_OK;
}

bool ossup_is_binary(const uint8_t *buf, size_t len)
{
	size_t n, i, ctrl = 0;

	if (!buf || len == 0)
		return false;

	n = len < BINARY_SNIFF_LIMIT ? len : BINARY_SNIFF_LIMIT;
	for (i = 0; i < n; i++) {
		uint8_t c = buf[i];
		if (c == 0)
			return true;
		if (c < 0x20U && c != '\t' && c != '\n' && c != '\r' &&
		    c != '\f' && c != '\b' && c != 0x1BU)
			ctrl++;
	}
	return ctrl * 10 > n;
}

static uint16_t rd_be16(const uint8_t *p)
{
	return (uint16_t)(((uint16_t)p[0] << 8) | p[1]);
}

static uint32_t rd_be32(const uint8_t *p)
{
	return ((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) |
	       ((uint32_t)p[2] << 8) | (uint32_t)p[3];
}

static uint32_t rd_le24(const uint8_t *p)
{
	return (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16);
}

static bool sniff_jpeg(const uint8_t *buf, size_t len,
		       struct ossup_image_info *out)
{
	size_t pos = 2;

	ossup_strlcpy(out->format, "jpeg", sizeof(out->format));
	while (pos + 4 <= len) {
		uint8_t marker;
		uint16_t seg_len;

		while (pos < len && buf[pos] == 0xFFU)
			pos++;
		if (pos >= len)
			break;
		marker = buf[pos++];
		if (marker == 0xD9U || marker == 0xDAU) /* EOI / SOS */
			break;
		if (marker == 0x01U || (marker >= 0xD0U && marker <= 0xD8U))
			continue;
		if (pos + 2 > len)
			break;
		seg_len = rd_be16(buf + pos);
		if (seg_len < 2 || pos + seg_len > len)
			break;

		/* SOF0..SOF15 (excluding DHT=C4, JPG=C8, DAC=CC) carry H/W. */
		if (marker >= 0xC0U && marker <= 0xCFU &&
		    marker != 0xC4U && marker != 0xC8U && marker != 0xCCU) {
			if (seg_len >= 7) {
				out->height = rd_be16(buf + pos + 3);
				out->width = rd_be16(buf + pos + 5);
			}
			break;
		}
		pos += seg_len;
	}
	return true;
}

static bool sniff_webp(const uint8_t *buf, size_t len,
		       struct ossup_image_info *out)
{
	ossup_strlcpy(out->format, "webp", sizeof(out->format));
	if (len >= 30 && memcmp(buf + 12, "VP8 ", 4) == 0 &&
	    buf[23] == 0x9DU && buf[24] == 0x01U && buf[25] == 0x2AU) {
		out->width = ossup_rd_le16(buf + 26) & 0x3FFFU;
		out->height = ossup_rd_le16(buf + 28) & 0x3FFFU;
	} else if (len >= 25 && memcmp(buf + 12, "VP8L", 4) == 0 &&
		   buf[20] == 0x2FU) {
		uint32_t bits = ossup_rd_le32(buf + 21);
		out->width = (bits & 0x3FFFU) + 1U;
		out->height = ((bits >> 14) & 0x3FFFU) + 1U;
	} else if (len >= 30 && memcmp(buf + 12, "VP8X", 4) == 0) {
		out->width = rd_le24(buf + 24) + 1U;
		out->height = rd_le24(buf + 27) + 1U;
	}
	return true;
}

/*
 * Sniff image format and pixel dimensions directly from header bytes without
 * decoding pixels or allocating heap memory.
 */
bool ossup_sniff_image(const uint8_t *buf, size_t len,
		       struct ossup_image_info *out)
{
	if (!buf || !out || len < 4)
		return false;

	memset(out, 0, sizeof(*out));

	if (len >= 24 && memcmp(buf, "\x89PNG\r\n\x1a\n", 8) == 0 &&
	    memcmp(buf + 12, "IHDR", 4) == 0) {
		ossup_strlcpy(out->format, "png", sizeof(out->format));
		out->width = rd_be32(buf + 16);
		out->height = rd_be32(buf + 20);
		return true;
	}
	if (len >= 10 &&
	    (memcmp(buf, "GIF87a", 6) == 0 || memcmp(buf, "GIF89a", 6) == 0)) {
		ossup_strlcpy(out->format, "gif", sizeof(out->format));
		out->width = ossup_rd_le16(buf + 6);
		out->height = ossup_rd_le16(buf + 8);
		return true;
	}
	if (len >= 16 && memcmp(buf, "RIFF", 4) == 0 &&
	    memcmp(buf + 8, "WEBP", 4) == 0)
		return sniff_webp(buf, len, out);
	if (buf[0] == 0xFFU && buf[1] == 0xD8U)
		return sniff_jpeg(buf, len, out);
	if (len >= 26 && buf[0] == 'B' && buf[1] == 'M') {
		int32_t w = (int32_t)ossup_rd_le32(buf + 18);
		int32_t h = (int32_t)ossup_rd_le32(buf + 22);
		ossup_strlcpy(out->format, "bmp", sizeof(out->format));
		out->width = w > 0 ? (uint32_t)w : 0U;
		out->height = h < 0 ? (uint32_t)(-(int64_t)h) : (uint32_t)h;
		return true;
	}
	return false;
}

void ossup_bytes_free(struct ossup_bytes *b)
{
	if (!b)
		return;
	free(b->data);
	memset(b, 0, sizeof(*b));
}

void ossup_text_chunk_free(struct ossup_text_chunk *chunk)
{
	if (!chunk)
		return;
	free(chunk->data);
	memset(chunk, 0, sizeof(*chunk));
}

int ossup_head_object(struct ossup_client *c, const char *bucket,
		      const char *key, uint64_t *out_size)
{
	struct ossup_http_req req = { 0 };
	struct ossup_http_resp resp;
	int ret;

	if (!c || !bucket || !bucket[0] || !key || !key[0] || !out_size)
		return -OSSUP_EINVAL;

	req.method = "HEAD";
	req.bucket = bucket;
	req.key = key;

	ret = ossup_http_do(c, &req, &resp);
	if (ret < 0)
		return ret;

	*out_size = resp.content_length;
	return OSSUP_OK;
}

/*
 * Fetch up to max_bytes starting at offset using HTTP Range.
 * Allocates a NUL-terminated copy so callers can inspect bytes or text safely.
 */
int ossup_fetch_bytes(struct ossup_client *c, const char *bucket,
		      const char *key, uint64_t offset, size_t max_bytes,
		      struct ossup_bytes *out)
{
	struct ossup_http_req req = { 0 };
	struct ossup_http_resp resp;
	uint8_t *copy;
	int ret;

	if (!c || !bucket || !bucket[0] || !key || !key[0] || !out)
		return -OSSUP_EINVAL;

	memset(out, 0, sizeof(*out));
	req.method = "GET";
	req.bucket = bucket;
	req.key = key;
	if (max_bytes > 0) {
		req.has_range = true;
		req.range_start = offset;
		req.range_end = offset + (uint64_t)max_bytes - 1ULL;
	}

	ret = ossup_http_do(c, &req, &resp);
	if (ret == -OSSUP_ERANGE && offset == 0) {
		uint64_t sz = 1;
		if (ossup_head_object(c, bucket, key, &sz) == OSSUP_OK &&
		    sz == 0) {
			copy = calloc(1, 1);
			if (!copy)
				return -OSSUP_ENOMEM;
			out->data = copy;
			return OSSUP_OK;
		}
	}
	if (ret < 0)
		return ret;

	copy = malloc(resp.body_len + 1);
	if (!copy)
		return -OSSUP_ENOMEM;
	if (resp.body_len > 0)
		memcpy(copy, resp.body, resp.body_len);
	copy[resp.body_len] = '\0';

	out->data = copy;
	out->len = resp.body_len;
	out->total_size = resp.total_size;
	out->truncated = (offset + (uint64_t)resp.body_len) < resp.total_size;
	return OSSUP_OK;
}

/* Fetch a server-side processed object (e.g. OSS image resize or video snapshot). */
int ossup_fetch_processed(struct ossup_client *c, const char *bucket,
			  const char *key, const char *x_oss_process,
			  struct ossup_bytes *out)
{
	struct ossup_query_kv qv = { "x-oss-process", x_oss_process };
	struct ossup_http_req req = { 0 };
	struct ossup_http_resp resp;
	uint8_t *copy;
	int ret;

	if (!c || !bucket || !bucket[0] || !key || !key[0] ||
	    !x_oss_process || !x_oss_process[0] || !out)
		return -OSSUP_EINVAL;

	memset(out, 0, sizeof(*out));
	req.method = "GET";
	req.bucket = bucket;
	req.key = key;
	req.query = &qv;
	req.query_len = 1;

	ret = ossup_http_do(c, &req, &resp);
	if (ret < 0)
		return ret;
	if (resp.body_len == 0 || resp.body_len > 4U * 1024U * 1024U)
		return -OSSUP_EPARSE;

	copy = malloc(resp.body_len + 1);
	if (!copy)
		return -OSSUP_ENOMEM;
	memcpy(copy, resp.body, resp.body_len);
	copy[resp.body_len] = '\0';

	out->data = copy;
	out->len = resp.body_len;
	out->total_size = resp.body_len;
	return OSSUP_OK;
}

/*
 * Fetch a UTF-8 safe text preview slice via HTTP Range, reporting next_offset
 * so callers can paginate large CSV/log/code files without re-downloading.
 */
int ossup_preview_text(struct ossup_client *c, const char *bucket,
		       const char *key, uint64_t offset, size_t max_bytes,
		       struct ossup_text_chunk *out)
{
	struct ossup_bytes raw = { 0 };
	struct ossup_bytes utf8 = { 0 };
	int ret;

	if (!out)
		return -OSSUP_EINVAL;
	memset(out, 0, sizeof(*out));

	if (max_bytes == 0)
		max_bytes = 65536;

	ret = ossup_fetch_bytes(c, bucket, key, offset, max_bytes, &raw);
	if (ret < 0)
		return ret;

	out->offset = offset;
	out->total_size = raw.total_size;
	out->is_binary = ossup_is_binary(raw.data, raw.len);
	if (out->is_binary) {
		ossup_bytes_free(&raw);
		out->eof = true;
		return OSSUP_OK;
	}

	ret = ossup_text_to_utf8(raw.data, raw.len, raw.truncated, &utf8);
	ossup_bytes_free(&raw);
	if (ret < 0)
		return ret;

	out->data = (char *)utf8.data;
	out->len = utf8.len;
	out->next_offset = offset + utf8.total_size;
	out->eof = !utf8.truncated || out->next_offset >= out->total_size;
	return OSSUP_OK;
}
