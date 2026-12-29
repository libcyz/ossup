/* SPDX-License-Identifier: Apache-2.0 */
#include "cJSON.h"
#include "internal/buf.h"
#include "internal/pal.h"
#include "ossup.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CFG_DEFAULT_JOBS      5U
#define CFG_DEFAULT_PARALLEL  8U
#define CFG_DEFAULT_PART_MB   16U
#define CFG_DEFAULT_MAX_TASKS 3U

void ossup_cfg_init(struct ossup_cfg *cfg)
{
	if (!cfg)
		return;
	memset(cfg, 0, sizeof(*cfg));
	cfg->jobs = CFG_DEFAULT_JOBS;
	cfg->parallel = CFG_DEFAULT_PARALLEL;
	cfg->part_size_mb = CFG_DEFAULT_PART_MB;
	cfg->max_tasks = CFG_DEFAULT_MAX_TASKS;
	cfg->direct = true;
}

void ossup_cfg_free(struct ossup_cfg *cfg)
{
	if (!cfg)
		return;
	free(cfg->accounts);
	cfg->accounts = NULL;
	cfg->account_count = 0;
}

int ossup_cfg_default_path(char *out, size_t cap)
{
	char dir[768];
	int ret, n;

	if (!out || cap < 2)
		return -OSSUP_EINVAL;

	ret = ossup_pal_config_dir(dir, sizeof(dir));
	if (ret < 0)
		return ret;

	n = snprintf(out, cap, "%s%cconfig.json", dir, OSSUP_PATH_SEP);
	if (n < 0 || (size_t)n >= cap)
		return -OSSUP_ENOSPC;
	return OSSUP_OK;
}

static void json_copy_str(const cJSON *obj, const char *key,
			  char *dst, size_t cap)
{
	const cJSON *v = cJSON_GetObjectItemCaseSensitive(obj, key);

	if (cJSON_IsString(v) && v->valuestring)
		ossup_strlcpy(dst, v->valuestring, cap);
}

static void json_decode_secret(const cJSON *obj, const char *key,
			       char *dst, size_t cap)
{
	const cJSON *v = cJSON_GetObjectItemCaseSensitive(obj, key);
	size_t out_len = 0;

	if (!cJSON_IsString(v) || !v->valuestring || cap < 2) {
		if (cap)
			dst[0] = '\0';
		return;
	}

	/* Corrupt base64 falls back to empty string instead of blocking boot. */
	if (ossup_b64_decode(v->valuestring, strlen(v->valuestring),
			     (uint8_t *)dst, cap - 1, &out_len) < 0) {
		dst[0] = '\0';
		return;
	}
	dst[out_len] = '\0';
}

static uint32_t json_get_u32(const cJSON *obj, const char *key, uint32_t def)
{
	const cJSON *v = cJSON_GetObjectItemCaseSensitive(obj, key);

	if (!cJSON_IsNumber(v) || v->valuedouble <= 0.0)
		return def;
	return (uint32_t)v->valuedouble;
}

static bool json_get_bool(const cJSON *obj, const char *key, bool def)
{
	const cJSON *v = cJSON_GetObjectItemCaseSensitive(obj, key);

	if (!cJSON_IsBool(v))
		return def;
	return cJSON_IsTrue(v);
}

static int parse_accounts(const cJSON *root, struct ossup_cfg *out)
{
	const cJSON *arr = cJSON_GetObjectItemCaseSensitive(root, "accounts");
	const cJSON *it;
	size_t n = 0, i = 0;

	if (!cJSON_IsArray(arr))
		return OSSUP_OK;

	cJSON_ArrayForEach(it, arr) {
		if (cJSON_IsObject(it))
			n++;
	}
	if (!n)
		return OSSUP_OK;

	out->accounts = calloc(n, sizeof(*out->accounts));
	if (!out->accounts)
		return -OSSUP_ENOMEM;

	cJSON_ArrayForEach(it, arr) {
		char raw_ep[128] = { 0 };
		if (!cJSON_IsObject(it))
			continue;
		json_copy_str(it, "name", out->accounts[i].name,
			      sizeof(out->accounts[i].name));
		json_copy_str(it, "accessKeyId", out->accounts[i].access_key_id,
			      sizeof(out->accounts[i].access_key_id));
		json_decode_secret(it, "accessKeySecretEnc",
				   out->accounts[i].access_key_secret,
				   sizeof(out->accounts[i].access_key_secret));
		json_copy_str(it, "endpoint", raw_ep, sizeof(raw_ep));
		ossup_normalize_endpoint(raw_ep, out->accounts[i].endpoint,
					 sizeof(out->accounts[i].endpoint));
		i++;
	}

	out->account_count = i;
	return OSSUP_OK;
}

/*
 * Load camelCase config.json compatible with the existing ossup Tauri store.
 * Missing files succeed with defaults populated.
 */
int ossup_cfg_load(const char *path, struct ossup_cfg *out)
{
	struct ossup_buf raw = OSSUP_BUF_INIT;
	char raw_ep[128] = { 0 };
	cJSON *root = NULL;
	int ret;

	if (!path || !out)
		return -OSSUP_EINVAL;

	ossup_cfg_init(out);
	ret = ossup_pal_read_file(path, &raw);
	if (ret == -OSSUP_ENOENT) {
		ret = OSSUP_OK;
		goto out_buf;
	}
	if (ret < 0)
		goto out_buf;

	root = cJSON_ParseWithLength(raw.data ? raw.data : "", raw.len);
	if (!root || !cJSON_IsObject(root)) {
		ret = -OSSUP_EPARSE;
		goto out_json;
	}

	json_copy_str(root, "accessKeyId", out->access_key_id,
		      sizeof(out->access_key_id));
	json_decode_secret(root, "accessKeySecretEnc", out->access_key_secret,
			   sizeof(out->access_key_secret));
	json_copy_str(root, "endpoint", raw_ep, sizeof(raw_ep));
	ossup_normalize_endpoint(raw_ep, out->endpoint, sizeof(out->endpoint));
	json_copy_str(root, "bucket", out->bucket, sizeof(out->bucket));
	json_copy_str(root, "prefix", out->prefix, sizeof(out->prefix));
	json_copy_str(root, "ossutilPath", out->ossutil_path,
		      sizeof(out->ossutil_path));

	out->remember = json_get_bool(root, "remember", false);
	out->cli_creds = json_get_bool(root, "cliCreds", false);
	out->direct = json_get_bool(root, "direct", true);
	out->jobs = json_get_u32(root, "jobs", CFG_DEFAULT_JOBS);
	out->parallel = json_get_u32(root, "parallel", CFG_DEFAULT_PARALLEL);
	out->part_size_mb = json_get_u32(root, "partSizeMb", CFG_DEFAULT_PART_MB);
	out->max_tasks = json_get_u32(root, "maxTasks", CFG_DEFAULT_MAX_TASKS);

	ret = parse_accounts(root, out);

out_json:
	cJSON_Delete(root);
out_buf:
	ossup_buf_free(&raw);
	if (ret < 0)
		ossup_cfg_free(out);
	return ret;
}

static int ensure_parent_dir(const char *path)
{
	char dir[1024];
	const char *sep = NULL, *p;
	size_t len;

	for (p = path; *p; p++) {
		if (*p == '/' || *p == '\\')
			sep = p;
	}
	if (!sep || sep == path)
		return OSSUP_OK;

	len = (size_t)(sep - path);
	if (len >= sizeof(dir))
		return -OSSUP_ENOSPC;
	memcpy(dir, path, len);
	dir[len] = '\0';
	return ossup_pal_mkdir_p(dir);
}

static int add_b64_secret(cJSON *obj, const char *key, const char *secret)
{
	char enc[256];
	size_t slen = strlen(secret);
	int ret;

	ret = ossup_b64_encode((const uint8_t *)secret, slen,
			       enc, sizeof(enc), NULL);
	if (ret < 0)
		return ret;
	return cJSON_AddStringToObject(obj, key, enc) ? OSSUP_OK : -OSSUP_ENOMEM;
}

/*
 * Persist config to disk with 0600 permissions, creating parent directories
 * as needed and encoding secrets in base64 for on-disk obfuscation.
 */
int ossup_cfg_save(const char *path, const struct ossup_cfg *cfg)
{
	cJSON *root = NULL, *accts = NULL;
	char *json = NULL;
	size_t i;
	int ret = OSSUP_OK;

	if (!path || !cfg)
		return -OSSUP_EINVAL;

	ret = ensure_parent_dir(path);
	if (ret < 0)
		return ret;

	root = cJSON_CreateObject();
	if (!root)
		return -OSSUP_ENOMEM;

	if (!cJSON_AddStringToObject(root, "accessKeyId", cfg->access_key_id) ||
	    add_b64_secret(root, "accessKeySecretEnc", cfg->access_key_secret) < 0 ||
	    !cJSON_AddStringToObject(root, "endpoint", cfg->endpoint) ||
	    !cJSON_AddStringToObject(root, "bucket", cfg->bucket) ||
	    !cJSON_AddStringToObject(root, "prefix", cfg->prefix) ||
	    !cJSON_AddBoolToObject(root, "remember", cfg->remember) ||
	    !cJSON_AddNumberToObject(root, "jobs", (double)cfg->jobs) ||
	    !cJSON_AddNumberToObject(root, "parallel", (double)cfg->parallel) ||
	    !cJSON_AddNumberToObject(root, "partSizeMb", (double)cfg->part_size_mb) ||
	    !cJSON_AddStringToObject(root, "ossutilPath", cfg->ossutil_path) ||
	    !cJSON_AddBoolToObject(root, "cliCreds", cfg->cli_creds) ||
	    !cJSON_AddNumberToObject(root, "maxTasks", (double)cfg->max_tasks) ||
	    !cJSON_AddBoolToObject(root, "direct", cfg->direct)) {
		ret = -OSSUP_ENOMEM;
		goto out_root;
	}

	accts = cJSON_AddArrayToObject(root, "accounts");
	if (!accts) {
		ret = -OSSUP_ENOMEM;
		goto out_root;
	}

	for (i = 0; i < cfg->account_count; i++) {
		const struct ossup_account *a = &cfg->accounts[i];
		cJSON *item = cJSON_CreateObject();
		if (!item) {
			ret = -OSSUP_ENOMEM;
			goto out_root;
		}
		if (!cJSON_AddStringToObject(item, "name", a->name) ||
		    !cJSON_AddStringToObject(item, "accessKeyId", a->access_key_id) ||
		    add_b64_secret(item, "accessKeySecretEnc", a->access_key_secret) < 0 ||
		    !cJSON_AddStringToObject(item, "endpoint", a->endpoint)) {
			cJSON_Delete(item);
			ret = -OSSUP_ENOMEM;
			goto out_root;
		}
		cJSON_AddItemToArray(accts, item);
	}

	json = cJSON_Print(root);
	if (!json) {
		ret = -OSSUP_ENOMEM;
		goto out_root;
	}

	ret = ossup_pal_write_file_0600(path, json, strlen(json));

	cJSON_free(json);
out_root:
	cJSON_Delete(root);
	return ret;
}

/* Update existing account with the same AccessKey ID, or append a new entry. */
int ossup_cfg_upsert_account(struct ossup_cfg *cfg,
			     const struct ossup_account *acct)
{
	struct ossup_account *grown;
	size_t i;

	if (!cfg || !acct || !acct->access_key_id[0])
		return -OSSUP_EINVAL;

	for (i = 0; i < cfg->account_count; i++) {
		if (strcmp(cfg->accounts[i].access_key_id,
			   acct->access_key_id) == 0) {
			cfg->accounts[i] = *acct;
			return OSSUP_OK;
		}
	}

	grown = realloc(cfg->accounts,
			(cfg->account_count + 1) * sizeof(*grown));
	if (!grown)
		return -OSSUP_ENOMEM;

	grown[cfg->account_count] = *acct;
	cfg->accounts = grown;
	cfg->account_count++;
	return OSSUP_OK;
}
