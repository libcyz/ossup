/* SPDX-License-Identifier: Apache-2.0 */
#define _POSIX_C_SOURCE 200809L

#include "internal/client.h"
#include "internal/pal.h"
#include "ossup.h"

#include <assert.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#ifndef _WIN32
#include <sys/stat.h>
#include <unistd.h>
#endif

static void test_transfer_progress_parser(void)
{
	struct ossup_progress_line pl;

	/* ossutil 2.x progress output */
	ossup_parse_transfer_line(
		"Total 8 files, 12 B, 1 dirs, Upload done:(2 objects) failed:(0 objects)",
		&pl);
	assert(pl.is_progress);
	assert(pl.has_total && pl.total_num == 8);
	assert(pl.has_ok && pl.ok_num == 2);
	assert(pl.has_percent && fabs(pl.percent - 25.0) < 0.01);

	/* failed:( must never be parsed as done:( */
	ossup_parse_transfer_line(
		"Total 4 files, 12 B, 1 dirs, Upload done:(0 objects) failed:(4 objects, 12 B)",
		&pl);
	assert(pl.has_ok && pl.ok_num == 0);
	assert(pl.has_percent && fabs(pl.percent - 0.0) < 0.01);

	/* ossutil 1.x output with explicit percent and speed */
	ossup_parse_transfer_line(
		"Total num: 10, size: 100. OK num: 5. 50% speed: 1.2 MB/s",
		&pl);
	assert(pl.has_total && pl.total_num == 10);
	assert(pl.has_ok && pl.ok_num == 5);
	assert(pl.has_percent && fabs(pl.percent - 50.0) < 0.01);
	assert(strcmp(pl.speed, "1.2 MB/s") == 0);

	/* ossutil 2.x bare speed */
	ossup_parse_transfer_line("copying 3.5 MiB/s", &pl);
	assert(pl.is_progress);
	assert(strcmp(pl.speed, "3.5 MiB/s") == 0);

	/* Plain log line must not register as progress */
	ossup_parse_transfer_line("Error: NoSuchBucket", &pl);
	assert(!pl.is_progress);
	printf("  PASS  test_transfer_progress_parser\n");
}

#ifndef _WIN32
static void test_transfer_subprocess_e2e(void)
{
	const char *script_path = "/tmp/ossup_mock_ossutil.sh";
	const char *script =
		"#!/bin/sh\n"
		"printf 'Total 10 files, 100 B, Upload done:(5 objects) 12.5 MiB/s\\r'\n"
		"printf 'Total 10 files, 100 B, Upload done:(10 objects) 24.0 MiB/s\\n'\n"
		"exit 0\n";
	struct ossup_cfg cfg;
	struct ossup_transfer_req req = { 0 };
	struct ossup_transfer *x = NULL;
	struct ossup_transfer_status st = { 0 };
	int tries = 0;

	assert(ossup_pal_write_file_0600(script_path, script, strlen(script)) == OSSUP_OK);
	assert(chmod(script_path, 0700) == 0);

	ossup_cfg_init(&cfg);
	ossup_strlcpy(cfg.access_key_id, "AK_TEST", sizeof(cfg.access_key_id));
	ossup_strlcpy(cfg.access_key_secret, "SK_TEST", sizeof(cfg.access_key_secret));
	ossup_strlcpy(cfg.endpoint, "oss-cn-hangzhou.aliyuncs.com", sizeof(cfg.endpoint));

	req.source = "oss://demo/a.bin";
	req.target = "/tmp/a.bin";
	req.ossutil_path = script_path;
	req.jobs = 4;
	req.parallel = 2;
	req.part_size_mb = 10;

	assert(ossup_transfer_start(&cfg, &req, &x) == OSSUP_OK);
	while (tries++ < 200) {
		struct timespec ts = { 0, 10000000L };
		assert(ossup_transfer_poll(x, &st) == OSSUP_OK);
		if (st.state != OSSUP_XFER_RUNNING)
			break;
		nanosleep(&ts, NULL);
	}
	assert(st.state == OSSUP_XFER_DONE);
	assert(st.exit_code == 0);
	assert(st.total_num == 10);
	assert(st.ok_num == 10);
	assert(fabs(st.percent - 100.0) < 0.01);
	assert(strcmp(st.speed, "24.0 MiB/s") == 0);

	ossup_transfer_destroy(x);
	(void)ossup_pal_remove_file(script_path);
	printf("  PASS  test_transfer_subprocess_e2e\n");
}
#endif

static void test_media_lifecycle(void)
{
	struct ossup_media *audio = NULL, *video = NULL;
	struct ossup_media_state st = { 0 };

	if (!ossup_media_available()) {
		printf("  SKIP  test_media_lifecycle (libmpv not built)\n");
		return;
	}

	assert(ossup_media_create(true, &audio) == OSSUP_OK);
	assert(ossup_media_set_volume(audio, 75.0) == OSSUP_OK);
	assert(ossup_media_set_pause(audio, true) == OSSUP_OK);
	assert(ossup_media_poll(audio, &st) == OSSUP_OK);
	assert(st.paused);
	assert(fabs(st.volume - 75.0) < 1.0);
	ossup_media_destroy(audio);

	assert(ossup_media_create(false, &video) == OSSUP_OK);
	assert(ossup_media_poll(video, &st) == OSSUP_OK);
	assert(!st.has_video);
	ossup_media_destroy(video);

	printf("  PASS  test_media_lifecycle\n");
}

int main(void)
{
	printf("Running libossup Phase 5 tests...\n");
	test_transfer_progress_parser();
#ifndef _WIN32
	test_transfer_subprocess_e2e();
#endif
	test_media_lifecycle();
	printf("All Phase 5 tests passed.\n");
	return 0;
}
