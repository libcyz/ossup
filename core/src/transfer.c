/* SPDX-License-Identifier: Apache-2.0 */
#include "internal/buf.h"
#include "internal/client.h"
#include "internal/pal.h"
#include "ossup.h"

#include <ctype.h>
#include <curl/curl.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

struct ossup_transfer {
	struct ossup_proc *proc;
	ossup_thread_t reader_thr;
	struct ossup_mutex mtx;
	struct ossup_transfer_status status;
	char cred_path[512];
	atomic_int cancelled;

	/* Native libcurl single-file download/upload state */
	bool use_curl;
	bool is_upload;
	struct ossup_cfg cfg;
	char bucket[128];
	char key[1024];
	char target[1024];
	char proxy_url[256];
	uint64_t start_sec;
};

static const char *find_ci(const char *hay, const char *needle)
{
	size_t nlen = strlen(needle);
	const char *p;

	if (!hay || !needle || nlen == 0)
		return NULL;
	for (p = hay; *p; p++) {
		size_t i;
		for (i = 0; i < nlen; i++) {
			if (!p[i] ||
			    tolower((unsigned char)p[i]) !=
			    tolower((unsigned char)needle[i]))
				break;
		}
		if (i == nlen)
			return p;
	}
	return NULL;
}

static bool parse_u64_commas(const char *p, uint64_t *out)
{
	uint64_t v = 0;
	bool any = false;

	while (*p == ' ' || *p == '\t' || *p == ':')
		p++;
	while ((*p >= '0' && *p <= '9') || *p == ',') {
		if (*p != ',') {
			v = v * (uint64_t)10 + (uint64_t)(*p - '0');
			any = true;
		}
		p++;
	}
	if (any)
		*out = v;
	return any;
}

/* Scan for "<number> [KMGTP]?i?B/s" speed tokens in ossutil v1/v2 lines. */
static bool extract_speed(const char *line, char *out, size_t cap)
{
	const char *p = line;

	while ((p = find_ci(p, "b/s")) != NULL) {
		const char *unit_start = p;
		const char *num_end, *num_start;
		size_t len;

		if (unit_start > line &&
		    (unit_start[-1] == 'i' || unit_start[-1] == 'I'))
			unit_start--;
		if (unit_start > line &&
		    strchr("kKmMgGtTpP", unit_start[-1]) != NULL)
			unit_start--;

		num_end = unit_start;
		while (num_end > line && num_end[-1] == ' ')
			num_end--;
		num_start = num_end;
		while (num_start > line &&
		       ((num_start[-1] >= '0' && num_start[-1] <= '9') ||
			num_start[-1] == '.'))
			num_start--;

		if (num_start < num_end && num_end > line) {
			const char *unit_end = p + 3;
			len = (size_t)(unit_end - num_start);
			if (len > 0 && len < cap) {
				memcpy(out, num_start, len);
				out[len] = '\0';
				return true;
			}
		}
		p += 3;
	}
	return false;
}

/*
 * Parse a single \r/\n-delimited ossutil v1/v2 progress line without regexes.
 * Distinguishes `done:(` from `failed:(` and computes percent when omitted.
 */
void ossup_parse_transfer_line(const char *line,
			       struct ossup_progress_line *out)
{
	const char *p;

	if (!out)
		return;
	memset(out, 0, sizeof(*out));
	if (!line || !line[0])
		return;

	/* Total count: "Total num: 10" (v1) or "Total 8 files" (v2) */
	if ((p = find_ci(line, "total num:")) != NULL) {
		out->has_total = parse_u64_commas(p + 10, &out->total_num);
	} else if ((p = find_ci(line, "total ")) != NULL) {
		uint64_t v = 0;
		if (parse_u64_commas(p + 6, &v) &&
		    (find_ci(p, "file") || find_ci(p, "object"))) {
			out->has_total = true;
			out->total_num = v;
		}
	}

	/* Done count: "OK num: 5" (v1) or "done:(2 objects)" (v2) */
	if ((p = find_ci(line, "ok num:")) != NULL) {
		out->has_ok = parse_u64_commas(p + 7, &out->ok_num);
	} else if ((p = find_ci(line, "done:(")) != NULL) {
		out->has_ok = parse_u64_commas(p + 6, &out->ok_num);
	}

	/* Explicit percentage like "50%" or "37.5%" */
	for (p = line; (p = strchr(p, '%')) != NULL; p++) {
		const char *s = p;
		while (s > line &&
		       ((s[-1] >= '0' && s[-1] <= '9') || s[-1] == '.'))
			s--;
		if (s < p) {
			out->percent = strtod(s, NULL);
			out->has_percent = true;
			break;
		}
	}

	if (!out->has_percent && out->has_total && out->has_ok &&
	    out->total_num > 0) {
		out->percent = (double)out->ok_num * 100.0 / (double)out->total_num;
		out->has_percent = true;
	}

	(void)extract_speed(line, out->speed, sizeof(out->speed));

	out->is_progress = out->has_percent || out->has_total ||
			   out->has_ok || out->speed[0] != '\0';
}

static void consume_line(struct ossup_transfer *x, const char *line)
{
	struct ossup_progress_line pl;

	while (*line == ' ' || *line == '\t')
		line++;
	if (!line[0])
		return;

	ossup_parse_transfer_line(line, &pl);

	ossup_pal_mutex_lock(&x->mtx);
	ossup_strlcpy(x->status.last_line, line, sizeof(x->status.last_line));
	if (pl.has_total)
		x->status.total_num = pl.total_num;
	if (pl.has_ok)
		x->status.ok_num = pl.ok_num;
	if (pl.has_percent)
		x->status.percent = pl.percent;
	if (pl.speed[0])
		ossup_strlcpy(x->status.speed, pl.speed, sizeof(x->status.speed));
	ossup_pal_mutex_unlock(&x->mtx);
}

static void *transfer_reader_thread(void *arg)
{
	struct ossup_transfer *x = arg;
	char buf[1024], line[512];
	size_t llen = 0, got = 0, i;
	int code = -1;

	while (ossup_pal_proc_read(x->proc, buf, sizeof(buf), &got) == OSSUP_OK &&
	       got > 0) {
		for (i = 0; i < got; i++) {
			if (buf[i] == '\r' || buf[i] == '\n') {
				line[llen] = '\0';
				consume_line(x, line);
				llen = 0;
			} else if (llen + 1 < sizeof(line)) {
				line[llen++] = buf[i];
			}
		}
	}
	if (llen > 0) {
		line[llen] = '\0';
		consume_line(x, line);
	}

	(void)ossup_pal_proc_wait(x->proc, &code);
	if (x->cred_path[0])
		(void)ossup_pal_remove_file(x->cred_path);

	ossup_pal_mutex_lock(&x->mtx);
	x->status.exit_code = code;
	if (atomic_load(&x->cancelled)) {
		x->status.state = OSSUP_XFER_CANCELLED;
	} else if (code == 0) {
		x->status.state = OSSUP_XFER_DONE;
		x->status.percent = 100.0;
	} else {
		x->status.state = OSSUP_XFER_FAILED;
	}
	ossup_pal_mutex_unlock(&x->mtx);
	return NULL;
}

static int write_temp_cred(const struct ossup_cfg *cfg,
			   char *out_path, size_t cap)
{
	char tdir[384], ep[128], region[64], hex[17], body[768];
	int ret, n;

	ret = ossup_pal_temp_dir(tdir, sizeof(tdir));
	if (ret < 0)
		return ret;
	ret = ossup_hex_random(hex, 8);
	if (ret < 0)
		return ret;

	n = snprintf(out_path, cap, "%s%cossup-cred-%s.ini",
		     tdir, OSSUP_PATH_SEP, hex);
	if (n < 0 || (size_t)n >= cap)
		return -OSSUP_ENOSPC;

	ossup_normalize_endpoint(cfg->endpoint, ep, sizeof(ep));
	if (ossup_region_from_endpoint(ep, region, sizeof(region)) == OSSUP_OK) {
		n = snprintf(body, sizeof(body),
			     "[default]\n"
			     "language=EN\n"
			     "accessKeyID=%s\n"
			     "accessKeySecret=%s\n"
			     "endpoint=%s\n"
			     "region=%s\n",
			     cfg->access_key_id, cfg->access_key_secret,
			     ep, region);
	} else {
		n = snprintf(body, sizeof(body),
			     "[default]\n"
			     "language=EN\n"
			     "accessKeyID=%s\n"
			     "accessKeySecret=%s\n"
			     "endpoint=%s\n",
			     cfg->access_key_id, cfg->access_key_secret, ep);
	}
	if (n < 0 || (size_t)n >= sizeof(body))
		return -OSSUP_ENOSPC;

	return ossup_pal_write_file_0600(out_path, body, (size_t)n);
}

static bool parse_oss_uri(const char *uri, char *bucket, size_t bcap,
			  char *key, size_t kcap)
{
	const char *p, *slash;
	size_t blen;

	if (!uri || strncmp(uri, "oss://", 6) != 0)
		return false;
	p = uri + 6;
	slash = strchr(p, '/');
	if (!slash || slash == p || !slash[1])
		return false;
	blen = (size_t)(slash - p);
	if (blen >= bcap)
		return false;
	memcpy(bucket, p, blen);
	bucket[blen] = '\0';
	ossup_strlcpy(key, slash + 1, kcap);
	return true;
}

static size_t file_write_cb(char *ptr, size_t size, size_t nmemb, void *ud)
{
	FILE *fp = ud;
	return fwrite(ptr, size, nmemb, fp);
}

static size_t file_read_cb(char *ptr, size_t size, size_t nmemb, void *ud)
{
	FILE *fp = ud;
	return fread(ptr, size, nmemb, fp);
}

static size_t discard_write_cb(char *ptr, size_t size, size_t nmemb, void *ud)
{
	(void)ptr;
	(void)ud;
	return size * nmemb;
}

static int64_t file_byte_size(FILE *fp)
{
#ifdef _WIN32
	if (_fseeki64(fp, 0, SEEK_END) != 0)
		return -1;
	int64_t sz = _ftelli64(fp);
	_fseeki64(fp, 0, SEEK_SET);
	return sz;
#else
	if (fseek(fp, 0, SEEK_END) != 0)
		return -1;
	long sz = ftell(fp);
	if (sz < 0)
		return -1;
	fseek(fp, 0, SEEK_SET);
	return (int64_t)sz;
#endif
}

static int curl_xfer_progress_cb(void *clientp, curl_off_t dltotal,
				 curl_off_t dlnow, curl_off_t ultotal,
				 curl_off_t ulnow)
{
	struct ossup_transfer *x = clientp;
	curl_off_t total = x->is_upload ? ultotal : dltotal;
	curl_off_t now = x->is_upload ? ulnow : dlnow;
	uint64_t elapsed;
	double pct = 0.0, bps = 0.0;
	char spd[32] = { 0 };

	if (atomic_load(&x->cancelled))
		return 1; /* Abort transfer cleanly */

	if (total > 0)
		pct = (double)now * 100.0 / (double)total;
	elapsed = ossup_pal_monotonic_sec() - x->start_sec;
	if (elapsed > 0 && now > 0) {
		bps = (double)now / (double)elapsed;
		if (bps >= 1024.0 * 1024.0)
			snprintf(spd, sizeof(spd), "%.1f MB/s",
				 bps / (1024.0 * 1024.0));
		else if (bps >= 1024.0)
			snprintf(spd, sizeof(spd), "%.0f KB/s", bps / 1024.0);
		else
			snprintf(spd, sizeof(spd), "%.0f B/s", bps);
	}

	ossup_pal_mutex_lock(&x->mtx);
	x->status.percent = pct;
	if (spd[0])
		ossup_strlcpy(x->status.speed, spd, sizeof(x->status.speed));
	ossup_pal_mutex_unlock(&x->mtx);
	return 0;
}

/* Native signed libcurl streaming download/upload with live byte progress. */
static void *curl_transfer_thread(void *arg)
{
	struct ossup_transfer *x = arg;
	struct ossup_buf url = OSSUP_BUF_INIT;
	struct curl_slist *hdrs = NULL;
	CURL *curl = NULL;
	FILE *fp = NULL;
	CURLcode cc = CURLE_FAILED_INIT;
	long http_code = 0;
	int64_t fsize = 0;

	fp = fopen(x->target, x->is_upload ? "rb" : "wb");
	if (!fp)
		goto done;
	if (x->is_upload) {
		fsize = file_byte_size(fp);
		if (fsize < 0)
			goto done;
	}
	if (ossup_http_build_signed(&x->cfg, x->is_upload ? "PUT" : "GET",
				    x->bucket, x->key, NULL, &url, &hdrs) < 0)
		goto done;

	curl = curl_easy_init();
	if (!curl)
		goto done;

	curl_easy_setopt(curl, CURLOPT_URL, url.data);
	curl_easy_setopt(curl, CURLOPT_HTTPHEADER, hdrs);
	if (x->is_upload) {
		curl_easy_setopt(curl, CURLOPT_UPLOAD, 1L);
		curl_easy_setopt(curl, CURLOPT_READFUNCTION, file_read_cb);
		curl_easy_setopt(curl, CURLOPT_READDATA, fp);
		curl_easy_setopt(curl, CURLOPT_INFILESIZE_LARGE,
				 (curl_off_t)fsize);
		curl_easy_setopt(curl, CURLOPT_WRITEFUNCTION, discard_write_cb);
	} else {
		curl_easy_setopt(curl, CURLOPT_WRITEFUNCTION, file_write_cb);
		curl_easy_setopt(curl, CURLOPT_WRITEDATA, fp);
	}
	curl_easy_setopt(curl, CURLOPT_NOPROGRESS, 0L);
	curl_easy_setopt(curl, CURLOPT_XFERINFOFUNCTION, curl_xfer_progress_cb);
	curl_easy_setopt(curl, CURLOPT_XFERINFODATA, x);
	curl_easy_setopt(curl, CURLOPT_NOSIGNAL, 1L);
	curl_easy_setopt(curl, CURLOPT_CONNECTTIMEOUT, 15L);
	curl_easy_setopt(curl, CURLOPT_TCP_KEEPALIVE, 1L);
	if (x->proxy_url[0])
		curl_easy_setopt(curl, CURLOPT_PROXY, x->proxy_url);

	cc = curl_easy_perform(curl);
	curl_easy_getinfo(curl, CURLINFO_RESPONSE_CODE, &http_code);

done:
	if (fp)
		fclose(fp);
	if (curl)
		curl_easy_cleanup(curl);
	curl_slist_free_all(hdrs);
	ossup_buf_free(&url);

	ossup_pal_mutex_lock(&x->mtx);
	if (atomic_load(&x->cancelled)) {
		x->status.state = OSSUP_XFER_CANCELLED;
		if (!x->is_upload)
			(void)ossup_pal_remove_file(x->target);
	} else if (cc == CURLE_OK && http_code >= 200 && http_code < 300) {
		x->status.state = OSSUP_XFER_DONE;
		x->status.percent = 100.0;
		x->status.exit_code = 0;
	} else {
		x->status.state = OSSUP_XFER_FAILED;
		x->status.exit_code = -1;
		if (!x->is_upload)
			(void)ossup_pal_remove_file(x->target);
	}
	ossup_pal_mutex_unlock(&x->mtx);
	return NULL;
}

/*
 * Start a transfer: uses external ossutil when provided (for parallel/recursive
 * bulk transfers), or falls back to native libcurl streaming for single files.
 */
int ossup_transfer_start(const struct ossup_cfg *cfg,
			 const struct ossup_transfer_req *req,
			 struct ossup_transfer **out)
{
	struct ossup_transfer *x;
	const char *argv[28];
	char jobs_s[16], par_s[16], part_s[24], region[64];
	const char *bin;
	size_t ac = 0;
	int ret;

	if (!cfg || !req || !req->source || !req->target || !out)
		return -OSSUP_EINVAL;
	*out = NULL;

	x = calloc(1, sizeof(*x));
	if (!x)
		return -OSSUP_ENOMEM;

	ret = ossup_pal_mutex_init(&x->mtx);
	if (ret < 0) {
		free(x);
		return ret;
	}

	/* Built-in libcurl streaming for single-file downloads/uploads when
	 * no explicit ossutil binary path is passed (gives exact byte progress). */
	if ((!req->ossutil_path || !req->ossutil_path[0]) && !req->recursive) {
		bool is_dl = parse_oss_uri(req->source, x->bucket,
					   sizeof(x->bucket),
					   x->key, sizeof(x->key));
		bool is_ul = !is_dl && parse_oss_uri(req->target, x->bucket,
						     sizeof(x->bucket),
						     x->key, sizeof(x->key));
		if (is_dl || is_ul) {
			x->use_curl = true;
			x->is_upload = is_ul;
			x->cfg = *cfg;
			x->cfg.accounts = NULL;
			x->cfg.account_count = 0;
			ossup_normalize_endpoint(cfg->endpoint, x->cfg.endpoint,
						 sizeof(x->cfg.endpoint));
			ossup_strlcpy(x->target, is_ul ? req->source : req->target,
				      sizeof(x->target));
			if (req->proxy_url)
				ossup_strlcpy(x->proxy_url, req->proxy_url,
					      sizeof(x->proxy_url));
			x->start_sec = ossup_pal_monotonic_sec();

			ret = ossup_pal_thread_spawn(&x->reader_thr,
						     curl_transfer_thread,
						     x, false);
			if (ret < 0)
				goto err_mtx;
			*out = x;
			return OSSUP_OK;
		}
	}

	ret = write_temp_cred(cfg, x->cred_path, sizeof(x->cred_path));
	if (ret < 0)
		goto err_mtx;

	bin = (req->ossutil_path && req->ossutil_path[0])
		? req->ossutil_path
#ifdef _WIN32
		: "ossutil.exe";
#else
		: "ossutil";
#endif

	snprintf(jobs_s, sizeof(jobs_s), "%u", req->jobs ? req->jobs : 8U);
	snprintf(par_s, sizeof(par_s), "%u", req->parallel ? req->parallel : 4U);
	snprintf(part_s, sizeof(part_s), "%llu",
		 (unsigned long long)(req->part_size_mb ? req->part_size_mb : 10U) *
		 1024ULL * 1024ULL);

	argv[ac++] = bin;
	argv[ac++] = "cp";
	if (req->recursive) {
		argv[ac++] = "-r";
		argv[ac++] = "-u";
	}
	argv[ac++] = "-f";
	argv[ac++] = "--no-error-report";
	argv[ac++] = "-c";
	argv[ac++] = x->cred_path;
	if (ossup_region_from_endpoint(cfg->endpoint, region, sizeof(region)) == OSSUP_OK) {
		argv[ac++] = "--region";
		argv[ac++] = region;
	} else {
		argv[ac++] = "--sign-version";
		argv[ac++] = "v1";
	}
	if (req->proxy_url && req->proxy_url[0]) {
		argv[ac++] = "--proxy";
		argv[ac++] = req->proxy_url;
	}
	argv[ac++] = "-j";
	argv[ac++] = jobs_s;
	argv[ac++] = "--parallel";
	argv[ac++] = par_s;
	argv[ac++] = "--part-size";
	argv[ac++] = part_s;
	argv[ac++] = req->source;
	argv[ac++] = req->target;
	argv[ac] = NULL;

	ret = ossup_pal_proc_spawn(argv, &x->proc);
	if (ret < 0)
		goto err_cred;

	ret = ossup_pal_thread_spawn(&x->reader_thr, transfer_reader_thread,
				     x, false);
	if (ret < 0)
		goto err_proc;

	*out = x;
	return OSSUP_OK;

err_proc:
	(void)ossup_pal_proc_kill(x->proc);
	ossup_pal_proc_free(x->proc);
err_cred:
	(void)ossup_pal_remove_file(x->cred_path);
err_mtx:
	ossup_pal_mutex_destroy(&x->mtx);
	free(x);
	return ret;
}

int ossup_transfer_poll(struct ossup_transfer *x,
			struct ossup_transfer_status *out)
{
	if (!x || !out)
		return -OSSUP_EINVAL;
	ossup_pal_mutex_lock(&x->mtx);
	*out = x->status;
	ossup_pal_mutex_unlock(&x->mtx);
	return OSSUP_OK;
}

int ossup_transfer_cancel(struct ossup_transfer *x)
{
	if (!x)
		return -OSSUP_EINVAL;
	atomic_store(&x->cancelled, 1);
	if (x->proc)
		return ossup_pal_proc_kill(x->proc);
	return OSSUP_OK;
}

void ossup_transfer_destroy(struct ossup_transfer *x)
{
	if (!x)
		return;
	atomic_store(&x->cancelled, 1);
	if (x->proc)
		(void)ossup_pal_proc_kill(x->proc);
	ossup_pal_thread_join(x->reader_thr);
	if (x->proc)
		ossup_pal_proc_free(x->proc);
	if (x->cred_path[0])
		(void)ossup_pal_remove_file(x->cred_path);
	ossup_pal_mutex_destroy(&x->mtx);
	free(x);
}

static void record_op_line(const char *line, char *err_line, size_t err_cap,
			   char *last_line, size_t last_cap)
{
	while (*line == ' ' || *line == '\t')
		line++;
	if (!line[0])
		return;
	if (find_ci(line, "error") || find_ci(line, "failed") ||
	    find_ci(line, "denied") || find_ci(line, "exist"))
		ossup_strlcpy(err_line, line, err_cap);
	if (!find_ci(line, "elapsed"))
		ossup_strlcpy(last_line, line, last_cap);
}

/* Execute a short-lived ossutil subcommand (mkdir / rm) with an ephemeral 0600 cred file. */
static int run_ossutil_op(const struct ossup_cfg *cfg,
			  const char *ossutil_path, const char *proxy_url,
			  const char *op, const char *oss_uri, bool force,
			  bool recursive, char *err_buf, size_t err_cap)
{
	const char *argv[16];
	char cred_path[512], region[64], buf[512], line[256];
	char err_line[256] = { 0 }, last_line[256] = { 0 };
	struct ossup_proc *proc = NULL;
	const char *bin;
	size_t ac = 0, got = 0, llen = 0, i;
	int ret, code = -1;

	if (err_buf && err_cap > 0)
		err_buf[0] = '\0';
	if (!cfg || !op || !oss_uri)
		return -OSSUP_EINVAL;

	ret = write_temp_cred(cfg, cred_path, sizeof(cred_path));
	if (ret < 0)
		return ret;

	bin = (ossutil_path && ossutil_path[0])
		? ossutil_path
#ifdef _WIN32
		: "ossutil.exe";
#else
		: "ossutil";
#endif

	argv[ac++] = bin;
	argv[ac++] = op;
	argv[ac++] = oss_uri;
	if (force)
		argv[ac++] = "-f";
	if (recursive)
		argv[ac++] = "-r";
	argv[ac++] = "-c";
	argv[ac++] = cred_path;
	if (ossup_region_from_endpoint(cfg->endpoint, region,
				       sizeof(region)) == OSSUP_OK) {
		argv[ac++] = "--region";
		argv[ac++] = region;
	} else {
		argv[ac++] = "--sign-version";
		argv[ac++] = "v1";
	}
	if (proxy_url && proxy_url[0]) {
		argv[ac++] = "--proxy";
		argv[ac++] = proxy_url;
	}
	argv[ac] = NULL;

	ret = ossup_pal_proc_spawn(argv, &proc);
	if (ret < 0) {
		(void)ossup_pal_remove_file(cred_path);
		return ret;
	}

	while (ossup_pal_proc_read(proc, buf, sizeof(buf), &got) == OSSUP_OK &&
	       got > 0) {
		for (i = 0; i < got; i++) {
			if (buf[i] == '\r' || buf[i] == '\n') {
				line[llen] = '\0';
				record_op_line(line, err_line, sizeof(err_line),
					       last_line, sizeof(last_line));
				llen = 0;
			} else if (llen + 1 < sizeof(line)) {
				line[llen++] = buf[i];
			}
		}
	}
	if (llen > 0) {
		line[llen] = '\0';
		record_op_line(line, err_line, sizeof(err_line),
			       last_line, sizeof(last_line));
	}

	(void)ossup_pal_proc_wait(proc, &code);
	ossup_pal_proc_free(proc);
	(void)ossup_pal_remove_file(cred_path);

	if (code != 0) {
		if (err_buf && err_cap > 0) {
			const char *msg = err_line[0] ? err_line : last_line;
			if (msg[0])
				ossup_strlcpy(err_buf, msg, err_cap);
		}
		return -OSSUP_EIO;
	}
	return OSSUP_OK;
}

int ossup_ossutil_mkdir(const struct ossup_cfg *cfg, const char *ossutil_path,
			const char *proxy_url, const char *oss_uri,
			char *err_buf, size_t err_cap)
{
	char bucket[128], key[1024];

	if (!parse_oss_uri(oss_uri, bucket, sizeof(bucket), key, sizeof(key)) ||
	    key[0] == '/')
		return -OSSUP_EINVAL;
	return run_ossutil_op(cfg, ossutil_path, proxy_url, "mkdir", oss_uri,
			      false, false, err_buf, err_cap);
}

int ossup_ossutil_rm(const struct ossup_cfg *cfg, const char *ossutil_path,
		     const char *proxy_url, const char *oss_uri,
		     bool recursive, char *err_buf, size_t err_cap)
{
	char bucket[128], key[1024];
	size_t klen;

	if (!parse_oss_uri(oss_uri, bucket, sizeof(bucket), key, sizeof(key)) ||
	    key[0] == '/')
		return -OSSUP_EINVAL;
	klen = strlen(key);
	/* Recursive removal requires a trailing '/' so sibling prefixes are never matched. */
	if (recursive && (klen < 2 || key[klen - 1] != '/'))
		return -OSSUP_EINVAL;
	if (!recursive && key[klen - 1] == '/')
		return -OSSUP_EINVAL;
	return run_ossutil_op(cfg, ossutil_path, proxy_url, "rm", oss_uri,
			      true, recursive, err_buf, err_cap);
}
