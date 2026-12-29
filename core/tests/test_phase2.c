/* SPDX-License-Identifier: Apache-2.0 */
#include "internal/buf.h"
#include "internal/client.h"
#include "ossup.h"

#include <assert.h>
#include <stdio.h>
#include <string.h>

static int tests_run;

#define RUN_TEST(fn)                         \
	do {                                 \
		fn();                        \
		tests_run++;                 \
		printf("  PASS  %s\n", #fn); \
	} while (0)

static void test_uri_escape_and_query(void)
{
	struct ossup_buf b = OSSUP_BUF_INIT;
	struct ossup_query_kv qv[] = {
		{ "prefix", "a b/中文/" },
		{ "delimiter", "/" },
		{ "list-type", "2" },
		{ "uploads", "" },
	};

	assert(ossup_uri_escape(&b, "dir/hello world+1.txt", false) == OSSUP_OK);
	assert(strcmp(b.data, "dir/hello%20world%2B1.txt") == 0);

	assert(ossup_build_canonical_query(&b, qv, 4) == OSSUP_OK);
	assert(strcmp(b.data,
		      "delimiter=%2F&list-type=2&prefix=a%20b%2F%E4%B8%AD%E6%96%87%2F&uploads")
	       == 0);

	ossup_buf_free(&b);
}

static void test_v4_sign_header_and_query(void)
{
	/* Fixed UTC timestamp: 2026-03-28 10:10:48Z */
	const time_t fixed_ts = 1774692648;
	char date[32], auth[256], auth2[256], url[1024];

	const char *prefix =
		"OSS4-HMAC-SHA256 Credential=LTAI5tTESTAK/20260328/cn-hangzhou/oss/aliyun_v4_request,Signature=";
	size_t plen = strlen(prefix);

	assert(ossup_sign_v4_header("LTAI5tTESTAK", "test-secret-key",
				    "cn-hangzhou", "GET", "demo-bucket", NULL,
				    "delimiter=%2F&list-type=2", fixed_ts,
				    date, sizeof(date), auth, sizeof(auth))
	       == OSSUP_OK);
	assert(strcmp(date, "20260328T101048Z") == 0);
	assert(strncmp(auth, prefix, plen) == 0);
	assert(strlen(auth) == plen + 64);

	/* Deterministic signing for identical inputs; different secret changes sig. */
	assert(ossup_sign_v4_header("LTAI5tTESTAK", "other-secret",
				    "cn-hangzhou", "GET", "demo-bucket", NULL,
				    "delimiter=%2F&list-type=2", fixed_ts,
				    date, sizeof(date), auth2, sizeof(auth2))
	       == OSSUP_OK);
	assert(strcmp(auth, auth2) != 0);

	assert(ossup_sign_v4_query("LTAI5tTESTAK", "test-secret-key",
				   "cn-hangzhou", "oss-cn-hangzhou.aliyuncs.com",
				   "GET", "demo-bucket", "a b/video.mp4",
				   fixed_ts, 3600, url, sizeof(url))
	       == OSSUP_OK);
	assert(strncmp(url, "https://demo-bucket.oss-cn-hangzhou.aliyuncs.com/a%20b/video.mp4?",
		       65) == 0);
	assert(strstr(url, "x-oss-expires=3600") != NULL);
	assert(strstr(url, "x-oss-signature-version=OSS4-HMAC-SHA256") != NULL);
	assert(strstr(url, "&x-oss-signature=") != NULL);

	/* Expires outside 1..604800 must be rejected. */
	assert(ossup_sign_v4_query("AK", "SK", "cn-hangzhou",
				   "oss-cn-hangzhou.aliyuncs.com", "GET",
				   "b", "k", fixed_ts, 0, url, sizeof(url))
	       == -OSSUP_EINVAL);
	assert(ossup_sign_v4_query("AK", "SK", "cn-hangzhou",
				   "oss-cn-hangzhou.aliyuncs.com", "GET",
				   "b", "k", fixed_ts, 700000, url, sizeof(url))
	       == -OSSUP_EINVAL);
}

static void test_v1_fallback_sign(void)
{
	const time_t fixed_ts = 1774692648;
	char date[48], auth[128];

	assert(ossup_sign_v1_header("AKID", "SKSEC", "GET", "bkt", "a/b.txt",
				    fixed_ts, date, sizeof(date),
				    auth, sizeof(auth)) == OSSUP_OK);
	assert(strcmp(date, "Sat, 28 Mar 2026 10:10:48 GMT") == 0);
	assert(strncmp(auth, "OSS AKID:", 9) == 0);
	assert(strlen(auth) == 9 + 28);
}

static void test_parse_buckets_xml(void)
{
	static const char xml[] =
		"<?xml version=\"1.0\" encoding=\"UTF-8\"?>"
		"<ListAllMyBucketsResult>"
		"  <IsTruncated>true</IsTruncated>"
		"  <NextMarker>b-next</NextMarker>"
		"  <Buckets>"
		"    <Bucket>"
		"      <CreationDate>2025-01-01T00:00:00.000Z</CreationDate>"
		"      <Name>media-prod</Name>"
		"      <Location>oss-cn-hangzhou</Location>"
		"      <IntranetEndpoint>oss-cn-hangzhou-internal.aliyuncs.com</IntranetEndpoint>"
		"      <StorageClass>Standard</StorageClass>"
		"      <ExtranetEndpoint>oss-cn-hangzhou.aliyuncs.com</ExtranetEndpoint>"
		"    </Bucket>"
		"    <Bucket>"
		"      <Name>cold-archive</Name>"
		"      <Location>oss-ap-southeast-1</Location>"
		"      <StorageClass>Archive</StorageClass>"
		"      <ExtranetEndpoint>oss-ap-southeast-1.aliyuncs.com</ExtranetEndpoint>"
		"    </Bucket>"
		"  </Buckets>"
		"</ListAllMyBucketsResult>";
	struct ossup_bucket_list list;

	assert(ossup_parse_buckets_xml(xml, strlen(xml), &list) == OSSUP_OK);
	assert(list.len == 2);
	assert(list.truncated == true);
	assert(strcmp(list.next_marker, "b-next") == 0);
	assert(strcmp(list.items[0].name, "media-prod") == 0);
	assert(strcmp(list.items[0].location, "oss-cn-hangzhou") == 0);
	assert(strcmp(list.items[0].creation_date, "2025-01-01T00:00:00.000Z") == 0);
	assert(strcmp(list.items[1].name, "cold-archive") == 0);
	assert(strcmp(list.items[1].storage_class, "Archive") == 0);
	ossup_bucket_list_free(&list);
}

static void test_parse_objects_xml(void)
{
	static const char xml[] =
		"<?xml version=\"1.0\" encoding=\"UTF-8\"?>"
		"<ListBucketResult>"
		"  <IsTruncated>true</IsTruncated>"
		"  <NextContinuationToken>tok-42</NextContinuationToken>"
		"  <Contents>"
		"    <Key>dir/</Key>"
		"    <Size>0</Size>"
		"  </Contents>"
		"  <Contents>"
		"    <Key>dir/big&amp;4k.mkv</Key>"
		"    <LastModified>2026-12-24T20:10:00.000Z</LastModified>"
		"    <ETag>\"ABCDEF123456\"</ETag>"
		"    <Type>Normal</Type>"
		"    <Size>5368709120</Size>"
		"    <StorageClass>Standard</StorageClass>"
		"    <Owner><ID>10001</ID><DisplayName>10001</DisplayName></Owner>"
		"  </Contents>"
		"  <CommonPrefixes>"
		"    <Prefix>dir/sub/</Prefix>"
		"  </CommonPrefixes>"
		"</ListBucketResult>";
	struct ossup_object_list list;

	assert(ossup_parse_objects_xml(xml, strlen(xml), &list) == OSSUP_OK);
	assert(list.truncated == true);
	assert(strcmp(list.next_token, "tok-42") == 0);
	/* Directory placeholder "dir/" must be filtered out. */
	assert(list.len == 2);
	assert(list.items[0].is_dir == false);
	assert(strcmp(list.items[0].key, "dir/big&4k.mkv") == 0);
	assert(list.items[0].size == 5368709120ULL);
	assert(strcmp(list.items[0].storage_class, "Standard") == 0);
	assert(list.items[1].is_dir == true);
	assert(strcmp(list.items[1].key, "dir/sub/") == 0);
	ossup_object_list_free(&list);

	/* Malformed XML must fail cleanly with zero leaks. */
	assert(ossup_parse_objects_xml("<ListBucketResult><broken", 25, &list)
	       == -OSSUP_EPARSE);
}

static void test_parse_error_xml(void)
{
	static const char xml[] =
		"<Error><Code>AccessDenied</Code>"
		"<Message>You have no right to access this object.</Message></Error>";
	char err[256];

	ossup_parse_error_xml(xml, strlen(xml), err, sizeof(err));
	assert(strcmp(err,
		      "AccessDenied: You have no right to access this object.")
	       == 0);
}

int main(void)
{
	printf("Running libossup Phase 2 tests...\n");
	RUN_TEST(test_uri_escape_and_query);
	RUN_TEST(test_v4_sign_header_and_query);
	RUN_TEST(test_v1_fallback_sign);
	RUN_TEST(test_parse_buckets_xml);
	RUN_TEST(test_parse_objects_xml);
	RUN_TEST(test_parse_error_xml);
	printf("All %d Phase 2 tests passed.\n", tests_run);
	return 0;
}
