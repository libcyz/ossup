/* SPDX-License-Identifier: Apache-2.0 */
#include "internal/buf.h"
#include "internal/client.h"
#include "ossup.h"
#include "yxml.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define YXML_STACK_SIZE 4096

static int grow_array(void **items, size_t *cap, size_t len, size_t elem_size)
{
	size_t next;
	void *p;

	if (len < *cap)
		return OSSUP_OK;
	next = *cap ? (*cap * 2) : 32;
	if (next > SIZE_MAX / elem_size)
		return -OSSUP_ENOMEM;
	p = realloc(*items, next * elem_size);
	if (!p)
		return -OSSUP_ENOMEM;
	*items = p;
	*cap = next;
	return OSSUP_OK;
}

static char *dup_str(const char *s, size_t len)
{
	char *p = malloc(len + 1);

	if (!p)
		return NULL;
	memcpy(p, s, len);
	p[len] = '\0';
	return p;
}

void ossup_bucket_list_free(struct ossup_bucket_list *list)
{
	if (!list)
		return;
	free(list->items);
	memset(list, 0, sizeof(*list));
}

void ossup_object_list_free(struct ossup_object_list *list)
{
	size_t i;

	if (!list)
		return;
	for (i = 0; i < list->len; i++)
		free(list->items[i].key);
	free(list->items);
	memset(list, 0, sizeof(*list));
}

/* Extract <Code> and <Message> from an OSS XML error response without malloc. */
void ossup_parse_error_xml(const char *xml, size_t len, char *out, size_t cap)
{
	char ybuf[YXML_STACK_SIZE];
	yxml_t x;
	char code[96] = { 0 }, msg[320] = { 0 };
	char *cur = NULL;
	size_t cur_len = 0, cur_cap = 0, i;

	if (!out || !cap)
		return;
	out[0] = '\0';
	if (!xml || !len)
		return;

	yxml_init(&x, ybuf, sizeof(ybuf));
	for (i = 0; i < len; i++) {
		yxml_ret_t r = yxml_parse(&x, xml[i]);
		if (r < 0)
			return;
		if (r == YXML_ELEMSTART) {
			if (strcmp(x.elem, "Code") == 0) {
				cur = code;
				cur_cap = sizeof(code) - 1;
				cur_len = 0;
			} else if (strcmp(x.elem, "Message") == 0) {
				cur = msg;
				cur_cap = sizeof(msg) - 1;
				cur_len = 0;
			} else {
				cur = NULL;
			}
		} else if (r == YXML_CONTENT && cur) {
			const char *p;
			for (p = x.data; *p && cur_len < cur_cap; p++)
				cur[cur_len++] = *p;
			cur[cur_len] = '\0';
		} else if (r == YXML_ELEMEND) {
			cur = NULL;
		}
	}

	if (code[0] && msg[0])
		snprintf(out, cap, "%s: %s", code, msg);
	else if (code[0])
		ossup_strlcpy(out, code, cap);
	else if (msg[0])
		ossup_strlcpy(out, msg, cap);
}

/*
 * Stream-parse OSS ListBuckets XML using a 4 KB stack yxml state machine.
 * Depth tracking safely ignores unknown sibling/nested tags (e.g. Comment).
 */
int ossup_parse_buckets_xml(const char *xml, size_t len,
			    struct ossup_bucket_list *out)
{
	char ybuf[YXML_STACK_SIZE];
	yxml_t x;
	struct ossup_buf txt = OSSUP_BUF_INIT;
	struct ossup_bucket cur;
	char tag[48] = { 0 };
	bool in_bucket = false;
	int depth = 0, ret = OSSUP_OK;
	size_t i;

	if (!xml || !out)
		return -OSSUP_EINVAL;

	memset(out, 0, sizeof(*out));
	memset(&cur, 0, sizeof(cur));
	yxml_init(&x, ybuf, sizeof(ybuf));

	for (i = 0; i < len; i++) {
		yxml_ret_t r = yxml_parse(&x, xml[i]);
		if (r < 0) {
			ret = -OSSUP_EPARSE;
			goto out_free;
		}
		if (r == YXML_ELEMSTART) {
			depth++;
			ossup_strlcpy(tag, x.elem, sizeof(tag));
			ossup_buf_reset(&txt);
			if (depth == 3 && strcmp(tag, "Bucket") == 0) {
				memset(&cur, 0, sizeof(cur));
				in_bucket = true;
			}
		} else if (r == YXML_CONTENT) {
			ret = ossup_buf_append_str(&txt, x.data);
			if (ret < 0)
				goto out_free;
		} else if (r == YXML_ELEMEND) {
			const char *v = txt.data ? txt.data : "";

			if (in_bucket && depth == 4) {
				if (strcmp(tag, "Name") == 0)
					ossup_strlcpy(cur.name, v, sizeof(cur.name));
				else if (strcmp(tag, "Location") == 0)
					ossup_strlcpy(cur.location, v, sizeof(cur.location));
				else if (strcmp(tag, "StorageClass") == 0)
					ossup_strlcpy(cur.storage_class, v, sizeof(cur.storage_class));
				else if (strcmp(tag, "ExtranetEndpoint") == 0)
					ossup_strlcpy(cur.extranet_endpoint, v,
						      sizeof(cur.extranet_endpoint));
				else if (strcmp(tag, "CreationDate") == 0)
					ossup_strlcpy(cur.creation_date, v,
						      sizeof(cur.creation_date));
			} else if (in_bucket && depth == 3) {
				if (cur.name[0]) {
					ret = grow_array((void **)&out->items, &out->cap,
							 out->len, sizeof(*out->items));
					if (ret < 0)
						goto out_free;
					out->items[out->len++] = cur;
				}
				in_bucket = false;
				memset(&cur, 0, sizeof(cur));
			} else if (depth == 2) {
				if (strcmp(tag, "IsTruncated") == 0)
					out->truncated = strcmp(v, "true") == 0;
				else if (strcmp(tag, "NextMarker") == 0)
					ossup_strlcpy(out->next_marker, v,
						      sizeof(out->next_marker));
			}
			depth--;
			tag[0] = '\0';
		}
	}

	if (yxml_eof(&x) < 0)
		ret = -OSSUP_EPARSE;

out_free:
	ossup_buf_free(&txt);
	if (ret < 0)
		ossup_bucket_list_free(out);
	return ret;
}

static int push_object(struct ossup_object_list *list,
		       const struct ossup_object *obj)
{
	int ret = grow_array((void **)&list->items, &list->cap,
			     list->len, sizeof(*list->items));
	if (ret < 0)
		return ret;
	list->items[list->len++] = *obj;
	return OSSUP_OK;
}

/*
 * Stream-parse OSS ListObjectsV2 XML. Folders come from <CommonPrefixes>
 * and files from <Contents>; trailing-'/' directory placeholders in <Contents>
 * are skipped so directories never appear twice.
 */
int ossup_parse_objects_xml(const char *xml, size_t len,
			    struct ossup_object_list *out)
{
	enum scope { SCOPE_ROOT, SCOPE_CONTENT, SCOPE_PREFIX };
	char ybuf[YXML_STACK_SIZE];
	yxml_t x;
	struct ossup_buf txt = OSSUP_BUF_INIT;
	struct ossup_object cur;
	enum scope sc = SCOPE_ROOT;
	char tag[48] = { 0 };
	int depth = 0, ret = OSSUP_OK;
	size_t i;

	if (!xml || !out)
		return -OSSUP_EINVAL;

	memset(out, 0, sizeof(*out));
	memset(&cur, 0, sizeof(cur));
	yxml_init(&x, ybuf, sizeof(ybuf));

	for (i = 0; i < len; i++) {
		yxml_ret_t r = yxml_parse(&x, xml[i]);
		if (r < 0) {
			ret = -OSSUP_EPARSE;
			goto out_free;
		}
		if (r == YXML_ELEMSTART) {
			depth++;
			ossup_strlcpy(tag, x.elem, sizeof(tag));
			ossup_buf_reset(&txt);
			if (depth == 2 && strcmp(tag, "Contents") == 0) {
				free(cur.key);
				memset(&cur, 0, sizeof(cur));
				sc = SCOPE_CONTENT;
			} else if (depth == 2 && strcmp(tag, "CommonPrefixes") == 0) {
				sc = SCOPE_PREFIX;
			}
		} else if (r == YXML_CONTENT) {
			ret = ossup_buf_append_str(&txt, x.data);
			if (ret < 0)
				goto out_free;
		} else if (r == YXML_ELEMEND) {
			const char *v = txt.data ? txt.data : "";

			if (sc == SCOPE_CONTENT && depth == 3) {
				if (strcmp(tag, "Key") == 0) {
					free(cur.key);
					cur.key = dup_str(v, txt.len);
					if (!cur.key) {
						ret = -OSSUP_ENOMEM;
						goto out_free;
					}
				} else if (strcmp(tag, "Size") == 0) {
					cur.size = strtoull(v, NULL, 10);
				} else if (strcmp(tag, "LastModified") == 0) {
					ossup_strlcpy(cur.modified, v,
						      sizeof(cur.modified));
				} else if (strcmp(tag, "StorageClass") == 0) {
					ossup_strlcpy(cur.storage_class, v,
						      sizeof(cur.storage_class));
				}
			} else if (sc == SCOPE_CONTENT && depth == 2) {
				size_t klen = cur.key ? strlen(cur.key) : 0;
				if (klen > 0 && cur.key[klen - 1] != '/') {
					ret = push_object(out, &cur);
					if (ret < 0)
						goto out_free;
					memset(&cur, 0, sizeof(cur));
				} else {
					free(cur.key);
					memset(&cur, 0, sizeof(cur));
				}
				sc = SCOPE_ROOT;
			} else if (sc == SCOPE_PREFIX && depth == 3) {
				if (strcmp(tag, "Prefix") == 0 && txt.len > 0) {
					struct ossup_object dir = { 0 };
					dir.key = dup_str(v, txt.len);
					if (!dir.key) {
						ret = -OSSUP_ENOMEM;
						goto out_free;
					}
					dir.is_dir = true;
					ret = push_object(out, &dir);
					if (ret < 0) {
						free(dir.key);
						goto out_free;
					}
				}
			} else if (sc == SCOPE_PREFIX && depth == 2) {
				sc = SCOPE_ROOT;
			} else if (sc == SCOPE_ROOT && depth == 2) {
				if (strcmp(tag, "IsTruncated") == 0)
					out->truncated = strcmp(v, "true") == 0;
				else if (strcmp(tag, "NextContinuationToken") == 0)
					ossup_strlcpy(out->next_token, v,
						      sizeof(out->next_token));
			}
			depth--;
			tag[0] = '\0';
		}
	}

	if (yxml_eof(&x) < 0)
		ret = -OSSUP_EPARSE;

out_free:
	free(cur.key);
	ossup_buf_free(&txt);
	if (ret < 0)
		ossup_object_list_free(out);
	return ret;
}

int ossup_list_buckets(struct ossup_client *c, const char *marker,
		       uint32_t max_keys, struct ossup_bucket_list *out)
{
	struct ossup_query_kv qv[2];
	struct ossup_http_req req = { 0 };
	struct ossup_http_resp resp;
	char max_s[16];
	size_t qlen = 0;
	int ret;

	if (!c || !out)
		return -OSSUP_EINVAL;

	if (max_keys > 0) {
		snprintf(max_s, sizeof(max_s), "%u",
			 max_keys > 1000 ? 1000 : max_keys);
		qv[qlen++] = (struct ossup_query_kv){ "max-keys", max_s };
	}
	if (marker && marker[0])
		qv[qlen++] = (struct ossup_query_kv){ "marker", marker };

	req.method = "GET";
	req.query = qv;
	req.query_len = qlen;

	ret = ossup_http_do(c, &req, &resp);
	if (ret < 0)
		return ret;
	return ossup_parse_buckets_xml(resp.body, resp.body_len, out);
}

int ossup_list_objects(struct ossup_client *c, const char *bucket,
		       const char *prefix, const char *token,
		       uint32_t max_keys, struct ossup_object_list *out)
{
	struct ossup_query_kv qv[5];
	struct ossup_http_req req = { 0 };
	struct ossup_http_resp resp;
	char max_s[16];
	size_t qlen = 0;
	int ret;

	if (!c || !bucket || !bucket[0] || !out)
		return -OSSUP_EINVAL;

	qv[qlen++] = (struct ossup_query_kv){ "delimiter", "/" };
	qv[qlen++] = (struct ossup_query_kv){ "list-type", "2" };
	if (max_keys > 0) {
		snprintf(max_s, sizeof(max_s), "%u",
			 max_keys > 1000 ? 1000 : max_keys);
		qv[qlen++] = (struct ossup_query_kv){ "max-keys", max_s };
	}
	if (prefix && prefix[0])
		qv[qlen++] = (struct ossup_query_kv){ "prefix", prefix };
	if (token && token[0])
		qv[qlen++] = (struct ossup_query_kv){ "continuation-token", token };

	req.method = "GET";
	req.bucket = bucket;
	req.query = qv;
	req.query_len = qlen;

	ret = ossup_http_do(c, &req, &resp);
	if (ret < 0)
		return ret;
	return ossup_parse_objects_xml(resp.body, resp.body_len, out);
}
