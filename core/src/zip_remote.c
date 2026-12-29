/* SPDX-License-Identifier: Apache-2.0 */
#include "internal/buf.h"
#include "internal/client.h"
#include "internal/pal.h"
#include "ossup.h"

#include <stdlib.h>
#include <string.h>
#include <zlib.h>

#define ZIP_SIG_LFH       0x04034b50U
#define ZIP_SIG_CD        0x02014b50U
#define ZIP_SIG_EOCD      0x06054b50U
#define ZIP_SIG_Z64_EOCD  0x06064b50U
#define ZIP_SIG_Z64_LOC   0x07064b50U

#define ZIP_EOCD_MIN      22U
#define ZIP_Z64_LOC_LEN   20U
#define ZIP_Z64_EOCD_MIN  56U
#define ZIP_CD_MIN        46U
#define ZIP_LFH_MIN       30U
#define ZIP_TAIL_WINDOW   65578U /* 65535 comment + 22 EOCD + 20 ZIP64 loc */
#define ZIP_MAX_CD_SIZE   (64U * 1024U * 1024U)
#define ZIP_MAX_ENTRIES   500000U

#define ZIP_METHOD_STORE   0U
#define ZIP_METHOD_DEFLATE 8U

struct ossup_zip {
	char bucket[128];
	char *key;
	uint64_t archive_size;
	struct ossup_zip_entry *entries;
	size_t len;
};

struct oss_range_ctx {
	struct ossup_client *client;
	const char *bucket;
	const char *key;
};

static char *dup_bytes(const void *src, size_t len)
{
	char *dst = malloc(len + 1);

	if (!dst)
		return NULL;
	if (len > 0)
		memcpy(dst, src, len);
	dst[len] = '\0';
	return dst;
}

static int oss_range_read(void *ctx, uint64_t offset, size_t len,
			  struct ossup_buf *out)
{
	struct oss_range_ctx *rc = ctx;
	struct ossup_http_req req = { 0 };
	struct ossup_http_resp resp;
	int ret;

	if (len == 0) {
		ossup_buf_reset(out);
		return OSSUP_OK;
	}

	req.method = "GET";
	req.bucket = rc->bucket;
	req.key = rc->key;
	req.has_range = true;
	req.range_start = offset;
	req.range_end = offset + (uint64_t)len - 1ULL;

	ret = ossup_http_do(rc->client, &req, &resp);
	if (ret < 0)
		return ret;

	ossup_buf_reset(out);
	return ossup_buf_append(out, resp.body, resp.body_len);
}

/* Locate EOCD from tail buffer, resolving ZIP64 offsets when sentinel values appear. */
static int locate_central_dir(ossup_range_read_fn read_fn, void *ctx,
			      uint64_t archive_size, const uint8_t *tail,
			      size_t tail_len, uint64_t tail_off,
			      uint64_t *out_cd_off, uint64_t *out_cd_size,
			      uint64_t *out_entries)
{
	struct ossup_buf z64_buf = OSSUP_BUF_INIT;
	size_t pos;
	bool found = false;
	uint64_t cd_off, cd_size, entries;
	int ret = OSSUP_OK;

	if (tail_len < ZIP_EOCD_MIN)
		return -OSSUP_EPARSE;

	for (pos = tail_len - ZIP_EOCD_MIN + 1; pos-- > 0;) {
		if (ossup_rd_le32(tail + pos) == ZIP_SIG_EOCD) {
			uint16_t cmt_len = ossup_rd_le16(tail + pos + 20);
			if (pos + ZIP_EOCD_MIN + cmt_len == tail_len) {
				found = true;
				break;
			}
		}
	}
	if (!found)
		return -OSSUP_EPARSE;

	entries = ossup_rd_le16(tail + pos + 10);
	cd_size = ossup_rd_le32(tail + pos + 12);
	cd_off = ossup_rd_le32(tail + pos + 16);

	if (entries == 0xFFFFU || cd_size == 0xFFFFFFFFU ||
	    cd_off == 0xFFFFFFFFU) {
		uint64_t z64_off;
		const uint8_t *z64_p;
		size_t z64_len;

		if (pos < ZIP_Z64_LOC_LEN ||
		    ossup_rd_le32(tail + pos - ZIP_Z64_LOC_LEN) != ZIP_SIG_Z64_LOC)
			return -OSSUP_EPARSE;

		z64_off = ossup_rd_le64(tail + pos - ZIP_Z64_LOC_LEN + 8);
		if (z64_off + ZIP_Z64_EOCD_MIN > archive_size)
			return -OSSUP_EPARSE;

		if (z64_off >= tail_off &&
		    (z64_off - tail_off) + ZIP_Z64_EOCD_MIN <= tail_len) {
			z64_p = tail + (size_t)(z64_off - tail_off);
			z64_len = tail_len - (size_t)(z64_off - tail_off);
		} else {
			ret = read_fn(ctx, z64_off, ZIP_Z64_EOCD_MIN, &z64_buf);
			if (ret < 0)
				goto out;
			z64_p = (const uint8_t *)z64_buf.data;
			z64_len = z64_buf.len;
		}
		if (z64_len < ZIP_Z64_EOCD_MIN ||
		    ossup_rd_le32(z64_p) != ZIP_SIG_Z64_EOCD) {
			ret = -OSSUP_EPARSE;
			goto out;
		}
		entries = ossup_rd_le64(z64_p + 32);
		cd_size = ossup_rd_le64(z64_p + 40);
		cd_off = ossup_rd_le64(z64_p + 48);
	}

	if (entries > ZIP_MAX_ENTRIES || cd_size > ZIP_MAX_CD_SIZE ||
	    cd_off > archive_size || cd_size > archive_size - cd_off) {
		ret = -OSSUP_EPARSE;
		goto out;
	}

	*out_cd_off = cd_off;
	*out_cd_size = cd_size;
	*out_entries = entries;

out:
	ossup_buf_free(&z64_buf);
	return ret;
}

static void parse_zip64_extra(const uint8_t *extra, size_t extra_len,
			      struct ossup_zip_entry *e)
{
	size_t off = 0;

	while (off + 4 <= extra_len) {
		uint16_t id = ossup_rd_le16(extra + off);
		uint16_t sz = ossup_rd_le16(extra + off + 2);
		size_t p = off + 4;

		if (sz > extra_len - p)
			break;
		if (id == 0x0001U) {
			size_t end = p + sz;
			if (e->uncomp_size == 0xFFFFFFFFU && p + 8 <= end) {
				e->uncomp_size = ossup_rd_le64(extra + p);
				p += 8;
			}
			if (e->comp_size == 0xFFFFFFFFU && p + 8 <= end) {
				e->comp_size = ossup_rd_le64(extra + p);
				p += 8;
			}
			if (e->local_hdr_off == 0xFFFFFFFFU && p + 8 <= end)
				e->local_hdr_off = ossup_rd_le64(extra + p);
			return;
		}
		off = p + sz;
	}
}

/* Check Info-ZIP Unicode Path Extra Field (0x7075) carrying UTF-8 filename. */
static bool find_unicode_path_extra(const uint8_t *extra, size_t extra_len,
				    const uint8_t *raw_name, size_t raw_len,
				    const uint8_t **out_utf8, size_t *out_len)
{
	size_t off = 0;

	while (off + 4 <= extra_len) {
		uint16_t id = ossup_rd_le16(extra + off);
		uint16_t sz = ossup_rd_le16(extra + off + 2);
		size_t p = off + 4;

		if (sz > extra_len - p)
			break;
		if (id == 0x7075U && sz > 5 && extra[p] == 1U) {
			uint32_t want_crc = ossup_rd_le32(extra + p + 1);
			uLong got_crc = crc32(0L, raw_name, (uInt)raw_len);
			if ((uint32_t)got_crc == want_crc) {
				*out_utf8 = extra + p + 5;
				*out_len = (size_t)sz - 5U;
				return true;
			}
		}
		off = p + sz;
	}
	return false;
}

static int decode_zip_name(uint16_t flags, const uint8_t *raw_name,
			   size_t name_len, const uint8_t *extra,
			   size_t extra_len, char **out_name)
{
	const uint8_t *upath = NULL;
	size_t ulen = 0;
	struct ossup_buf conv = OSSUP_BUF_INIT;

	if (extra_len > 0 &&
	    find_unicode_path_extra(extra, extra_len, raw_name, name_len,
				    &upath, &ulen) &&
	    ossup_is_valid_utf8(upath, ulen)) {
		*out_name = dup_bytes(upath, ulen);
		return *out_name ? OSSUP_OK : -OSSUP_ENOMEM;
	}

	/* Bit 11 = explicit UTF-8; otherwise auto-detect UTF-8 vs Windows GB18030/GBK. */
	if ((flags & 0x0800U) != 0 || ossup_is_valid_utf8(raw_name, name_len)) {
		*out_name = dup_bytes(raw_name, name_len);
		return *out_name ? OSSUP_OK : -OSSUP_ENOMEM;
	}

	if (ossup_pal_gb18030_to_utf8(raw_name, name_len, &conv) == OSSUP_OK &&
	    conv.data) {
		*out_name = conv.data;
		return OSSUP_OK;
	}
	ossup_buf_free(&conv);

	*out_name = dup_bytes(raw_name, name_len);
	return *out_name ? OSSUP_OK : -OSSUP_ENOMEM;
}

static int parse_central_dir(const uint8_t *cd, size_t cd_len,
			     size_t expected_entries, struct ossup_zip *z)
{
	size_t pos = 0, cap, count = 0;

	if (expected_entries == 0)
		return OSSUP_OK;

	cap = expected_entries;
	z->entries = calloc(cap, sizeof(*z->entries));
	if (!z->entries)
		return -OSSUP_ENOMEM;

	while (pos + ZIP_CD_MIN <= cd_len && count < cap) {
		struct ossup_zip_entry *e;
		uint16_t flags, name_len, extra_len, cmt_len;
		const uint8_t *raw_name, *extra_ptr;
		size_t total_rec, decoded_len;
		int ret;

		if (ossup_rd_le32(cd + pos) != ZIP_SIG_CD)
			return -OSSUP_EPARSE;

		flags = ossup_rd_le16(cd + pos + 8);
		name_len = ossup_rd_le16(cd + pos + 28);
		extra_len = ossup_rd_le16(cd + pos + 30);
		cmt_len = ossup_rd_le16(cd + pos + 32);
		total_rec = (size_t)ZIP_CD_MIN + name_len + extra_len + cmt_len;
		if (total_rec > cd_len - pos)
			return -OSSUP_EPARSE;

		e = &z->entries[count];
		e->method = ossup_rd_le16(cd + pos + 10);
		e->mod_time = ossup_rd_le16(cd + pos + 12);
		e->mod_date = ossup_rd_le16(cd + pos + 14);
		e->crc32 = ossup_rd_le32(cd + pos + 16);
		e->comp_size = ossup_rd_le32(cd + pos + 20);
		e->uncomp_size = ossup_rd_le32(cd + pos + 24);
		e->local_hdr_off = ossup_rd_le32(cd + pos + 42);

		raw_name = cd + pos + ZIP_CD_MIN;
		extra_ptr = raw_name + name_len;

		if (extra_len > 0 &&
		    (e->uncomp_size == 0xFFFFFFFFU ||
		     e->comp_size == 0xFFFFFFFFU ||
		     e->local_hdr_off == 0xFFFFFFFFU))
			parse_zip64_extra(extra_ptr, extra_len, e);

		ret = decode_zip_name(flags, raw_name, name_len,
				      extra_ptr, extra_len, &e->name);
		if (ret < 0)
			return ret;

		decoded_len = strlen(e->name);
		e->is_dir = (decoded_len > 0 && e->name[decoded_len - 1] == '/');

		count++;
		z->len = count;
		pos += total_rec;
	}
	return OSSUP_OK;
}

/*
 * Open a ZIP archive using only HTTP Range reads: 1 request if the Central
 * Directory fits in the 64 KB tail window, otherwise 2 requests (EOCD + CD).
 */
int ossup_zip_open_reader(ossup_range_read_fn read_fn, void *ctx,
			  uint64_t archive_size, const char *bucket,
			  const char *key, struct ossup_zip **out)
{
	struct ossup_buf tail = OSSUP_BUF_INIT;
	struct ossup_buf cd_buf = OSSUP_BUF_INIT;
	struct ossup_zip *z = NULL;
	uint64_t tail_off, cd_off = 0, cd_size = 0, entries = 0;
	size_t tail_len;
	const uint8_t *cd_ptr;
	int ret;

	if (!read_fn || !out || archive_size < ZIP_EOCD_MIN)
		return -OSSUP_EINVAL;
	*out = NULL;

	tail_len = archive_size > ZIP_TAIL_WINDOW ? ZIP_TAIL_WINDOW
						  : (size_t)archive_size;
	tail_off = archive_size - (uint64_t)tail_len;

	ret = read_fn(ctx, tail_off, tail_len, &tail);
	if (ret < 0)
		goto out_err;

	ret = locate_central_dir(read_fn, ctx, archive_size,
				 (const uint8_t *)tail.data, tail.len, tail_off,
				 &cd_off, &cd_size, &entries);
	if (ret < 0)
		goto out_err;

	if (cd_size == 0) {
		cd_ptr = (const uint8_t *)"";
	} else if (cd_off >= tail_off &&
		   (cd_off - tail_off) + cd_size <= tail.len) {
		cd_ptr = (const uint8_t *)tail.data + (size_t)(cd_off - tail_off);
	} else {
		ret = read_fn(ctx, cd_off, (size_t)cd_size, &cd_buf);
		if (ret < 0)
			goto out_err;
		if (cd_buf.len < (size_t)cd_size) {
			ret = -OSSUP_EPARSE;
			goto out_err;
		}
		cd_ptr = (const uint8_t *)cd_buf.data;
	}

	z = calloc(1, sizeof(*z));
	if (!z) {
		ret = -OSSUP_ENOMEM;
		goto out_err;
	}
	z->archive_size = archive_size;
	if (bucket)
		ossup_strlcpy(z->bucket, bucket, sizeof(z->bucket));
	if (key) {
		z->key = dup_bytes(key, strlen(key));
		if (!z->key) {
			ret = -OSSUP_ENOMEM;
			goto out_err;
		}
	}

	ret = parse_central_dir(cd_ptr, (size_t)cd_size, (size_t)entries, z);
	if (ret < 0)
		goto out_err;

	ossup_buf_free(&tail);
	ossup_buf_free(&cd_buf);
	*out = z;
	return OSSUP_OK;

out_err:
	ossup_zip_close(z);
	ossup_buf_free(&tail);
	ossup_buf_free(&cd_buf);
	return ret;
}

static int inflate_capped(const uint8_t *in, size_t in_len, size_t max_out,
			  uint32_t expected_crc, bool verify_crc,
			  struct ossup_bytes *out)
{
	z_stream zs;
	uint8_t chunk[16384];
	struct ossup_buf dec = OSSUP_BUF_INIT;
	int zret, ret = OSSUP_OK;
	bool done = false;

	memset(&zs, 0, sizeof(zs));
	/* Negative windowBits selects raw DEFLATE without zlib/gzip headers. */
	if (inflateInit2(&zs, -MAX_WBITS) != Z_OK)
		return -OSSUP_EIO;

	zs.next_in = (Bytef *)(uintptr_t)in;
	zs.avail_in = (uInt)in_len;

	while (!done) {
		size_t produced, take;

		zs.next_out = chunk;
		zs.avail_out = (uInt)sizeof(chunk);
		zret = inflate(&zs, Z_NO_FLUSH);
		produced = sizeof(chunk) - (size_t)zs.avail_out;

		if (produced > 0) {
			size_t room = max_out > dec.len ? max_out - dec.len : 0;
			take = produced < room ? produced : room;
			if (take > 0) {
				ret = ossup_buf_append(&dec, chunk, take);
				if (ret < 0)
					goto out;
			}
			if (take < produced) {
				out->truncated = true;
				break;
			}
		}

		if (zret == Z_STREAM_END) {
			done = true;
		} else if (zret == Z_BUF_ERROR && zs.avail_in == 0) {
			out->truncated = true;
			break;
		} else if (zret != Z_OK) {
			ret = -OSSUP_EPARSE;
			goto out;
		}
	}

	if (done && verify_crc && expected_crc != 0) {
		uLong got = crc32(0L, Z_NULL, 0);
		if (dec.len > 0)
			got = crc32(got, (const Bytef *)dec.data, (uInt)dec.len);
		if ((uint32_t)got != expected_crc) {
			ret = -OSSUP_EPARSE;
			goto out;
		}
	}

	if (!dec.data) {
		out->data = calloc(1, 1);
		if (!out->data) {
			ret = -OSSUP_ENOMEM;
			goto out;
		}
	} else {
		out->data = (uint8_t *)dec.data;
		out->len = dec.len;
		dec.data = NULL;
	}

out:
	inflateEnd(&zs);
	ossup_buf_free(&dec);
	return ret;
}

/*
 * Fetch and decompress a single ZIP member on demand using 1 HTTP Range call.
 * Output is strictly bounded by max_bytes to prevent ZIP-bomb memory spikes.
 */
int ossup_zip_read_reader(ossup_range_read_fn read_fn, void *ctx,
			  const struct ossup_zip *z, size_t idx,
			  size_t max_bytes, struct ossup_bytes *out)
{
	const struct ossup_zip_entry *e;
	struct ossup_buf raw = OSSUP_BUF_INIT;
	struct ossup_buf payload = OSSUP_BUF_INIT;
	size_t want_comp, hdr_guess, fetch_len, data_off;
	const uint8_t *comp_ptr;
	size_t comp_len;
	uint16_t lfh_nlen, lfh_elen;
	int ret;

	if (!read_fn || !z || !out || idx >= z->len)
		return -OSSUP_EINVAL;

	memset(out, 0, sizeof(*out));
	e = &z->entries[idx];
	if (e->is_dir)
		return -OSSUP_EINVAL;
	if (e->method != ZIP_METHOD_STORE && e->method != ZIP_METHOD_DEFLATE)
		return -OSSUP_EPARSE;
	if (e->local_hdr_off >= z->archive_size)
		return -OSSUP_EPARSE;

	if (max_bytes == 0)
		max_bytes = 256U * 1024U;

	/* Bound compressed download too so huge entries never pull gigabytes. */
	if (e->method == ZIP_METHOD_STORE)
		want_comp = e->comp_size < max_bytes ? (size_t)e->comp_size
						     : max_bytes;
	else {
		size_t comp_cap = max_bytes > (SIZE_MAX / 2) ? max_bytes
							     : max_bytes * 2;
		want_comp = e->comp_size < comp_cap ? (size_t)e->comp_size
						    : comp_cap;
	}

	hdr_guess = ZIP_LFH_MIN + strlen(e->name) + 256U;
	fetch_len = hdr_guess + want_comp;
	if ((uint64_t)fetch_len > z->archive_size - e->local_hdr_off)
		fetch_len = (size_t)(z->archive_size - e->local_hdr_off);

	ret = read_fn(ctx, e->local_hdr_off, fetch_len, &raw);
	if (ret < 0)
		goto out;
	if (raw.len < ZIP_LFH_MIN ||
	    ossup_rd_le32((const uint8_t *)raw.data) != ZIP_SIG_LFH) {
		ret = -OSSUP_EPARSE;
		goto out;
	}

	lfh_nlen = ossup_rd_le16((const uint8_t *)raw.data + 26);
	lfh_elen = ossup_rd_le16((const uint8_t *)raw.data + 28);
	data_off = (size_t)ZIP_LFH_MIN + lfh_nlen + lfh_elen;

	if (data_off + want_comp <= raw.len) {
		comp_ptr = (const uint8_t *)raw.data + data_off;
		comp_len = want_comp;
	} else {
		uint64_t abs_off = e->local_hdr_off + (uint64_t)data_off;
		if (abs_off > z->archive_size) {
			ret = -OSSUP_EPARSE;
			goto out;
		}
		if ((uint64_t)want_comp > z->archive_size - abs_off)
			want_comp = (size_t)(z->archive_size - abs_off);
		ret = read_fn(ctx, abs_off, want_comp, &payload);
		if (ret < 0)
			goto out;
		comp_ptr = (const uint8_t *)payload.data;
		comp_len = payload.len;
	}

	out->total_size = e->uncomp_size;
	if (e->method == ZIP_METHOD_STORE) {
		size_t take = comp_len < max_bytes ? comp_len : max_bytes;
		out->data = malloc(take + 1);
		if (!out->data) {
			ret = -OSSUP_ENOMEM;
			goto out;
		}
		if (take > 0)
			memcpy(out->data, comp_ptr, take);
		out->data[take] = '\0';
		out->len = take;
		out->truncated = (uint64_t)take < e->uncomp_size;

		if (!out->truncated && e->crc32 != 0) {
			uLong got = crc32(0L, Z_NULL, 0);
			if (take > 0)
				got = crc32(got, out->data, (uInt)take);
			if ((uint32_t)got != e->crc32) {
				ossup_bytes_free(out);
				ret = -OSSUP_EPARSE;
				goto out;
			}
		}
	} else {
		bool full_comp = (uint64_t)comp_len >= e->comp_size;
		ret = inflate_capped(comp_ptr, comp_len, max_bytes,
				     e->crc32, full_comp, out);
		if (ret < 0)
			goto out;
		if ((uint64_t)out->len < e->uncomp_size)
			out->truncated = true;
	}

out:
	ossup_buf_free(&raw);
	ossup_buf_free(&payload);
	return ret;
}

int ossup_zip_open(struct ossup_client *c, const char *bucket,
		   const char *key, uint64_t known_size,
		   struct ossup_zip **out)
{
	struct oss_range_ctx rc;
	uint64_t sz = known_size;
	int ret;

	if (!c || !bucket || !bucket[0] || !key || !key[0] || !out)
		return -OSSUP_EINVAL;

	if (sz == 0) {
		ret = ossup_head_object(c, bucket, key, &sz);
		if (ret < 0)
			return ret;
	}

	rc.client = c;
	rc.bucket = bucket;
	rc.key = key;
	return ossup_zip_open_reader(oss_range_read, &rc, sz, bucket, key, out);
}

int ossup_zip_read_entry(struct ossup_client *c, const struct ossup_zip *z,
			 size_t idx, size_t max_bytes,
			 struct ossup_bytes *out)
{
	struct oss_range_ctx rc;

	if (!c || !z || !z->bucket[0] || !z->key)
		return -OSSUP_EINVAL;

	rc.client = c;
	rc.bucket = z->bucket;
	rc.key = z->key;
	return ossup_zip_read_reader(oss_range_read, &rc, z, idx,
				     max_bytes, out);
}

void ossup_zip_close(struct ossup_zip *z)
{
	size_t i;

	if (!z)
		return;
	for (i = 0; i < z->len; i++)
		free(z->entries[i].name);
	free(z->entries);
	free(z->key);
	free(z);
}

uint64_t ossup_zip_archive_size(const struct ossup_zip *z)
{
	return z ? z->archive_size : 0;
}

size_t ossup_zip_entry_count(const struct ossup_zip *z)
{
	return z ? z->len : 0;
}

const struct ossup_zip_entry *ossup_zip_entry_at(const struct ossup_zip *z,
						 size_t idx)
{
	if (!z || idx >= z->len)
		return NULL;
	return &z->entries[idx];
}
