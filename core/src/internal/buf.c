/* SPDX-License-Identifier: Apache-2.0 */
#include "internal/buf.h"
#include "ossup.h"

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BUF_MIN_CAP 256

void ossup_buf_reset(struct ossup_buf *b)
{
	b->len = 0;
	if (b->data)
		b->data[0] = '\0';
}

void ossup_buf_free(struct ossup_buf *b)
{
	free(b->data);
	b->data = NULL;
	b->len = 0;
	b->cap = 0;
}

/*
 * Grow capacity exponentially so repeated appends stay amortized O(1)
 * while preserving the old buffer on allocation failure.
 */
int ossup_buf_reserve(struct ossup_buf *b, size_t extra)
{
	size_t need, next;
	char *p;

	if (extra > SIZE_MAX - b->len - 1)
		return -OSSUP_ENOMEM;
	need = b->len + extra + 1;
	if (need <= b->cap)
		return OSSUP_OK;

	next = b->cap ? b->cap : BUF_MIN_CAP;
	while (next < need) {
		if (next > SIZE_MAX / 2) {
			next = need;
			break;
		}
		next *= 2;
	}

	p = realloc(b->data, next);
	if (!p)
		return -OSSUP_ENOMEM;

	b->data = p;
	b->cap = next;
	return OSSUP_OK;
}

int ossup_buf_append(struct ossup_buf *b, const void *src, size_t n)
{
	int ret;

	if (!n)
		return OSSUP_OK;
	ret = ossup_buf_reserve(b, n);
	if (ret < 0)
		return ret;

	memcpy(b->data + b->len, src, n);
	b->len += n;
	b->data[b->len] = '\0';
	return OSSUP_OK;
}

int ossup_buf_append_str(struct ossup_buf *b, const char *s)
{
	if (!s)
		return OSSUP_OK;
	return ossup_buf_append(b, s, strlen(s));
}

/*
 * Format directly into the buffer tail with a two-pass vsnprintf fallback
 * only when the remaining capacity is insufficient.
 */
int ossup_buf_appendf(struct ossup_buf *b, const char *fmt, ...)
{
	va_list ap, ap2;
	size_t avail;
	int n, ret;

	ret = ossup_buf_reserve(b, 64);
	if (ret < 0)
		return ret;

	avail = b->cap - b->len;
	va_start(ap, fmt);
	va_copy(ap2, ap);
	n = vsnprintf(b->data + b->len, avail, fmt, ap);
	va_end(ap);

	if (n < 0) {
		va_end(ap2);
		return -OSSUP_EINVAL;
	}

	if ((size_t)n >= avail) {
		ret = ossup_buf_reserve(b, (size_t)n);
		if (ret < 0) {
			va_end(ap2);
			return ret;
		}
		vsnprintf(b->data + b->len, b->cap - b->len, fmt, ap2);
	}
	va_end(ap2);

	b->len += (size_t)n;
	return OSSUP_OK;
}

void ossup_strlcpy(char *dst, const char *src, size_t cap)
{
	size_t len;

	if (!dst || !cap)
		return;
	if (!src) {
		dst[0] = '\0';
		return;
	}

	len = strlen(src);
	if (len >= cap)
		len = cap - 1;
	memcpy(dst, src, len);
	dst[len] = '\0';
}
