/* SPDX-License-Identifier: Apache-2.0 */
#include "ossup.h"

#include <locale.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

#ifdef OSSUP_HAVE_MPV
#include <mpv/client.h>
#include <mpv/render.h>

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
	return true;
}

/*
 * Initialize an embedded libmpv player instance. Video mode uses libmpv's
 * software render context so GPUI displays live BGRA frames inside the window.
 */
int ossup_media_create(bool audio_only, struct ossup_media **out)
{
	struct ossup_media *m;
	mpv_render_param params[2];

	if (!out)
		return -OSSUP_EINVAL;
	*out = NULL;

	/* libmpv mandates LC_NUMERIC=C before mpv_create(). */
	setlocale(LC_NUMERIC, "C");

	m = calloc(1, sizeof(*m));
	if (!m)
		return -OSSUP_ENOMEM;
	m->audio_only = audio_only;

	m->mpv = mpv_create();
	if (!m->mpv) {
		free(m);
		return -OSSUP_EIO;
	}

	mpv_set_option_string(m->mpv, "terminal", "no");
	mpv_set_option_string(m->mpv, "msg-level", "all=no");
	mpv_set_option_string(m->mpv, "keep-open", "yes");
	mpv_set_option_string(m->mpv, "cache", "yes");
	mpv_set_option_string(m->mpv, "demuxer-max-bytes", "32MiB");
	mpv_set_option_string(m->mpv, "force-seekable", "yes");

	if (audio_only) {
		mpv_set_option_string(m->mpv, "vid", "no");
		mpv_set_option_string(m->mpv, "vo", "null");
	} else {
		mpv_set_option_string(m->mpv, "vo", "libmpv");
		mpv_set_option_string(m->mpv, "hwdec", "auto-safe");
	}

	if (mpv_initialize(m->mpv) < 0)
		goto err_mpv;

	if (!audio_only) {
		params[0].type = MPV_RENDER_PARAM_API_TYPE;
		params[0].data = (void *)MPV_RENDER_API_TYPE_SW;
		params[1].type = MPV_RENDER_PARAM_INVALID;
		params[1].data = NULL;

		if (mpv_render_context_create(&m->rctx, m->mpv, params) < 0)
			goto err_mpv;
		mpv_render_context_set_update_callback(m->rctx,
						       on_mpv_frame_update, m);
	}

	*out = m;
	return OSSUP_OK;

err_mpv:
	mpv_terminate_destroy(m->mpv);
	free(m);
	return -OSSUP_EIO;
}

void ossup_media_destroy(struct ossup_media *m)
{
	if (!m)
		return;
	/* Render context must always be freed before mpv_terminate_destroy(). */
	if (m->rctx) {
		mpv_render_context_set_update_callback(m->rctx, NULL, NULL);
		mpv_render_context_free(m->rctx);
	}
	if (m->mpv)
		mpv_terminate_destroy(m->mpv);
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
	return mpv_command(m->mpv, cmd) < 0 ? -OSSUP_EIO : OSSUP_OK;
}

int ossup_media_set_pause(struct ossup_media *m, bool paused)
{
	int flag = paused ? 1 : 0;

	if (!m)
		return -OSSUP_EINVAL;
	return mpv_set_property(m->mpv, "pause", MPV_FORMAT_FLAG, &flag) < 0
		? -OSSUP_EIO : OSSUP_OK;
}

int ossup_media_seek(struct ossup_media *m, double seconds)
{
	if (!m)
		return -OSSUP_EINVAL;
	if (seconds < 0.0)
		seconds = 0.0;
	m->eof = false;
	return mpv_set_property(m->mpv, "time-pos", MPV_FORMAT_DOUBLE,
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
	return mpv_set_property(m->mpv, "volume", MPV_FORMAT_DOUBLE,
				&vol_0_100) < 0 ? -OSSUP_EIO : OSSUP_OK;
}

int ossup_media_poll(struct ossup_media *m, struct ossup_media_state *out)
{
	mpv_event *ev;
	double v = 0.0;
	int64_t iv = 0;
	int flag = 0;

	if (!m || !out)
		return -OSSUP_EINVAL;
	memset(out, 0, sizeof(*out));

	while ((ev = mpv_wait_event(m->mpv, 0.0)) &&
	       ev->event_id != MPV_EVENT_NONE) {
		if (ev->event_id == MPV_EVENT_END_FILE)
			m->eof = true;
		else if (ev->event_id == MPV_EVENT_FILE_LOADED)
			m->eof = false;
	}

	if (mpv_get_property(m->mpv, "time-pos", MPV_FORMAT_DOUBLE, &v) == 0)
		out->time_pos = v;
	if (mpv_get_property(m->mpv, "duration", MPV_FORMAT_DOUBLE, &v) == 0)
		out->duration = v;
	if (mpv_get_property(m->mpv, "volume", MPV_FORMAT_DOUBLE, &v) == 0)
		out->volume = v;
	if (mpv_get_property(m->mpv, "pause", MPV_FORMAT_FLAG, &flag) == 0)
		out->paused = flag != 0;
	if (mpv_get_property(m->mpv, "eof-reached", MPV_FORMAT_FLAG, &flag) == 0 &&
	    flag != 0)
		m->eof = true;
	if (!m->audio_only) {
		if (mpv_get_property(m->mpv, "width", MPV_FORMAT_INT64, &iv) == 0 &&
		    iv > 0)
			out->video_w = (uint32_t)iv;
		if (mpv_get_property(m->mpv, "height", MPV_FORMAT_INT64, &iv) == 0 &&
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
	mpv_render_param params[5];
	uint64_t flags;

	if (!m || !m->rctx || !bgra_buf || width == 0 || height == 0)
		return -OSSUP_EINVAL;

	stride = (size_t)width * 4U;
	if (height > SIZE_MAX / stride)
		return -OSSUP_ENOSPC;
	need = stride * (size_t)height;
	if (buf_cap < need)
		return -OSSUP_ENOSPC;

	flags = mpv_render_context_update(m->rctx);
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

	if (mpv_render_context_render(m->rctx, params) < 0)
		return -OSSUP_EIO;

	/* bgr0 leaves byte 3 undefined; force opaque alpha=0xFF for GPUI BGRA. */
	for (i = 3; i < need; i += 4)
		bgra_buf[i] = 0xFFU;
	return OSSUP_OK;
}

#else /* !OSSUP_HAVE_MPV */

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

#endif /* OSSUP_HAVE_MPV */
