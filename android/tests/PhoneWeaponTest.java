package com.gta6.ifruit;

public final class PhoneWeaponTest {
    private static void check(boolean ok, String msg) {
        if (!ok) throw new AssertionError(msg);
    }

    private static boolean near(float a, float b, float eps) {
        return Math.abs(a - b) <= eps;
    }

    public static void main(String[] args) {
        // 1. Neutral anchor and bounded clamping
        PhoneWeaponSensor s = new PhoneWeaponSensor();
        s.reset(1000L);
        check(s.onOrientation(1000L, 1.0f, 0.2f, -0.3f) == null, "first sample anchors neutral");
        check(s.onOrientation(1008L, 1.2f, 0.2f, -0.3f) == null, "coalesces within 16ms");
        PhoneWeaponSensor.Sample pose = s.onOrientation(1020L, 3.0f, 2.0f, -2.0f);
        check(pose != null && !pose.swing, "emits pose after interval");
        check(near(pose.yaw, PhoneWeaponSensor.MAX_YAW, 0.03f), "clamps yaw to +45 deg");
        check(near(pose.pitch, PhoneWeaponSensor.MAX_PITCH, 0.03f), "clamps pitch to +35 deg");
        check(near(pose.roll, -PhoneWeaponSensor.MAX_ROLL, 0.03f), "clamps roll to -45 deg");

        // 2. Pickup grace blocks early swings
        s.onLinearAccel(1100L, 10f, 0f, 0f);
        check(s.onGyro(1100L, 0f, 0f, 10f) == null, "grace period blocks swing");

        // 3. Combined gyro + accel triggers swing after grace
        s.onLinearAccel(1500L, 7.0f, 0f, 0f);
        PhoneWeaponSensor.Sample swing = s.onGyro(1500L, 0f, 0f, -6.0f);
        check(swing != null && swing.swing, "combined threshold triggers swing");
        check(near(swing.sx, 1.0f, 1e-4f) && near(swing.sy, 0.0f, 1e-4f), "direction derived from -gz,gx");
        check(swing.strength >= 0.25f && swing.strength <= 1.0f, "strength clamped");
        String json = swing.toJson(7L);
        check(json.contains("\"t\":\"phone_motion\"") && json.contains("\"swing\":1")
                && json.contains("\"route_id\":7"), "json format valid");

        // 4. Cooldown blocks immediate re-trigger
        s.onLinearAccel(1700L, 12f, 0f, 0f);
        check(s.onGyro(1700L, 0f, 0f, 12f) == null, "cooldown blocks rapid re-swing");

        // 5. High gyro alone triggers after cooldown even with zero accel
        PhoneWeaponSensor.Sample solo = s.onGyro(1900L, 9.0f, 0f, 0f);
        check(solo != null && solo.swing, "high gyro alone triggers swing");
        check(near(solo.sx, 0.0f, 1e-4f) && near(solo.sy, 1.0f, 1e-4f), "vertical flick direction");
        check(solo.strength > 0.55f, "strength scales with angular velocity");

        // 6. Combined below accel threshold does not trigger
        check(s.onGyro(2500L, 6.0f, 0f, 0f) == null, "moderate gyro without accel stays idle");

        // 7. Gentle auto-recenter moves neutral toward sustained hold when still
        PhoneWeaponSensor r = new PhoneWeaponSensor();
        r.reset(0L);
        r.onOrientation(0L, 0f, 0f, 0f);
        PhoneWeaponSensor.Sample first = r.onOrientation(20L, 0.5f, 0f, 0f);
        PhoneWeaponSensor.Sample later = first;
        for (int i = 2; i < 40; i++) {
            PhoneWeaponSensor.Sample next = r.onOrientation(i * 20L, 0.5f, 0f, 0f);
            if (next != null) later = next;
        }
        check(later.yaw < first.yaw, "neutral auto-recenters when gyro is calm");

        System.out.println("PhoneWeaponTest OK");
    }
}
