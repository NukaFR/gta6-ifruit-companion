package com.gta6.ifruit;

public class HandsetTest {
    static void check(boolean ok) {
        if (!ok)
            throw new AssertionError();
    }
    public static void main(String[] args) {
        check(Handset.showCall("abc", "abc", 999, 1000, false));
        check(!Handset.showCall("abc", "abc", 1000, 1000, false));
        check(!Handset.showCall("old", "abc", 991, 1000, false));
        check(!Handset.showCall("", "", 991, 1000, false));
        check(!Handset.showCall("abc", "abc", 991, 1000, true));
        // Direction must be relative to the vehicle, with wrap through north.
        check(Handset.direction(359).equals("↑"));
        check(Handset.direction(-90).equals("←"));
        check(Handset.direction(135).equals("↘"));
        check(Handset.direction(Double.NaN).isEmpty());
        check(Handset.yawWeight(1f) == 0 && Handset.yawWeight(-1f) == 0);
        check(Handset.yawWeight(0f) == 1 && Handset.yawWeight(.9f) == 1);
        check(Handset.yawWeight(.98f) > 0 && Handset.yawWeight(.98f) < 1);
        Handset.Gyro g = new Handset.Gyro();
        float sum = 0, shake = 0;
        for (int i = 0; i < 100; i++) {
            float x = g.step((i % 2 == 0 ? 1 : -1) * .002f, .01f);
            shake += Math.abs(x);
            sum += x;
        }
        check(shake < .06 && Math.abs(sum) < .003);
        g.reset();
        sum = 0;
        for (int i = 0; i < 80; i++) sum += g.step(i < 30 ? .02f : 0f, .01f);
        check(Math.abs(sum - .60f) < .002f);
        g.reset();
        check(g.step(0, .01f) == 0);
        check(g.step(Float.NaN, .01f) == 0);
        Handset.Dedup seen = new Handset.Dedup();
        check(seen.first(3, 100));
        check(!seen.first(3, 900));
        check(seen.first(4, 910));
        check(!seen.first(3, 950));
        check(!seen.first(3, 10400));
        check(!seen.first(3, 19300));
        check(seen.first(3, 30000));
        check(!seen.first(0, 12001));
        check(!Handset.validIcon("../../secret"));
        check(!Handset.validIcon("0000000000000000"));
        check(Handset.validIcon("abcd1234000feb10"));
        System.out.println("Handset tests passed");
    }
}
