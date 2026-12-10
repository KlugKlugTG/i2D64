/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
package org.i2d64;

/** Detects a stalled launch or frame loop from guest progress reported by JNI. */
final class SessionWatchdog {
    private static final long EXTRACT_TIMEOUT_MS = 300_000L;
    private static final long BOOT_TIMEOUT_MS = 60_000L;
    private static final long FRAME_TIMEOUT_MS = 15_000L;

    private String stage;
    private String frames;
    private String activity;
    private long stageStartedAt;
    private long frameChangedAt;

    void reset() {
        stage = null;
    }

    String check(String progress, boolean paused, long now) {
        if (paused || progress == null || progress.isEmpty()) {
            reset();
            return null;
        }
        String[] fields = progress.split(" ");
        if (fields.length != 4) return null;
        if (!fields[0].equals(stage)) {
            stage = fields[0];
            stageStartedAt = now;
            frameChangedAt = now;
            frames = fields[1];
            activity = fields[3];
        } else {
            if (!fields[1].equals(frames)) {
                frames = fields[1];
                frameChangedAt = now;
            }
            // Ongoing guest->host activity means the boot is busy, not
            // deadlocked (Unity engines take minutes of API traffic before
            // the first frame). Only a *frozen* guest times out.
            if (!fields[3].equals(activity)) {
                activity = fields[3];
                if ("0".equals(fields[2])) {
                    stageStartedAt = now;
                }
            }
        }

        if ("1".equals(stage) && now - stageStartedAt >= EXTRACT_TIMEOUT_MS) {
            return "Boot timed out while extracting the IPA after 5 minutes.";
        }
        if ("2".equals(stage) && now - stageStartedAt >= BOOT_TIMEOUT_MS) {
            return "Boot timed out while reading the bundle or loading its executable after 60 seconds.";
        }
        if (!"3".equals(stage)) return null;
        if ("0".equals(fields[2]) && now - stageStartedAt >= BOOT_TIMEOUT_MS) {
            return "Boot timed out after 60 seconds without guest activity or a visible frame.";
        }
        if ("1".equals(fields[2]) && now - frameChangedAt >= FRAME_TIMEOUT_MS) {
            return "The game stopped completing frames for 15 seconds.";
        }
        return null;
    }
}
