/* SPDX-License-Identifier: Apache-2.0 */
#include "ossup.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void usage(const char *prog)
{
	fprintf(stderr,
		"usage:\n"
		"  %s cfg path\n"
		"  %s cfg show [file]\n"
		"  %s region <endpoint>\n"
		"  %s b64 enc|dec <text>\n"
		"  %s ls [oss://bucket/[prefix]]\n"
		"  %s presign oss://bucket/key [expires_sec]\n",
		prog, prog, prog, prog, prog, prog);
}

static int parse_oss_uri(const char *uri, char *bucket, size_t bcap,
			 char *key, size_t kcap)
{
	const char *p = uri, *slash;
	size_t blen;

	bucket[0] = '\0';
	key[0] = '\0';
	if (!p || !p[0])
		return OSSUP_OK;
	if (strncmp(p, "oss://", 6) == 0)
		p += 6;

	slash = strchr(p, '/');
	blen = slash ? (size_t)(slash - p) : strlen(p);
	if (blen >= bcap)
		return -OSSUP_ENOSPC;
	memcpy(bucket, p, blen);
	bucket[blen] = '\0';

	if (slash && slash[1])
		snprintf(key, kcap, "%s", slash + 1);
	return OSSUP_OK;
}

static int load_default_client(struct ossup_cfg *cfg,
			       struct ossup_client **out_client)
{
	char path[1024];
	int ret;

	ret = ossup_cfg_default_path(path, sizeof(path));
	if (ret < 0)
		return ret;
	ret = ossup_cfg_load(path, cfg);
	if (ret < 0)
		return ret;

	*out_client = ossup_client_create(cfg);
	if (!*out_client) {
		ossup_cfg_free(cfg);
		return -OSSUP_ENOMEM;
	}
	return OSSUP_OK;
}

static int cmd_cfg(int argc, char **argv)
{
	char path[1024];
	struct ossup_cfg cfg;
	int ret;

	if (argc < 1)
		return -OSSUP_EINVAL;

	if (strcmp(argv[0], "path") == 0) {
		ret = ossup_cfg_default_path(path, sizeof(path));
		if (ret < 0)
			return ret;
		printf("%s\n", path);
		return OSSUP_OK;
	}

	if (strcmp(argv[0], "show") != 0)
		return -OSSUP_EINVAL;

	if (argc >= 2) {
		snprintf(path, sizeof(path), "%s", argv[1]);
	} else {
		ret = ossup_cfg_default_path(path, sizeof(path));
		if (ret < 0)
			return ret;
	}

	ret = ossup_cfg_load(path, &cfg);
	if (ret < 0)
		return ret;

	printf("path:      %s\n"
	       "endpoint:  %s\n"
	       "bucket:    %s\n"
	       "jobs:      %u\n"
	       "parallel:  %u\n"
	       "part_mb:   %u\n"
	       "max_tasks: %u\n"
	       "direct:    %s\n"
	       "accounts:  %zu\n",
	       path,
	       cfg.endpoint[0] ? cfg.endpoint : "(none)",
	       cfg.bucket[0] ? cfg.bucket : "(none)",
	       cfg.jobs, cfg.parallel, cfg.part_size_mb, cfg.max_tasks,
	       cfg.direct ? "true" : "false", cfg.account_count);

	ossup_cfg_free(&cfg);
	return OSSUP_OK;
}

static int cmd_region(int argc, char **argv)
{
	char region[64];
	int ret;

	if (argc < 1)
		return -OSSUP_EINVAL;
	ret = ossup_region_from_endpoint(argv[0], region, sizeof(region));
	if (ret < 0)
		return ret;
	printf("%s\n", region);
	return OSSUP_OK;
}

static int cmd_b64(int argc, char **argv)
{
	char out[1024];
	size_t out_len = 0;
	int ret;

	if (argc < 2)
		return -OSSUP_EINVAL;
	if (strcmp(argv[0], "enc") == 0) {
		ret = ossup_b64_encode((const uint8_t *)argv[1],
				       strlen(argv[1]), out, sizeof(out),
				       &out_len);
	} else if (strcmp(argv[0], "dec") == 0) {
		ret = ossup_b64_decode(argv[1], strlen(argv[1]),
				       (uint8_t *)out, sizeof(out) - 1,
				       &out_len);
		if (ret == OSSUP_OK)
			out[out_len] = '\0';
	} else {
		return -OSSUP_EINVAL;
	}
	if (ret < 0)
		return ret;
	printf("%s\n", out);
	return OSSUP_OK;
}

static int cmd_ls(int argc, char **argv)
{
	struct ossup_cfg cfg;
	struct ossup_client *client = NULL;
	char bucket[128] = { 0 }, prefix[512] = { 0 };
	size_t i;
	int ret;

	if (argc >= 1) {
		ret = parse_oss_uri(argv[0], bucket, sizeof(bucket),
				    prefix, sizeof(prefix));
		if (ret < 0)
			return ret;
	}

	ret = load_default_client(&cfg, &client);
	if (ret < 0)
		return ret;

	if (!bucket[0]) {
		struct ossup_bucket_list list;
		ret = ossup_list_buckets(client, NULL, 1000, &list);
		if (ret < 0) {
			fprintf(stderr, "server: %s\n",
				ossup_client_last_error(client));
			goto out;
		}
		for (i = 0; i < list.len; i++) {
			printf("%-32s  %-18s  %s\n", list.items[i].name,
			       list.items[i].location,
			       list.items[i].storage_class);
		}
		ossup_bucket_list_free(&list);
	} else {
		struct ossup_object_list list;
		ret = ossup_list_objects(client, bucket, prefix, NULL,
					 500, &list);
		if (ret < 0) {
			fprintf(stderr, "server: %s\n",
				ossup_client_last_error(client));
			goto out;
		}
		for (i = 0; i < list.len; i++) {
			const struct ossup_object *o = &list.items[i];
			if (o->is_dir)
				printf("DIR   %12s  %s\n", "-", o->key);
			else
				printf("FILE  %12llu  %s\n",
				       (unsigned long long)o->size, o->key);
		}
		ossup_object_list_free(&list);
	}

out:
	ossup_client_destroy(client);
	ossup_cfg_free(&cfg);
	return ret;
}

static int cmd_presign(int argc, char **argv)
{
	struct ossup_cfg cfg;
	struct ossup_client *client = NULL;
	char bucket[128], key[512], url[2048];
	uint32_t expires = 3600;
	int ret;

	if (argc < 1)
		return -OSSUP_EINVAL;
	if (argc >= 2)
		expires = (uint32_t)strtoul(argv[1], NULL, 10);

	ret = parse_oss_uri(argv[0], bucket, sizeof(bucket), key, sizeof(key));
	if (ret < 0)
		return ret;

	ret = load_default_client(&cfg, &client);
	if (ret < 0)
		return ret;

	ret = ossup_presign_url(client, bucket, key, expires, url, sizeof(url));
	if (ret == OSSUP_OK)
		printf("%s\n", url);

	ossup_client_destroy(client);
	ossup_cfg_free(&cfg);
	return ret;
}

int main(int argc, char **argv)
{
	int ret;

	if (argc < 2) {
		usage(argv[0]);
		return 1;
	}

	if (strcmp(argv[1], "cfg") == 0)
		ret = cmd_cfg(argc - 2, argv + 2);
	else if (strcmp(argv[1], "region") == 0)
		ret = cmd_region(argc - 2, argv + 2);
	else if (strcmp(argv[1], "b64") == 0)
		ret = cmd_b64(argc - 2, argv + 2);
	else if (strcmp(argv[1], "ls") == 0)
		ret = cmd_ls(argc - 2, argv + 2);
	else if (strcmp(argv[1], "presign") == 0)
		ret = cmd_presign(argc - 2, argv + 2);
	else {
		usage(argv[0]);
		return 1;
	}

	if (ret < 0) {
		fprintf(stderr, "error: %s (%d)\n", ossup_strerror(ret), ret);
		return 1;
	}
	return 0;
}
