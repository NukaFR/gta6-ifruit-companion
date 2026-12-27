package com.gta6.ifruit;

import java.util.Locale;

/**
 * Pure-Java state machine for gyro/accelerometer phone weapon mode.
 *
 * Tracks bounded relative orientation (yaw, pitch, roll) with gentle auto-recenter when still,
 * and triggers automatic melee swing events once angular velocity (and linear acceleration)
 * exceed tuned thresholds after pickup grace and cooldown windows.
 */
final class PhoneWeaponSensor {
    static final long GRACE_MS = 450L;
    static final long COOLDOWN_MS = 380L;
    static final long SEND_INTERVAL_MS = 16L;
    static final long ACCEL_WINDOW_MS = 120L;

    static final float MAX_YAW = (float) Math.toRadians(45.0);
    static final float MAX_PITCH = (float) Math.toRadians(35.0);
    static final float MAX_ROLL = (float) Math.toRadians(45.0);

    static final float RECENTER_GYRO_MAX = 0.35f;
    static final float RECENTER_RATE = 0.015f;

    static final float SWING_GYRO_COMBINED = 5.5f;
    static final float SWING_ACCEL_COMBINED = 6.5f;
    static final float SWING_GYRO_ONLY = 8.0f;

    static final class Sample {
        final float yaw;
        final float pitch;
        final float roll;
        final boolean swing;
        final float sx;
        final float sy;
        final float strength;

        Sample(float yaw, float pitch, float roll, boolean swing, float sx, float sy, float strength) {
            this.yaw = yaw;
            this.pitch = pitch;
            this.roll = roll;
            this.swing = swing;
            this.sx = sx;
            this.sy = sy;
            this.strength = strength;
        }

        String toJson(long routeId) {
            return String.format(Locale.US,
                    "{\"t\":\"phone_motion\",\"yaw\":%.4f,\"pitch\":%.4f,\"roll\":%.4f,"
                            + "\"swing\":%d,\"sx\":%.4f,\"sy\":%.4f,\"strength\":%.4f%s}",
                    yaw, pitch, roll, swing ? 1 : 0, sx, sy, strength,
                    routeId == 0 ? "" : ",\"route_id\":" + routeId);
        }
    }

    private long startedAtMs;
    private long lastSendMs;
    private long lastSwingMs;
    private long lastAccelAtMs;

    private boolean haveNeutral;
    private float neutralYaw;
    private float neutralPitch;
    private float neutralRoll;

    private float yaw;
    private float pitch;
    private float roll;

    private float lastGyroMag;
    private float peakAccelMag;

    void reset(long nowMs) {
        startedAtMs = nowMs;
        lastSendMs = 0L;
        lastSwingMs = 0L;
        lastAccelAtMs = 0L;
        haveNeutral = false;
        neutralYaw = neutralPitch = neutralRoll = 0f;
        yaw = pitch = roll = 0f;
        lastGyroMag = 0f;
        peakAccelMag = 0f;
    }

    Sample onOrientation(long nowMs, float absYaw, float absPitch, float absRoll) {
        if (!Float.isFinite(absYaw) || !Float.isFinite(absPitch) || !Float.isFinite(absRoll)) {
            return null;
        }
        if (!haveNeutral) {
            neutralYaw = absYaw;
            neutralPitch = absPitch;
            neutralRoll = absRoll;
            haveNeutral = true;
            lastSendMs = nowMs;
            return null;
        }
        float dy = wrapAngle(absYaw - neutralYaw);
        float dp = wrapAngle(absPitch - neutralPitch);
        float dr = wrapAngle(absRoll - neutralRoll);

        if (lastGyroMag < RECENTER_GYRO_MAX) {
            neutralYaw = wrapAngle(neutralYaw + dy * RECENTER_RATE);
            neutralPitch = wrapAngle(neutralPitch + dp * RECENTER_RATE);
            neutralRoll = wrapAngle(neutralRoll + dr * RECENTER_RATE);
            dy = wrapAngle(absYaw - neutralYaw);
            dp = wrapAngle(absPitch - neutralPitch);
            dr = wrapAngle(absRoll - neutralRoll);
        }

        yaw = clamp(dy, -MAX_YAW, MAX_YAW);
        pitch = clamp(dp, -MAX_PITCH, MAX_PITCH);
        roll = clamp(dr, -MAX_ROLL, MAX_ROLL);

        if (lastSendMs != 0L && nowMs - lastSendMs < SEND_INTERVAL_MS) {
            return null;
        }
        lastSendMs = nowMs;
        return new Sample(yaw, pitch, roll, false, 0f, 0f, 0f);
    }

    void onLinearAccel(long nowMs, float ax, float ay, float az) {
        if (!Float.isFinite(ax) || !Float.isFinite(ay) || !Float.isFinite(az)) {
            return;
        }
        float mag = (float) Math.sqrt(ax * ax + ay * ay + az * az);
        if (nowMs - lastAccelAtMs > ACCEL_WINDOW_MS || mag >= peakAccelMag) {
            peakAccelMag = mag;
            lastAccelAtMs = nowMs;
        }
    }

    Sample onGyro(long nowMs, float gx, float gy, float gz) {
        if (!Float.isFinite(gx) || !Float.isFinite(gy) || !Float.isFinite(gz)) {
            return null;
        }
        float mag = (float) Math.sqrt(gx * gx + gy * gy + gz * gz);
        lastGyroMag = mag;
        if (lastAccelAtMs != 0L && nowMs - lastAccelAtMs > ACCEL_WINDOW_MS) {
            peakAccelMag = 0f;
        }
        if (nowMs - startedAtMs < GRACE_MS) {
            return null;
        }
        if (lastSwingMs != 0L && nowMs - lastSwingMs < COOLDOWN_MS) {
            return null;
        }
        boolean triggered = (mag >= SWING_GYRO_COMBINED && peakAccelMag >= SWING_ACCEL_COMBINED)
                || mag >= SWING_GYRO_ONLY;
        if (!triggered) {
            return null;
        }
        float sx = -gz;
        float sy = gx;
        float dirMag = (float) Math.sqrt(sx * sx + sy * sy);
        if (dirMag > 1e-4f) {
            sx /= dirMag;
            sy /= dirMag;
        } else {
            sx = 0f;
            sy = 1f;
        }
        float strength = clamp((mag - 4.5f) / 7.5f, 0.25f, 1.0f);
        lastSwingMs = nowMs;
        lastSendMs = nowMs;
        peakAccelMag = 0f;
        return new Sample(yaw, pitch, roll, true, sx, sy, strength);
    }

    static float wrapAngle(float radians) {
        float a = radians;
        while (a > Math.PI) a -= (float) (2.0 * Math.PI);
        while (a < -Math.PI) a += (float) (2.0 * Math.PI);
        return a;
    }

    static float clamp(float value, float min, float max) {
        return Math.max(min, Math.min(max, value));
    }
}
