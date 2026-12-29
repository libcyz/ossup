/* SPDX-License-Identifier: Apache-2.0 */
#ifndef OSSUP_INTERNAL_BUF_H
#define OSSUP_INTERNAL_BUF_H

#include <stddef.h>

/*
 * Reusable growable byte buffer. Always keeps a trailing NUL byte once
 * allocated so callers can inspect data as a C string without extra copies.
 */
struct ossup_buf {
	char *data;
	size_t len;
	size_t cap;
};

#define OSSUP_BUF_INIT { NULL, 0, 0 }

void ossup_buf_reset(struct ossup_buf *b);
void ossup_buf_free(struct ossup_buf *b);
int ossup_buf_reserve(struct ossup_buf *b, size_t extra);
int ossup_buf_append(struct ossup_buf *b, const void *src, size_t n);
int ossup_buf_append_str(struct ossup_buf *b, const char *s);
int ossup_buf_appendf(struct ossup_buf *b, const char *fmt, ...);

/* Copy NUL-terminated string into fixed buffer; always NUL-terminates. */
void ossup_strlcpy(char *dst, const char *src, size_t cap);

#endif /* OSSUP_INTERNAL_BUF_H */
