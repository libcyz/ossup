/* SPDX-License-Identifier: Apache-2.0 */
#ifndef OSSUP_H
#define OSSUP_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/*
 * All APIs follow Linux kernel return convention:
 * 0 on success, negative -OSSUP_E* on failure.
 */
enum ossup_err {
	OSSUP_OK       = 0,
	OSSUP_EINVAL   = 1,
	OSSUP_ENOMEM   = 2,
	OSSUP_EIO      = 3,
	OSSUP_ENET     = 4,
	OSSUP_EAUTH    = 5,
	OSSUP_ENOENT   = 6,
	OSSUP_EPARSE   = 7,
	OSSUP_ERANGE   = 8,
	OSSUP_ENOSPC   = 9,
};

struct ossup_account {
	char name[64];
	char access_key_id[128];
	char access_key_secret[128];
	char endpoint[128];
};

struct ossup_cfg {
	char access_key_id[128];
	char access_key_secret[128];
	char endpoint[128];
	char bucket[128];
	char prefix[256];
	char ossutil_path[512];
	uint32_t jobs;
	uint32_t parallel;
	uint32_t part_size_mb;
	uint32_t max_tasks;
	bool remember;
	bool cli_creds;
	bool direct;
	struct ossup_account *accounts;
	size_t account_count;
};

struct ossup_bucket {
	char name[128];
	char location[64];
	char storage_class[32];
	char extranet_endpoint[128];
	char creation_date[32];
};

struct ossup_bucket_list {
	struct ossup_bucket *items;
	size_t len;
	size_t cap;
	char next_marker[256];
	bool truncated;
};

struct ossup_object {
	char *key;
	uint64_t size;
	char modified[32];
	char storage_class[32];
	bool is_dir;
};

struct ossup_object_list {
	struct ossup_object *items;
	size_t len;
	size_t cap;
	char next_token[512];
	bool truncated;
};

struct ossup_client;

const char *ossup_strerror(int err);

/* Configuration lifecycle */
void ossup_cfg_init(struct ossup_cfg *cfg);
void ossup_cfg_free(struct ossup_cfg *cfg);
int ossup_cfg_default_path(char *out, size_t cap);
int ossup_cfg_load(const char *path, struct ossup_cfg *out);
int ossup_cfg_save(const char *path, const struct ossup_cfg *cfg);
int ossup_cfg_upsert_account(struct ossup_cfg *cfg,
			     const struct ossup_account *acct);

/* Zero-allocation encoding & endpoint utilities */
int ossup_b64_encode(const uint8_t *src, size_t src_len,
		     char *dst, size_t dst_cap, size_t *out_len);
int ossup_b64_decode(const char *src, size_t src_len,
		     uint8_t *dst, size_t dst_cap, size_t *out_len);
int ossup_region_from_endpoint(const char *endpoint, char *out, size_t cap);
void ossup_normalize_endpoint(const char *raw, char *out, size_t cap);

/* Keep-Alive OSS client */
struct ossup_client *ossup_client_create(const struct ossup_cfg *cfg);
void ossup_client_destroy(struct ossup_client *c);
int ossup_client_set_proxy(struct ossup_client *c, const char *proxy_url);
int ossup_client_set_endpoint(struct ossup_client *c, const char *endpoint);
int ossup_client_set_timeout(struct ossup_client *c, uint32_t connect_sec,
			     uint32_t total_sec);
const char *ossup_client_last_error(const struct ossup_client *c);

/* OSS REST operations */
int ossup_list_buckets(struct ossup_client *c, const char *marker,
		       uint32_t max_keys, struct ossup_bucket_list *out);
void ossup_bucket_list_free(struct ossup_bucket_list *list);

int ossup_list_objects(struct ossup_client *c, const char *bucket,
		       const char *prefix, const char *token,
		       uint32_t max_keys, struct ossup_object_list *out);
void ossup_object_list_free(struct ossup_object_list *list);

int ossup_presign_url(struct ossup_client *c, const char *bucket,
		      const char *key, uint32_t expires_sec,
		      char *out_url, size_t cap);

/* Multi-format preview & remote HTTP Range ZIP inspection */
enum ossup_preview_kind {
	OSSUP_PREVIEW_BINARY   = 0,
	OSSUP_PREVIEW_TEXT     = 1,
	OSSUP_PREVIEW_CODE     = 2,
	OSSUP_PREVIEW_MARKDOWN = 3,
	OSSUP_PREVIEW_CSV      = 4,
	OSSUP_PREVIEW_IMAGE    = 5,
	OSSUP_PREVIEW_ZIP      = 6,
	OSSUP_PREVIEW_VIDEO    = 7,
	OSSUP_PREVIEW_AUDIO    = 8,
};

struct ossup_bytes {
	uint8_t *data;
	size_t len;
	uint64_t total_size;
	bool truncated;
};

struct ossup_text_chunk {
	char *data;
	size_t len;
	uint64_t offset;
	uint64_t next_offset;
	uint64_t total_size;
	bool eof;
	bool is_binary;
};

struct ossup_image_info {
	char format[16];
	uint32_t width;
	uint32_t height;
};

struct ossup_zip_entry {
	char *name;
	uint64_t comp_size;
	uint64_t uncomp_size;
	uint64_t local_hdr_off;
	uint32_t crc32;
	uint16_t method;
	uint16_t mod_time;
	uint16_t mod_date;
	bool is_dir;
};

struct ossup_zip;

enum ossup_preview_kind ossup_classify_name(const char *name);
bool ossup_sniff_image(const uint8_t *buf, size_t len,
		       struct ossup_image_info *out);
size_t ossup_utf8_safe_len(const uint8_t *buf, size_t len);
bool ossup_is_valid_utf8(const uint8_t *buf, size_t len);
bool ossup_is_binary(const uint8_t *buf, size_t len);
int ossup_text_to_utf8(const uint8_t *src, size_t len, bool truncated,
		       struct ossup_bytes *out);

int ossup_head_object(struct ossup_client *c, const char *bucket,
		      const char *key, uint64_t *out_size);
int ossup_fetch_bytes(struct ossup_client *c, const char *bucket,
		      const char *key, uint64_t offset, size_t max_bytes,
		      struct ossup_bytes *out);
int ossup_fetch_processed(struct ossup_client *c, const char *bucket,
			  const char *key, const char *x_oss_process,
			  struct ossup_bytes *out);
void ossup_bytes_free(struct ossup_bytes *b);

int ossup_preview_text(struct ossup_client *c, const char *bucket,
		       const char *key, uint64_t offset, size_t max_bytes,
		       struct ossup_text_chunk *out);
void ossup_text_chunk_free(struct ossup_text_chunk *chunk);

int ossup_zip_open(struct ossup_client *c, const char *bucket,
		   const char *key, uint64_t known_size,
		   struct ossup_zip **out);
void ossup_zip_close(struct ossup_zip *z);
uint64_t ossup_zip_archive_size(const struct ossup_zip *z);
size_t ossup_zip_entry_count(const struct ossup_zip *z);
const struct ossup_zip_entry *ossup_zip_entry_at(const struct ossup_zip *z,
						 size_t idx);
int ossup_zip_read_entry(struct ossup_client *c, const struct ossup_zip *z,
			 size_t idx, size_t max_bytes,
			 struct ossup_bytes *out);

/* Phase 4: TUN-bypass direct CONNECT tunnel & local HTTP Range stream proxy */
struct ossup_direct_tunnel;
struct ossup_stream_proxy;

int ossup_direct_start(struct ossup_direct_tunnel **out);
void ossup_direct_stop(struct ossup_direct_tunnel *t);
const char *ossup_direct_proxy_url(const struct ossup_direct_tunnel *t);
int ossup_direct_source_ip(char *out, size_t cap);

int ossup_stream_proxy_start(const struct ossup_cfg *cfg,
			     const char *upstream_proxy_url,
			     struct ossup_stream_proxy **out);
void ossup_stream_proxy_stop(struct ossup_stream_proxy *p);
int ossup_stream_proxy_set_endpoint(struct ossup_stream_proxy *p,
				    const char *endpoint);
int ossup_stream_proxy_register(struct ossup_stream_proxy *p,
				const char *bucket, const char *key,
				uint64_t known_size,
				char *out_url, size_t cap);

/* Phase 5: libmpv media player & ossutil bulk transfer scheduler */
struct ossup_media_state {
	double time_pos;
	double duration;
	double volume;
	uint32_t video_w;
	uint32_t video_h;
	bool paused;
	bool eof;
	bool has_video;
	bool frame_ready;
};

struct ossup_media;

bool ossup_media_available(void);
int ossup_media_create(bool audio_only, struct ossup_media **out);
void ossup_media_destroy(struct ossup_media *m);
int ossup_media_open(struct ossup_media *m, const char *url);
int ossup_media_set_pause(struct ossup_media *m, bool paused);
int ossup_media_seek(struct ossup_media *m, double seconds);
int ossup_media_set_volume(struct ossup_media *m, double vol_0_100);
int ossup_media_poll(struct ossup_media *m, struct ossup_media_state *out);
int ossup_media_render_bgra(struct ossup_media *m, uint32_t width,
			    uint32_t height, uint8_t *bgra_buf,
			    size_t buf_cap);

enum ossup_transfer_state {
	OSSUP_XFER_RUNNING   = 0,
	OSSUP_XFER_DONE      = 1,
	OSSUP_XFER_FAILED    = 2,
	OSSUP_XFER_CANCELLED = 3,
};

struct ossup_transfer_req {
	const char *source;
	const char *target;
	const char *ossutil_path;
	const char *proxy_url;
	uint32_t jobs;
	uint32_t parallel;
	uint32_t part_size_mb;
	bool recursive;
};

struct ossup_transfer_status {
	enum ossup_transfer_state state;
	double percent;
	uint64_t ok_num;
	uint64_t total_num;
	int exit_code;
	char speed[32];
	char last_line[256];
};

struct ossup_transfer;

int ossup_transfer_start(const struct ossup_cfg *cfg,
			 const struct ossup_transfer_req *req,
			 struct ossup_transfer **out);
int ossup_transfer_poll(struct ossup_transfer *x,
			struct ossup_transfer_status *out);
int ossup_transfer_cancel(struct ossup_transfer *x);
void ossup_transfer_destroy(struct ossup_transfer *x);

/* Synchronous ossutil object management (mkdir / rm) */
int ossup_ossutil_mkdir(const struct ossup_cfg *cfg,
			const char *ossutil_path,
			const char *proxy_url, const char *oss_uri,
			char *err_buf, size_t err_cap);
int ossup_ossutil_rm(const struct ossup_cfg *cfg,
		     const char *ossutil_path,
		     const char *proxy_url, const char *oss_uri,
		     bool recursive, char *err_buf, size_t err_cap);

#ifdef __cplusplus
}
#endif

#endif /* OSSUP_H */
