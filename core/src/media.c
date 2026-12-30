/* SPDX-License-Identifier: Apache-2.0 */
#if defined(__APPLE__)
#define _DARWIN_C_SOURCE
#elif !defined(_WIN32)
#define _POSIX_C_SOURCE 200809L
#endif

#include "ossup.h"

#include <locale.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef OSSUP_ENABLE_MPV

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#else
#include <dlfcn.h>
#include <unistd.h>
#ifdef __APPLE__
#include <mach-o/dyld.h>
#endif
#endif

/* Minimal libmpv 2.x C ABI subset loaded at runtime via dlopen / LoadLibrary. */
typedef struct mpv_handle mpv_handle;
typedef struct mpv_render_context mpv_render_context;
typedef void (*mpv_render_update_fn)(void *cb_ctx);

enum {
	MPV_FORMAT_FLAG   = 3,
	MPV_FORMAT_INT64  = 4,
	MPV_FORMAT_DOUBLE = 5,
};

enum {
	MPV_EVENT_NONE        = 0,
	MPV_EVENT_END_FILE    = 7,
	MPV_EVENT_FILE_LOADED = 8,
};

enum {
	MPV_RENDER_PARAM_INVALID    = 0,
	MPV_RENDER_PARAM_API_TYPE   = 1,
	MPV_RENDER_PARAM_SW_SIZE    = 17,
	MPV_RENDER_PARAM_SW_FORMAT  = 18,
	MPV_RENDER_PARAM_SW_STRIDE  = 19,
	MPV_RENDER_PARAM_SW_POINTER = 20,
};

enum {
	MPV_RENDER_UPDATE_FRAME = 1 << 0,
};

#define MPV_RENDER_API_TYPE_SW "sw"

struct mpv_event {
	int event_id;
	int error;
	uint64_t reply_userdata;
	void *data;
};

struct mpv_render_param {
	int type;
	void *data;
};

struct mpv_api {
	mpv_handle *(*create)(void);
	int (*set_option_string)(mpv_handle *, const char *, const char *);
	int (*initialize)(mpv_handle *);
	void (*terminate_destroy)(mpv_handle *);
	int (*command)(mpv_handle *, const char **);
	int (*set_property)(mpv_handle *, const char *, int, void *);
	int (*get_property)(mpv_handle *, const char *, int, void *);
	struct mpv_event *(*wait_event)(mpv_handle *, double);
	int (*render_context_create)(mpv_render_context **, mpv_handle *,
				     struct mpv_render_param *);
	void (*render_context_set_update_callback)(mpv_render_context *,
						   mpv_render_update_fn, void *);
	uint64_t (*render_context_update)(mpv_render_context *);
	int (*render_context_render)(mpv_render_context *,
				     struct mpv_render_param *);
	void (*render_context_free)(mpv_render_context *);
};

/* 0 = uninitialized, 1 = loading, 2 = loaded, 3 = unavailable */
static atomic_int g_mpv_state = 0;
static struct mpv_api g_mpv;

#ifdef _WIN32

static int load_sym(HMODULE lib, const char *name, void *dst)
{
	FARPROC p = GetProcAddress(lib, name);

	if (!p)
		return -1;
	memcpy(dst, &p, sizeof(p));
	return 0;
}

static HMODULE open_mpv_lib(void)
{
	wchar_t exe[MAX_PATH];
	wchar_t path[MAX_PATH + 32];
	wchar_t *slash;
	DWORD len = GetModuleFileNameW(NULL, exe, MAX_PATH);
	static const wchar_t *const names[] = { L"libmpv-2.dll", L"mpv-2.dll" };
	size_t i;

	if (len > 0 && len < MAX_PATH) {
		slash = wcsrchr(exe, L'\\');
		if (slash) {
			slash[1] = L'\0';
			for (i = 0; i < sizeof(names) / sizeof(names[0]); i++) {
				if (_snwprintf(path, MAX_PATH + 32, L"%s%s",
					       exe, names[i]) > 0) {
					HMODULE h = LoadLibraryExW(
						path, NULL,
						LOAD_WITH_ALTERED_SEARCH_PATH);
					if (h)
						return h;
				}
			}
		}
	}

	for (i = 0; i < sizeof(names) / sizeof(names[0]); i++) {
		HMODULE h = LoadLibraryW(names[i]);
		if (h)
			return h;
	}
	return NULL;
}

#else

static int load_sym(void *lib, const char *name, void *dst)
{
	void *p = dlsym(lib, name);

	if (!p)
		return -1;
	memcpy(dst, &p, sizeof(p));
	return 0;
}

static bool get_exe_dir(char *out, size_t cap)
{
	char *slash;

#ifdef __APPLE__
	uint32_t sz = (uint32_t)cap;
	if (_NSGetExecutablePath(out, &sz) != 0)
		return false;
#else
	ssize_t n = readlink("/proc/self/exe", out, cap - 1);
	if (n <= 0 || (size_t)n >= cap)
		return false;
	out[n] = '\0';
#endif
	slash = strrchr(out, '/');
	if (!slash)
		return false;
	*slash = '\0';
	return true;
}

static void *open_mpv_lib(void)
{
	char dir[1024];
	char path[1280];
	size_t i;
	void *h;

#ifdef __APPLE__
	static const char *const rels[] = {
		"/../Frameworks/libmpv.2.dylib",
		"/../Frameworks/libmpv.dylib",
		"/libmpv.2.dylib",
	};
	static const char *const fallbacks[] = {
		"/opt/homebrew/lib/libmpv.2.dylib",
		"/usr/local/lib/libmpv.2.dylib",
		"libmpv.2.dylib",
		"libmpv.dylib",
	};
#else
	static const char *const rels[] = {
		"/libmpv.so.2",
		"/libmpv.so",
	};
	static const char *const fallbacks[] = {
		"libmpv.so.2",
		"libmpv.so.1",
		"libmpv.so",
	};
#endif

	if (get_exe_dir(dir, sizeof(dir))) {
		for (i = 0; i < sizeof(rels) / sizeof(rels[0]); i++) {
			int n = snprintf(path, sizeof(path), "%s%s", dir, rels[i]);
			if (n > 0 && (size_t)n < sizeof(path)) {
				h = dlopen(path, RTLD_NOW | RTLD_LOCAL);
				if (h)
					return h;
			}
		}
	}

	for (i = 0; i < sizeof(fallbacks) / sizeof(fallbacks[0]); i++) {
		h = dlopen(fallbacks[i], RTLD_NOW | RTLD_LOCAL);
		if (h)
			return h;
	}
	return NULL;
}

#endif

/* Load libmpv symbols once across threads; returns true when playback is ready. */
static bool mpv_ensure_loaded(void)
{
	int st = atomic_load_explicit(&g_mpv_state, memory_order_acquire);

	if (st == 2)
		return true;
	if (st == 3)
		return false;

	int expected = 0;
	if (!atomic_compare_exchange_strong(&g_mpv_state, &expected, 1)) {
		while ((st = atomic_load_explicit(&g_mpv_state,
						  memory_order_acquire)) == 1) {
			/* wait for loader thread */
		}
		return st == 2;
	}

	struct mpv_api api;
	memset(&api, 0, sizeof(api));

#ifdef _WIN32
	HMODULE lib = open_mpv_lib();
#else
	void *lib = open_mpv_lib();
#endif
	if (!lib) {
		atomic_store_explicit(&g_mpv_state, 3, memory_order_release);
		return false;
	}

	if (load_sym(lib, "mpv_create", &api.create) < 0 ||
	    load_sym(lib, "mpv_set_option_string", &api.set_option_string) < 0 ||
	    load_sym(lib, "mpv_initialize", &api.initialize) < 0 ||
	    load_sym(lib, "mpv_terminate_destroy", &api.terminate_destroy) < 0 ||
	    load_sym(lib, "mpv_command", &api.command) < 0 ||
	    load_sym(lib, "mpv_set_property", &api.set_property) < 0 ||
	    load_sym(lib, "mpv_get_property", &api.get_property) < 0 ||
	    load_sym(lib, "mpv_wait_event", &api.wait_event) < 0 ||
	    load_sym(lib, "mpv_render_context_create", &api.render_context_create) < 0 ||
	    load_sym(lib, "mpv_render_context_set_update_callback",
		     &api.render_context_set_update_callback) < 0 ||
	    load_sym(lib, "mpv_render_context_update", &api.render_context_update) < 0 ||
	    load_sym(lib, "mpv_render_context_render", &api.render_context_render) < 0 ||
	    load_sym(lib, "mpv_render_context_free", &api.render_context_free) < 0) {
#ifdef _WIN32
		FreeLibrary(lib);
#else
		dlclose(lib);
#endif
		atomic_store_explicit(&g_mpv_state, 3, memory_order_release);
		return false;
	}

	g_mpv = api;
	atomic_store_explicit(&g_mpv_state, 2, memory_order_release);
	return true;
}

struct ossup_media {
	mpv_handle *mpv;
	mpv_render_context *rctx;
	atomic_int frame_dirty;
	bool audio_only;
	bool eof;
};

static void on_mpv_frame_update(void *ctx)
{
	struct ossup_media *m = ctx;
	atomic_store(&m->frame_dirty, 1);
}

bool ossup_media_available(void)
{
	return mpv_ensure_loaded();
}

/*
 * Initialize an embedded libmpv player instance. Video mode uses libmpv's
 * software render context so GPUI displays live BGRA frames inside the window.
 */
int ossup_media_create(bool audio_only, struct ossup_media **out)
{
	struct ossup_media *m;
	struct mpv_render_param params[2];

	if (!out)
		return -OSSUP_EINVAL;
	*out = NULL;

	if (!mpv_ensure_loaded())
		return -OSSUP_ENOENT;

	/* libmpv mandates LC_NUMERIC=C before mpv_create(). */
	setlocale(LC_NUMERIC, "C");

	m = calloc(1, sizeof(*m));
	if (!m)
		return -OSSUP_ENOMEM;
	m->audio_only = audio_only;

	m->mpv = g_mpv.create();
	if (!m->mpv) {
		free(m);
		return -OSSUP_EIO;
	}

	g_mpv.set_option_string(m->mpv, "terminal", "no");
	g_mpv.set_option_string(m->mpv, "msg-level", "all=no");
	g_mpv.set_option_string(m->mpv, "keep-open", "yes");
	g_mpv.set_option_string(m->mpv, "cache", "yes");
	g_mpv.set_option_string(m->mpv, "demuxer-max-bytes", "32MiB");
	g_mpv.set_option_string(m->mpv, "force-seekable", "yes");

	if (audio_only) {
		g_mpv.set_option_string(m->mpv, "vid", "no");
		g_mpv.set_option_string(m->mpv, "vo", "null");
	} else {
		g_mpv.set_option_string(m->mpv, "vo", "libmpv");
		g_mpv.set_option_string(m->mpv, "hwdec", "auto-safe");
	}

	if (g_mpv.initialize(m->mpv) < 0)
		goto err_mpv;

	if (!audio_only) {
		params[0].type = MPV_RENDER_PARAM_API_TYPE;
		params[0].data = (void *)MPV_RENDER_API_TYPE_SW;
		params[1].type = MPV_RENDER_PARAM_INVALID;
		params[1].data = NULL;

		if (g_mpv.render_context_create(&m->rctx, m->mpv, params) < 0)
			goto err_mpv;
		g_mpv.render_context_set_update_callback(m->rctx,
							 on_mpv_frame_update, m);
	}

	*out = m;
	return OSSUP_OK;

err_mpv:
	g_mpv.terminate_destroy(m->mpv);
	free(m);
	return -OSSUP_EIO;
}

void ossup_media_destroy(struct ossup_media *m)
{
	if (!m)
		return;
	/* Render context must always be freed before mpv_terminate_destroy(). */
	if (m->rctx) {
		g_mpv.render_context_set_update_callback(m->rctx, NULL, NULL);
		g_mpv.render_context_free(m->rctx);
	}
	if (m->mpv)
		g_mpv.terminate_destroy(m->mpv);
	free(m);
}

int ossup_media_open(struct ossup_media *m, const char *url)
{
	const char *cmd[3];

	if (!m || !url || !url[0])
		return -OSSUP_EINVAL;

	m->eof = false;
	atomic_store(&m->frame_dirty, 0);
	cmd[0] = "loadfile";
	cmd[1] = url;
	cmd[2] = NULL;
	return g_mpv.command(m->mpv, cmd) < 0 ? -OSSUP_EIO : OSSUP_OK;
}

int ossup_media_set_pause(struct ossup_media *m, bool paused)
{
	int flag = paused ? 1 : 0;

	if (!m)
		return -OSSUP_EINVAL;
	return g_mpv.set_property(m->mpv, "pause", MPV_FORMAT_FLAG, &flag) < 0
		? -OSSUP_EIO : OSSUP_OK;
}

int ossup_media_seek(struct ossup_media *m, double seconds)
{
	if (!m)
		return -OSSUP_EINVAL;
	if (seconds < 0.0)
		seconds = 0.0;
	m->eof = false;
	return g_mpv.set_property(m->mpv, "time-pos", MPV_FORMAT_DOUBLE,
				  &seconds) < 0 ? -OSSUP_EIO : OSSUP_OK;
}

int ossup_media_set_volume(struct ossup_media *m, double vol_0_100)
{
	if (!m)
		return -OSSUP_EINVAL;
	if (vol_0_100 < 0.0)
		vol_0_100 = 0.0;
	if (vol_0_100 > 130.0)
		vol_0_100 = 130.0;
	return g_mpv.set_property(m->mpv, "volume", MPV_FORMAT_DOUBLE,
				  &vol_0_100) < 0 ? -OSSUP_EIO : OSSUP_OK;
}

int ossup_media_poll(struct ossup_media *m, struct ossup_media_state *out)
{
	struct mpv_event *ev;
	double v = 0.0;
	int64_t iv = 0;
	int flag = 0;

	if (!m || !out)
		return -OSSUP_EINVAL;
	memset(out, 0, sizeof(*out));

	while ((ev = g_mpv.wait_event(m->mpv, 0.0)) &&
	       ev->event_id != MPV_EVENT_NONE) {
		if (ev->event_id == MPV_EVENT_END_FILE)
			m->eof = true;
		else if (ev->event_id == MPV_EVENT_FILE_LOADED)
			m->eof = false;
	}

	if (g_mpv.get_property(m->mpv, "time-pos", MPV_FORMAT_DOUBLE, &v) == 0)
		out->time_pos = v;
	if (g_mpv.get_property(m->mpv, "duration", MPV_FORMAT_DOUBLE, &v) == 0)
		out->duration = v;
	if (g_mpv.get_property(m->mpv, "volume", MPV_FORMAT_DOUBLE, &v) == 0)
		out->volume = v;
	if (g_mpv.get_property(m->mpv, "pause", MPV_FORMAT_FLAG, &flag) == 0)
		out->paused = flag != 0;
	if (g_mpv.get_property(m->mpv, "eof-reached", MPV_FORMAT_FLAG, &flag) == 0 &&
	    flag != 0)
		m->eof = true;
	if (!m->audio_only) {
		if (g_mpv.get_property(m->mpv, "width", MPV_FORMAT_INT64, &iv) == 0 &&
		    iv > 0)
			out->video_w = (uint32_t)iv;
		if (g_mpv.get_property(m->mpv, "height", MPV_FORMAT_INT64, &iv) == 0 &&
		    iv > 0)
			out->video_h = (uint32_t)iv;
	}

	out->eof = m->eof;
	out->has_video = (!m->audio_only && out->video_w > 0 && out->video_h > 0);
	out->frame_ready = (!m->audio_only && atomic_load(&m->frame_dirty) != 0);
	return OSSUP_OK;
}

/*
 * Render the latest video frame into a caller-owned BGRA buffer matching
 * GPUI's RenderImage layout. Returns OSSUP_OK when a new frame was painted,
 * or -OSSUP_ERANGE if no update was pending.
 */
int ossup_media_render_bgra(struct ossup_media *m, uint32_t width,
			    uint32_t height, uint8_t *bgra_buf,
			    size_t buf_cap)
{
	int dims[2];
	size_t stride, need, i;
	char fmt[] = "bgr0";
	struct mpv_render_param params[5];
	uint64_t flags;

	if (!m || !m->rctx || !bgra_buf || width == 0 || height == 0)
		return -OSSUP_EINVAL;

	stride = (size_t)width * 4U;
	if (height > SIZE_MAX / stride)
		return -OSSUP_ENOSPC;
	need = stride * (size_t)height;
	if (buf_cap < need)
		return -OSSUP_ENOSPC;

	flags = g_mpv.render_context_update(m->rctx);
	if (!(flags & MPV_RENDER_UPDATE_FRAME) &&
	    atomic_exchange(&m->frame_dirty, 0) == 0)
		return -OSSUP_ERANGE;

	atomic_store(&m->frame_dirty, 0);
	dims[0] = (int)width;
	dims[1] = (int)height;

	params[0].type = MPV_RENDER_PARAM_SW_SIZE;
	params[0].data = dims;
	params[1].type = MPV_RENDER_PARAM_SW_FORMAT;
	params[1].data = fmt;
	params[2].type = MPV_RENDER_PARAM_SW_STRIDE;
	params[2].data = &stride;
	params[3].type = MPV_RENDER_PARAM_SW_POINTER;
	params[3].data = bgra_buf;
	params[4].type = MPV_RENDER_PARAM_INVALID;
	params[4].data = NULL;

	if (g_mpv.render_context_render(m->rctx, params) < 0)
		return -OSSUP_EIO;

	/* bgr0 leaves byte 3 undefined; force opaque alpha=0xFF for GPUI BGRA. */
	for (i = 3; i < need; i += 4)
		bgra_buf[i] = 0xFFU;
	return OSSUP_OK;
}

#else /* !OSSUP_ENABLE_MPV */

bool ossup_media_available(void)
{
	return false;
}

int ossup_media_create(bool audio_only, struct ossup_media **out)
{
	(void)audio_only;
	if (out)
		*out = NULL;
	return -OSSUP_ENOENT;
}

void ossup_media_destroy(struct ossup_media *m) { (void)m; }
int ossup_media_open(struct ossup_media *m, const char *url)
{
	(void)m;
	(void)url;
	return -OSSUP_ENOENT;
}
int ossup_media_set_pause(struct ossup_media *m, bool paused)
{
	(void)m;
	(void)paused;
	return -OSSUP_ENOENT;
}
int ossup_media_seek(struct ossup_media *m, double seconds)
{
	(void)m;
	(void)seconds;
	return -OSSUP_ENOENT;
}
int ossup_media_set_volume(struct ossup_media *m, double vol_0_100)
{
	(void)m;
	(void)vol_0_100;
	return -OSSUP_ENOENT;
}
int ossup_media_poll(struct ossup_media *m, struct ossup_media_state *out)
{
	(void)m;
	if (out)
		memset(out, 0, sizeof(*out));
	return -OSSUP_ENOENT;
}
int ossup_media_render_bgra(struct ossup_media *m, uint32_t width,
			    uint32_t height, uint8_t *bgra_buf,
			    size_t buf_cap)
{
	(void)m;
	(void)width;
	(void)height;
	(void)bgra_buf;
	(void)buf_cap;
	return -OSSUP_ENOENT;
}

#endif /* OSSUP_ENABLE_MPV */
