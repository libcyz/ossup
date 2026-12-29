/* SPDX-License-Identifier: Apache-2.0 */
#include "internal/buf.h"
#include "internal/client.h"
#include "ossup.h"

#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <zlib.h>

static void put_le16(struct ossup_buf *b, uint16_t v)
{
	uint8_t p[2] = { (uint8_t)(v & 0xFFU), (uint8_t)((v >> 8) & 0xFFU) };
	assert(ossup_buf_append(b, p, 2) == OSSUP_OK);
}

static void put_le32(struct ossup_buf *b, uint32_t v)
{
	uint8_t p[4] = {
		(uint8_t)(v & 0xFFU),
		(uint8_t)((v >> 8) & 0xFFU),
		(uint8_t)((v >> 16) & 0xFFU),
		(uint8_t)((v >> 24) & 0xFFU),
	};
	assert(ossup_buf_append(b, p, 4) == OSSUP_OK);
}

static void put_le64(struct ossup_buf *b, uint64_t v)
{
	put_le32(b, (uint32_t)(v & 0xFFFFFFFFULL));
	put_le32(b, (uint32_t)(v >> 32));
}

struct zip_build_item {
	const char *name;
	const uint8_t *data;
	size_t len;
	uint16_t method;
};

static int deflate_raw(const uint8_t *in, size_t in_len, struct ossup_buf *out)
{
	z_stream zs;
	uint8_t chunk[4096];
	int zret;

	memset(&zs, 0, sizeof(zs));
	if (deflateInit2(&zs, Z_DEFAULT_COMPRESSION, Z_DEFLATED,
			 -MAX_WBITS, 8, Z_DEFAULT_STRATEGY) != Z_OK)
		return -OSSUP_EIO;

	zs.next_in = (Bytef *)(uintptr_t)in;
	zs.avail_in = (uInt)in_len;

	do {
		zs.next_out = chunk;
		zs.avail_out = (uInt)sizeof(chunk);
		zret = deflate(&zs, Z_FINISH);
		assert(zret != Z_STREAM_ERROR);
		if (sizeof(chunk) - zs.avail_out > 0)
			assert(ossup_buf_append(out, chunk,
						sizeof(chunk) - zs.avail_out) == OSSUP_OK);
	} while (zret != Z_STREAM_END);

	deflateEnd(&zs);
	return OSSUP_OK;
}

/* Build a valid standard (or ZIP64) archive in memory for offline Range tests. */
static void build_test_zip(const struct zip_build_item *items, size_t count,
			   bool force_zip64, struct ossup_buf *out)
{
	struct ossup_buf cd = OSSUP_BUF_INIT;
	size_t i;
	uint64_t cd_off, cd_size;

	for (i = 0; i < count; i++) {
		struct ossup_buf comp = OSSUP_BUF_INIT;
		const uint8_t *payload = items[i].data;
		size_t comp_len = items[i].len;
		uint64_t lfh_off = (uint64_t)out->len;
		uint16_t nlen = (uint16_t)strlen(items[i].name);
		uint32_t crc = 0;

		if (items[i].len > 0)
			crc = (uint32_t)crc32(0L, items[i].data,
					      (uInt)items[i].len);
		if (items[i].method == 8) {
			assert(deflate_raw(items[i].data, items[i].len, &comp) == OSSUP_OK);
			payload = (const uint8_t *)comp.data;
			comp_len = comp.len;
		}

		/* Local File Header */
		put_le32(out, 0x04034b50U);
		put_le16(out, 20);
		put_le16(out, 0);
		put_le16(out, items[i].method);
		put_le16(out, 0x5421);
		put_le16(out, 0x599C);
		put_le32(out, crc);
		put_le32(out, (uint32_t)comp_len);
		put_le32(out, (uint32_t)items[i].len);
		put_le16(out, nlen);
		put_le16(out, 0);
		assert(ossup_buf_append(out, items[i].name, nlen) == OSSUP_OK);
		if (comp_len > 0)
			assert(ossup_buf_append(out, payload, comp_len) == OSSUP_OK);

		/* Central Directory Entry */
		put_le32(&cd, 0x02014b50U);
		put_le16(&cd, 20);
		put_le16(&cd, 20);
		put_le16(&cd, 0);
		put_le16(&cd, items[i].method);
		put_le16(&cd, 0x5421);
		put_le16(&cd, 0x599C);
		put_le32(&cd, crc);
		put_le32(&cd, force_zip64 ? 0xFFFFFFFFU : (uint32_t)comp_len);
		put_le32(&cd, force_zip64 ? 0xFFFFFFFFU : (uint32_t)items[i].len);
		put_le16(&cd, nlen);
		put_le16(&cd, force_zip64 ? 28 : 0); /* ZIP64 extra field */
		put_le16(&cd, 0);
		put_le16(&cd, 0);
		put_le16(&cd, 0);
		put_le32(&cd, 0);
		put_le32(&cd, force_zip64 ? 0xFFFFFFFFU : (uint32_t)lfh_off);
		assert(ossup_buf_append(&cd, items[i].name, nlen) == OSSUP_OK);
		if (force_zip64) {
			put_le16(&cd, 0x0001U);
			put_le16(&cd, 24);
			put_le64(&cd, (uint64_t)items[i].len);
			put_le64(&cd, (uint64_t)comp_len);
			put_le64(&cd, lfh_off);
		}
		ossup_buf_free(&comp);
	}

	cd_off = (uint64_t)out->len;
	cd_size = (uint64_t)cd.len;
	assert(ossup_buf_append(out, cd.data, cd.len) == OSSUP_OK);

	if (force_zip64) {
		uint64_t z64_off = (uint64_t)out->len;
		/* ZIP64 EOCD (56 bytes) */
		put_le32(out, 0x06064b50U);
		put_le64(out, 44);
		put_le16(out, 45);
		put_le16(out, 45);
		put_le32(out, 0);
		put_le32(out, 0);
		put_le64(out, (uint64_t)count);
		put_le64(out, (uint64_t)count);
		put_le64(out, cd_size);
		put_le64(out, cd_off);

		/* ZIP64 EOCD Locator (20 bytes) */
		put_le32(out, 0x07064b50U);
		put_le32(out, 0);
		put_le64(out, z64_off);
		put_le32(out, 1);
	}

	/* Standard EOCD (22 bytes) */
	put_le32(out, 0x06054b50U);
	put_le16(out, 0);
	put_le16(out, 0);
	put_le16(out, force_zip64 ? 0xFFFFU : (uint16_t)count);
	put_le16(out, force_zip64 ? 0xFFFFU : (uint16_t)count);
	put_le32(out, force_zip64 ? 0xFFFFFFFFU : (uint32_t)cd_size);
	put_le32(out, force_zip64 ? 0xFFFFFFFFU : (uint32_t)cd_off);
	put_le16(out, 0);

	ossup_buf_free(&cd);
}

struct mem_range_ctx {
	const uint8_t *data;
	size_t len;
	size_t read_calls;
	size_t total_bytes_read;
};

static int mem_range_read(void *ctx, uint64_t offset, size_t len,
			  struct ossup_buf *out)
{
	struct mem_range_ctx *m = ctx;
	size_t avail, take;

	if (offset > m->len)
		return -OSSUP_ERANGE;
	avail = m->len - (size_t)offset;
	take = len < avail ? len : avail;

	m->read_calls++;
	m->total_bytes_read += take;
	ossup_buf_reset(out);
	return ossup_buf_append(out, m->data + (size_t)offset, take);
}

static void test_classify_and_binary(void)
{
	const uint8_t txt[] = "id,name,score\n1,libossup,100\n";
	const uint8_t bin[] = { 0x7f, 'E', 'L', 'F', 0x00, 0x02, 0x01 };

	assert(ossup_classify_name("data/report.CSV") == OSSUP_PREVIEW_CSV);
	assert(ossup_classify_name("docs/README.md") == OSSUP_PREVIEW_MARKDOWN);
	assert(ossup_classify_name("core/src/zip_remote.c") == OSSUP_PREVIEW_CODE);
	assert(ossup_classify_name("CMakeLists.txt") == OSSUP_PREVIEW_CODE);
	assert(ossup_classify_name("notes.txt") == OSSUP_PREVIEW_TEXT);
	assert(ossup_classify_name("cover.WEBP") == OSSUP_PREVIEW_IMAGE);
	assert(ossup_classify_name("dataset_2026.zip") == OSSUP_PREVIEW_ZIP);
	assert(ossup_classify_name("reel_4k.mp4") == OSSUP_PREVIEW_VIDEO);
	assert(ossup_classify_name("master.flac") == OSSUP_PREVIEW_AUDIO);
	assert(ossup_classify_name("blob.bin") == OSSUP_PREVIEW_BINARY);

	assert(!ossup_is_binary(txt, sizeof(txt) - 1));
	assert(ossup_is_binary(bin, sizeof(bin)));
	printf("  PASS  test_classify_and_binary\n");
}

static void test_utf8_safe_boundary(void)
{
	/* "中" = E4 B8 AD (3 bytes), "😀" = F0 9F 98 80 (4 bytes) */
	const uint8_t s[] = { 'A', 0xE4, 0xB8, 0xAD, 0xF0, 0x9F, 0x98, 0x80 };

	assert(ossup_utf8_safe_len(s, 1) == 1); /* "A" */
	assert(ossup_utf8_safe_len(s, 2) == 1); /* cut after E4 */
	assert(ossup_utf8_safe_len(s, 3) == 1); /* cut after E4 B8 */
	assert(ossup_utf8_safe_len(s, 4) == 4); /* complete "A中" */
	assert(ossup_utf8_safe_len(s, 5) == 4); /* cut after F0 */
	assert(ossup_utf8_safe_len(s, 6) == 4); /* cut after F0 9F */
	assert(ossup_utf8_safe_len(s, 7) == 4); /* cut after F0 9F 98 */
	assert(ossup_utf8_safe_len(s, 8) == 8); /* complete "A中😀" */
	printf("  PASS  test_utf8_safe_boundary\n");
}

static void test_image_sniffers(void)
{
	struct ossup_image_info info;

	/* PNG 1920x1080 */
	const uint8_t png[24] = {
		0x89, 'P', 'N', 'G', 0x0d, 0x0a, 0x1a, 0x0a,
		0, 0, 0, 13, 'I', 'H', 'D', 'R',
		0, 0, 0x07, 0x80, 0, 0, 0x04, 0x38
	};
	assert(ossup_sniff_image(png, sizeof(png), &info));
	assert(strcmp(info.format, "png") == 0);
	assert(info.width == 1920 && info.height == 1080);

	/* GIF89a 320x240 */
	const uint8_t gif[10] = {
		'G', 'I', 'F', '8', '9', 'a', 0x40, 0x01, 0xF0, 0x00
	};
	assert(ossup_sniff_image(gif, sizeof(gif), &info));
	assert(strcmp(info.format, "gif") == 0);
	assert(info.width == 320 && info.height == 240);

	/* JPEG with APP0 + SOF0 800x600 */
	const uint8_t jpeg[] = {
		0xFF, 0xD8,
		0xFF, 0xE0, 0x00, 0x06, 'J', 'F', 'I', 'F',
		0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x02, 0x58, 0x03, 0x20, 0x03, 0x01, 0x11, 0x00
	};
	assert(ossup_sniff_image(jpeg, sizeof(jpeg), &info));
	assert(strcmp(info.format, "jpeg") == 0);
	assert(info.width == 800 && info.height == 600);

	/* WebP VP8X 384x384 */
	const uint8_t webp[30] = {
		'R', 'I', 'F', 'F', 0, 0, 0, 0, 'W', 'E', 'B', 'P',
		'V', 'P', '8', 'X', 10, 0, 0, 0, 0, 0, 0, 0,
		0x7F, 0x01, 0x00, /* 383 -> 384 */
		0x7F, 0x01, 0x00  /* 383 -> 384 */
	};
	assert(ossup_sniff_image(webp, sizeof(webp), &info));
	assert(strcmp(info.format, "webp") == 0);
	assert(info.width == 384 && info.height == 384);

	assert(!ossup_sniff_image((const uint8_t *)"hello", 5, &info));
	printf("  PASS  test_image_sniffers\n");
}

static void test_remote_zip_range_and_inflate(void)
{
	struct ossup_buf archive = OSSUP_BUF_INIT;
	uint8_t *big_blob;
	const char *readme = "# OSSUP Remote ZIP\nZero full download!\n";
	const char *csv = "col1,col2\n100,中文数据\n200,ok\n";
	struct zip_build_item items[4];
	struct mem_range_ctx mctx;
	struct ossup_zip *z = NULL;
	struct ossup_bytes out = { 0 };
	const struct ossup_zip_entry *e;

	/* 256 KB incompressible-ish payload to prove open() skips it completely. */
	big_blob = malloc(262144);
	assert(big_blob != NULL);
	for (size_t i = 0; i < 262144; i++)
		big_blob[i] = (uint8_t)((i * 131U + 17U) & 0xFFU);

	items[0] = (struct zip_build_item){ "docs/", NULL, 0, 0 };
	items[1] = (struct zip_build_item){
		"docs/big.bin", big_blob, 262144, 0
	};
	items[2] = (struct zip_build_item){
		"docs/README.md", (const uint8_t *)readme, strlen(readme), 8
	};
	items[3] = (struct zip_build_item){
		"data.csv", (const uint8_t *)csv, strlen(csv), 0
	};

	build_test_zip(items, 4, false, &archive);
	free(big_blob);

	memset(&mctx, 0, sizeof(mctx));
	mctx.data = (const uint8_t *)archive.data;
	mctx.len = archive.len;

	assert(ossup_zip_open_reader(mem_range_read, &mctx, archive.len,
				     "demo-bucket", "bundle.zip", &z) == OSSUP_OK);
	assert(ossup_zip_entry_count(z) == 4);
	/* Opening a 260 KB archive must take 1 Range call (<= 64 KB tail), skipping big.bin! */
	assert(mctx.read_calls == 1);
	assert(mctx.total_bytes_read <= 65578);

	e = ossup_zip_entry_at(z, 0);
	assert(e && e->is_dir && strcmp(e->name, "docs/") == 0);

	/* Extract single DEFLATE entry with full CRC32 verification */
	assert(ossup_zip_read_reader(mem_range_read, &mctx, z, 2, 4096,
				     &out) == OSSUP_OK);
	assert(!out.truncated);
	assert(out.len == strlen(readme));
	assert(strcmp((const char *)out.data, readme) == 0);
	ossup_bytes_free(&out);

	/* Extract STORE entry with strict cap (truncation check) */
	assert(ossup_zip_read_reader(mem_range_read, &mctx, z, 3, 10,
				     &out) == OSSUP_OK);
	assert(out.truncated);
	assert(out.len == 10);
	assert(memcmp(out.data, csv, 10) == 0);
	ossup_bytes_free(&out);

	/* Extract DEFLATE entry capped smaller than uncompressed size (anti-ZIP-bomb) */
	assert(ossup_zip_read_reader(mem_range_read, &mctx, z, 2, 12,
				     &out) == OSSUP_OK);
	assert(out.truncated);
	assert(out.len == 12);
	assert(memcmp(out.data, readme, 12) == 0);
	ossup_bytes_free(&out);

	/* Directory cannot be read as file */
	assert(ossup_zip_read_reader(mem_range_read, &mctx, z, 0, 1024,
				     &out) == -OSSUP_EINVAL);

	ossup_zip_close(z);
	ossup_buf_free(&archive);
	printf("  PASS  test_remote_zip_range_and_inflate\n");
}

static void test_zip64_and_corrupt_crc(void)
{
	struct ossup_buf archive = OSSUP_BUF_INIT;
	const char *body = "zip64-payload-line-1\nzip64-payload-line-2\n";
	struct zip_build_item items[1] = {
		{ "large_dataset/sample.txt", (const uint8_t *)body,
		  strlen(body), 8 }
	};
	struct mem_range_ctx mctx;
	struct ossup_zip *z = NULL;
	struct ossup_bytes out = { 0 };

	build_test_zip(items, 1, true, &archive);

	memset(&mctx, 0, sizeof(mctx));
	mctx.data = (const uint8_t *)archive.data;
	mctx.len = archive.len;

	assert(ossup_zip_open_reader(mem_range_read, &mctx, archive.len,
				     "bkt", "big64.zip", &z) == OSSUP_OK);
	assert(ossup_zip_entry_count(z) == 1);
	assert(strcmp(ossup_zip_entry_at(z, 0)->name,
		      "large_dataset/sample.txt") == 0);

	assert(ossup_zip_read_reader(mem_range_read, &mctx, z, 0, 4096,
				     &out) == OSSUP_OK);
	assert(strcmp((const char *)out.data, body) == 0);
	ossup_bytes_free(&out);

	/* Corrupt a compressed byte and confirm CRC32 / inflate rejects it */
	archive.data[30 + strlen(items[0].name) + 2] ^= (char)0x55;
	assert(ossup_zip_read_reader(mem_range_read, &mctx, z, 0, 4096,
				     &out) == -OSSUP_EPARSE);

	ossup_zip_close(z);
	ossup_buf_free(&archive);

	/* Truncated / garbage archive rejected cleanly */
	memset(&mctx, 0, sizeof(mctx));
	mctx.data = (const uint8_t *)"not-a-zip-file-at-all-1234567890";
	mctx.len = 32;
	assert(ossup_zip_open_reader(mem_range_read, &mctx, mctx.len,
				     "bkt", "bad.zip", &z) == -OSSUP_EPARSE);
	assert(z == NULL);
	printf("  PASS  test_zip64_and_corrupt_crc\n");
}

static void test_gbk_zip_and_text_decoding(void)
{
	/* GB18030 bytes for "游戏数据样例/demo.txt" */
	const char gbk_name[] =
		"\xd3\xce\xcf\xb7\xca\xfd\xbe\xdd\xd1\xf9\xc0\xfd/demo.txt";
	/* GB18030 bytes for "游戏数据样例\n" */
	const uint8_t gbk_body[] = {
		0xd3, 0xce, 0xcf, 0xb7, 0xca, 0xfd, 0xbe, 0xdd, 0xd1, 0xf9, 0xc0, 0xfd, '\n'
	};
	struct zip_build_item items[1] = {
		{ gbk_name, gbk_body, sizeof(gbk_body), 8 }
	};
	struct ossup_buf archive = OSSUP_BUF_INIT;
	struct mem_range_ctx mctx;
	struct ossup_zip *z = NULL;
	struct ossup_bytes raw = { 0 }, utf8 = { 0 };

	build_test_zip(items, 1, false, &archive);
	memset(&mctx, 0, sizeof(mctx));
	mctx.data = (const uint8_t *)archive.data;
	mctx.len = archive.len;

	assert(ossup_zip_open_reader(mem_range_read, &mctx, archive.len,
				     "bkt", "gbk.zip", &z) == OSSUP_OK);
	assert(ossup_zip_entry_count(z) == 1);
	assert(strcmp(ossup_zip_entry_at(z, 0)->name,
		      "游戏数据样例/demo.txt") == 0);

	assert(ossup_zip_read_reader(mem_range_read, &mctx, z, 0, 4096,
				     &raw) == OSSUP_OK);
	assert(ossup_text_to_utf8(raw.data, raw.len, false, &utf8) == OSSUP_OK);
	assert(strcmp((const char *)utf8.data, "游戏数据样例\n") == 0);

	ossup_bytes_free(&utf8);
	ossup_bytes_free(&raw);
	ossup_zip_close(z);
	ossup_buf_free(&archive);
	printf("  PASS  test_gbk_zip_and_text_decoding\n");
}

int main(void)
{
	printf("Running libossup Phase 3 tests...\n");
	test_classify_and_binary();
	test_utf8_safe_boundary();
	test_image_sniffers();
	test_remote_zip_range_and_inflate();
	test_zip64_and_corrupt_crc();
	test_gbk_zip_and_text_decoding();
	printf("All 6 Phase 3 tests passed.\n");
	return 0;
}
