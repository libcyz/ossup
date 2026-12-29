/* SPDX-License-Identifier: Apache-2.0 */
#include "internal/buf.h"
#include "internal/pal.h"
#include "ossup.h"

#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef _WIN32
#include <sys/stat.h>
#include <unistd.h>
#endif

static int tests_run;

#define RUN_TEST(fn)                                    \
	do {                                            \
		fn();                                   \
		tests_run++;                            \
		printf("  PASS  %s\n", #fn);            \
	} while (0)

static void test_buf_reuse_and_format(void)
{
	struct ossup_buf b = OSSUP_BUF_INIT;
	size_t cap_after_first;
	int i;

	assert(ossup_buf_append_str(&b, "hello") == OSSUP_OK);
	assert(b.len == 5 && strcmp(b.data, "hello") == 0);
	assert(ossup_buf_appendf(&b, " %s %d", "ossup", 42) == OSSUP_OK);
	assert(strcmp(b.data, "hello ossup 42") == 0);

	/* Force growth past initial reserve via formatted append. */
	for (i = 0; i < 32; i++)
		assert(ossup_buf_appendf(&b, "/segment-%04d", i) == OSSUP_OK);
	assert(b.len > 400);
	cap_after_first = b.cap;

	/* Reset keeps heap capacity intact for subsequent requests. */
	ossup_buf_reset(&b);
	assert(b.len == 0 && b.cap == cap_after_first && b.data[0] == '\0');
	assert(ossup_buf_append_str(&b, "reused") == OSSUP_OK);
	assert(b.cap == cap_after_first && strcmp(b.data, "reused") == 0);

	ossup_buf_free(&b);
	assert(b.data == NULL && b.len == 0 && b.cap == 0);
}

static void test_strlcpy_bounds(void)
{
	char small[5];

	ossup_strlcpy(small, "abcdefgh", sizeof(small));
	assert(strcmp(small, "abcd") == 0);
	ossup_strlcpy(small, NULL, sizeof(small));
	assert(small[0] == '\0');
}

static void test_b64_rfc4648_vectors(void)
{
	static const struct {
		const char *plain;
		const char *enc;
	} vecs[] = {
		{ "",       "" },
		{ "f",      "Zg==" },
		{ "fo",     "Zm8=" },
		{ "foo",    "Zm9v" },
		{ "foob",   "Zm9vYg==" },
		{ "fooba",  "Zm9vYmE=" },
		{ "foobar", "Zm9vYmFy" },
	};
	char enc[64];
	uint8_t dec[64];
	size_t n, i;

	for (i = 0; i < sizeof(vecs) / sizeof(vecs[0]); i++) {
		size_t plen = strlen(vecs[i].plain);
		assert(ossup_b64_encode((const uint8_t *)vecs[i].plain, plen,
					enc, sizeof(enc), &n) == OSSUP_OK);
		assert(strcmp(enc, vecs[i].enc) == 0);

		assert(ossup_b64_decode(enc, n, dec, sizeof(dec), &n) == OSSUP_OK);
		assert(n == plen && memcmp(dec, vecs[i].plain, plen) == 0);
	}
}

static void test_b64_binary_and_errors(void)
{
	uint8_t raw[256], dec[256];
	char enc[400];
	size_t enc_len, dec_len, i;

	for (i = 0; i < sizeof(raw); i++)
		raw[i] = (uint8_t)i;

	assert(ossup_b64_encode(raw, sizeof(raw), enc, sizeof(enc), &enc_len) == OSSUP_OK);
	assert(ossup_b64_decode(enc, enc_len, dec, sizeof(dec), &dec_len) == OSSUP_OK);
	assert(dec_len == sizeof(raw) && memcmp(raw, dec, sizeof(raw)) == 0);

	/* Undersized output and malformed inputs must fail cleanly. */
	assert(ossup_b64_encode(raw, 4, enc, 4, NULL) == -OSSUP_ENOSPC);
	assert(ossup_b64_decode("abc", 3, dec, sizeof(dec), NULL) == -OSSUP_EPARSE);
	assert(ossup_b64_decode("Zm=v", 4, dec, sizeof(dec), NULL) == -OSSUP_EPARSE);
	assert(ossup_b64_decode("Zg==Zm9v", 8, dec, sizeof(dec), NULL) == -OSSUP_EPARSE);
	assert(ossup_b64_decode("@@@@", 4, dec, sizeof(dec), NULL) == -OSSUP_EPARSE);
}

static void test_endpoint_and_region(void)
{
	char out[64];

	ossup_normalize_endpoint("  HTTPS://OSS-CN-Hangzhou.aliyuncs.com///  ",
				 out, sizeof(out));
	assert(strcmp(out, "oss-cn-hangzhou.aliyuncs.com") == 0);

	assert(ossup_region_from_endpoint("oss-cn-hangzhou.aliyuncs.com",
					  out, sizeof(out)) == OSSUP_OK);
	assert(strcmp(out, "cn-hangzhou") == 0);

	assert(ossup_region_from_endpoint("oss-cn-hangzhou-internal.aliyuncs.com",
					  out, sizeof(out)) == OSSUP_OK);
	assert(strcmp(out, "cn-hangzhou") == 0);

	assert(ossup_region_from_endpoint(" https://OSS-AP-SOUTHEAST-1.aliyuncs.com/ ",
					  out, sizeof(out)) == OSSUP_OK);
	assert(strcmp(out, "ap-southeast-1") == 0);

	assert(ossup_region_from_endpoint("oss-accelerate.aliyuncs.com",
					  out, sizeof(out)) == -OSSUP_ENOENT);
	assert(ossup_region_from_endpoint("cdn.example.com",
					  out, sizeof(out)) == -OSSUP_ENOENT);
	assert(ossup_region_from_endpoint("", out, sizeof(out)) == -OSSUP_ENOENT);
	assert(ossup_region_from_endpoint("oss-cn-hangzhou.aliyuncs.com",
					  out, 5) == -OSSUP_ENOSPC);
}

static void test_cfg_roundtrip_and_accounts(void)
{
	char path[256];
	struct ossup_cfg w, r;
	struct ossup_account a1 = {
		.name = "prod",
		.access_key_id = "LTAI5tPROD1111",
		.access_key_secret = "super-secret-prod!",
		.endpoint = "oss-cn-hangzhou.aliyuncs.com",
	};
	struct ossup_account a2 = {
		.name = "media",
		.access_key_id = "LTAI5tMEDIA222",
		.access_key_secret = "media-secret-222",
		.endpoint = "oss-cn-zhangjiakou.aliyuncs.com",
	};
	struct ossup_account a1_upd = a1;

#ifndef _WIN32
	snprintf(path, sizeof(path), "/tmp/ossup_test_%ld/sub/config.json",
		 (long)getpid());
#else
	snprintf(path, sizeof(path), "ossup_test_config.json");
#endif

	/* Missing config file succeeds with defaults. */
	assert(ossup_cfg_load(path, &r) == OSSUP_OK);
	assert(r.jobs == 5 && r.parallel == 8 && r.part_size_mb == 16);
	assert(r.max_tasks == 3 && r.direct == true && r.account_count == 0);
	ossup_cfg_free(&r);

	ossup_cfg_init(&w);
	ossup_strlcpy(w.access_key_id, "LTAI5tMAIN", sizeof(w.access_key_id));
	ossup_strlcpy(w.access_key_secret, "my-secret/key+==", sizeof(w.access_key_secret));
	ossup_strlcpy(w.endpoint, "oss-cn-shanghai.aliyuncs.com", sizeof(w.endpoint));
	w.remember = true;
	w.jobs = 16;
	w.direct = false;

	assert(ossup_cfg_upsert_account(&w, &a1) == OSSUP_OK);
	assert(ossup_cfg_upsert_account(&w, &a2) == OSSUP_OK);
	ossup_strlcpy(a1_upd.name, "prod-renamed", sizeof(a1_upd.name));
	assert(ossup_cfg_upsert_account(&w, &a1_upd) == OSSUP_OK);
	assert(w.account_count == 2);

	assert(ossup_cfg_save(path, &w) == OSSUP_OK);

#ifndef _WIN32
	{
		struct stat st;
		assert(stat(path, &st) == 0);
		assert((st.st_mode & 0777) == 0600);
	}
#endif

	assert(ossup_cfg_load(path, &r) == OSSUP_OK);
	assert(strcmp(r.access_key_id, "LTAI5tMAIN") == 0);
	assert(strcmp(r.access_key_secret, "my-secret/key+==") == 0);
	assert(strcmp(r.endpoint, "oss-cn-shanghai.aliyuncs.com") == 0);
	assert(r.remember == true && r.jobs == 16 && r.direct == false);
	assert(r.account_count == 2);
	assert(strcmp(r.accounts[0].name, "prod-renamed") == 0);
	assert(strcmp(r.accounts[0].access_key_secret, "super-secret-prod!") == 0);
	assert(strcmp(r.accounts[1].name, "media") == 0);
	assert(strcmp(r.accounts[1].access_key_secret, "media-secret-222") == 0);

	/* Corrupt JSON must return parse error without leaking. */
	assert(ossup_pal_write_file_0600(path, "{broken", 7) == OSSUP_OK);
	ossup_cfg_free(&r);
	assert(ossup_cfg_load(path, &r) == -OSSUP_EPARSE);

	/* Corrupt base64 secret degrades gracefully to empty string. */
	{
		const char *bad_b64 = "{\"accessKeyId\":\"AK1\",\"accessKeySecretEnc\":\"!!!bad\"}";
		assert(ossup_pal_write_file_0600(path, bad_b64, strlen(bad_b64)) == OSSUP_OK);
		assert(ossup_cfg_load(path, &r) == OSSUP_OK);
		assert(strcmp(r.access_key_id, "AK1") == 0);
		assert(r.access_key_secret[0] == '\0');
		ossup_cfg_free(&r);
	}

	assert(ossup_pal_remove_file(path) == OSSUP_OK);
	ossup_cfg_free(&w);
}

int main(void)
{
	printf("Running libossup Phase 1 tests...\n");
	RUN_TEST(test_buf_reuse_and_format);
	RUN_TEST(test_strlcpy_bounds);
	RUN_TEST(test_b64_rfc4648_vectors);
	RUN_TEST(test_b64_binary_and_errors);
	RUN_TEST(test_endpoint_and_region);
	RUN_TEST(test_cfg_roundtrip_and_accounts);
	printf("All %d Phase 1 tests passed.\n", tests_run);
	return 0;
}
