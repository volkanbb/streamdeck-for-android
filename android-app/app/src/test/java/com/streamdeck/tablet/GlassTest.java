package com.streamdeck.tablet;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

public class GlassTest {
    private static float[] hsv(int c) {
        float[] h = new float[3];
        Glass.rgbToHsv(c, h);
        return h;
    }

    @Test
    public void grayAndEmptyFallBack() {
        assertEquals(Glass.DEFAULT_ACCENT, Glass.accentOf(new int[0]));
        int[] gray = new int[100];
        java.util.Arrays.fill(gray, 0xFF808080);
        assertEquals(Glass.NEUTRAL, Glass.accentOf(gray));
        int[] black = new int[100];
        java.util.Arrays.fill(black, 0xFF050505);
        black[0] = 0xFFE53935; // küçük kırmızı yazı siyah kapağı boyamasın
        assertEquals(Glass.NEUTRAL, Glass.accentOf(black));
    }

    @Test
    public void picksSaturatedHueOverGrayAndBlack() {
        int[] px = new int[100];
        for (int i = 0; i < px.length; i++) px[i] = i < 20 ? 0xFFE53935 : i < 60 ? 0xFF202020 : 0xFF909090;
        float[] h = hsv(Glass.accentOf(px));
        assertTrue("kırmızı ton: " + h[0], h[0] < 15 || h[0] > 345);
        assertTrue(h[1] >= 0.55f && h[2] >= 0.75f);
    }

    @Test
    public void hsvRoundTrip() {
        for (int c : new int[]{0xFFE53935, 0xFF3D7BFF, 0xFF43A047, 0xFFF9A825}) {
            assertEquals(c, Glass.hsvToRgb(hsv(c)));
        }
    }
}
