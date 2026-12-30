package com.streamdeck.tablet;

import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ColorFilter;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.RadialGradient;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Shader;
import android.graphics.drawable.Drawable;

/**
 * Cam (glassmorphism) görünümü. Android 8.1'de canlı bulanıklık yok: arka plan zaten yumuşak renk
 * lekelerinden oluşur, paneller bunun üstüne yarı saydam beyaz + ince parlak kenar olarak çizilir.
 * Arka plan Drawable'dır; vurgu rengi (ör. albüm kapağından) değişince lekeler yeniden boyanır.
 */
public class Glass extends Drawable {

    static final int BASE = 0xFF0A0E1A;
    static final int DEFAULT_ACCENT = 0xFF3D7BFF;
    /** Renksiz (siyah/gri) kapaklar için. */
    static final int NEUTRAL = 0xFF9AA2B1;

    private final Paint blob = new Paint(Paint.ANTI_ALIAS_FLAG);
    private int accent = DEFAULT_ACCENT;

    public void setAccent(int c) {
        if (c == accent) return;
        accent = c;
        invalidateSelf();
    }

    @Override
    public void draw(Canvas c) {
        Rect b = getBounds();
        c.drawColor(BASE);
        float w = b.width(), h = b.height(), m = Math.max(w, h);
        spot(c, b.left + w * 0.12f, b.top + h * 0.85f, m * 0.55f, accent, 0x99);
        spot(c, b.left + w * 0.85f, b.top + h * 0.1f, m * 0.5f, shiftHue(accent, 50), 0x80);
        spot(c, b.left + w * 0.6f, b.top + h * 1.0f, m * 0.4f, shiftHue(accent, -60), 0x66);
    }

    private void spot(Canvas c, float x, float y, float r, int color, int alpha) {
        int inner = (alpha << 24) | (color & 0xFFFFFF);
        blob.setShader(new RadialGradient(x, y, r, inner, color & 0xFFFFFF, Shader.TileMode.CLAMP));
        c.drawCircle(x, y, r, blob);
    }

    @Override
    public void setAlpha(int a) {
    }

    @Override
    public void setColorFilter(ColorFilter cf) {
    }

    @Override
    public int getOpacity() {
        return PixelFormat.OPAQUE;
    }

    // ---- paneller ----

    // Ayrı sınıf: Paint ancak panel çizilince oluşur (birim testlerinde android.jar taslağı patlamasın).
    private static final class P {
        static final Paint FILL = new Paint(Paint.ANTI_ALIAS_FLAG);
        static final Paint EDGE = new Paint(Paint.ANTI_ALIAS_FLAG);

        static {
            EDGE.setStyle(Paint.Style.STROKE);
        }
    }

    /**
     * Cam panel. tint: 0 = renksiz, aksi halde panel o renge hafifçe boyanır.
     * Yalnız UI iş parçacığından çağrılır (paylaşılan Paint).
     */
    static void panel(Canvas c, RectF r, float radius, int tint, boolean pressed, float density) {
        Paint FILL = P.FILL, EDGE = P.EDGE;
        FILL.setShader(null);
        if (tint != 0) {
            FILL.setColor(withAlpha(tint, pressed ? 0xB0 : 0x70));
            c.drawRoundRect(r, radius, radius, FILL);
        }
        // üstten aşağı sönen parlaklık: camın ışık alan yüzü
        FILL.setShader(new LinearGradient(0, r.top, 0, r.bottom,
                pressed ? 0x40FFFFFF : 0x24FFFFFF, pressed ? 0x1AFFFFFF : 0x08FFFFFF,
                Shader.TileMode.CLAMP));
        c.drawRoundRect(r, radius, radius, FILL);
        FILL.setShader(null);
        EDGE.setStrokeWidth(Math.max(1, density));
        EDGE.setShader(new LinearGradient(0, r.top, 0, r.bottom, 0x66FFFFFF, 0x14FFFFFF,
                Shader.TileMode.CLAMP));
        float i = EDGE.getStrokeWidth() / 2;
        RectF e = new RectF(r.left + i, r.top + i, r.right - i, r.bottom - i);
        c.drawRoundRect(e, radius, radius, EDGE);
        EDGE.setShader(null);
    }

    static int withAlpha(int color, int alpha) {
        return (alpha << 24) | (color & 0xFFFFFF);
    }

    static int shiftHue(int color, float deg) {
        float[] hsv = new float[3];
        Color.colorToHSV(color, hsv);
        hsv[0] = (hsv[0] + deg + 360) % 360;
        return Color.HSVToColor(hsv);
    }

    /**
     * Kapaktan vurgu rengi: doygun pikseller ağırlıklı ortalanır, sonra koyu zeminde okunacak
     * parlaklığa çekilir. pixels ARGB; renksiz görselde NEUTRAL.
     */
    static int accentOf(int[] pixels) {
        double r = 0, g = 0, b = 0, wsum = 0;
        int opaque = 0, colorful = 0;
        float[] hsv = new float[3];
        for (int p : pixels) {
            if ((p >>> 24) < 0x80) continue;
            opaque++;
            int pr = (p >> 16) & 0xFF, pg = (p >> 8) & 0xFF, pb = p & 0xFF;
            int max = Math.max(pr, Math.max(pg, pb)), min = Math.min(pr, Math.min(pg, pb));
            if (max < 40) continue; // siyaha yakın: rengi yok
            double sat = (max - min) / (double) max;
            if (sat > 0.25) colorful++;
            double w = sat * sat * max;
            r += pr * w;
            g += pg * w;
            b += pb * w;
            wsum += w;
        }
        if (opaque == 0) return DEFAULT_ACCENT;
        // siyah/gri/beyaz kapak (birkaç renkli piksel dışında): mavi değil nötr gümüş
        if (wsum < 1e-6 || colorful * 25 < opaque) return NEUTRAL;
        int avg = 0xFF000000 | ((int) (r / wsum) << 16) | ((int) (g / wsum) << 8) | (int) (b / wsum);
        rgbToHsv(avg, hsv);
        if (hsv[1] < 0.15f) return NEUTRAL;
        hsv[1] = Math.max(0.55f, Math.min(0.9f, hsv[1] * 1.3f));
        hsv[2] = Math.max(0.75f, Math.min(0.95f, hsv[2]));
        return hsvToRgb(hsv);
    }

    // Color.colorToHSV birim testlerinde (android.jar taslağı) çalışmaz: saf Java karşılıkları.
    static void rgbToHsv(int c, float[] out) {
        float r = ((c >> 16) & 0xFF) / 255f, g = ((c >> 8) & 0xFF) / 255f, b = (c & 0xFF) / 255f;
        float max = Math.max(r, Math.max(g, b)), min = Math.min(r, Math.min(g, b)), d = max - min;
        float h = 0;
        if (d > 0) {
            if (max == r) h = 60 * (((g - b) / d) % 6);
            else if (max == g) h = 60 * ((b - r) / d + 2);
            else h = 60 * ((r - g) / d + 4);
        }
        out[0] = h < 0 ? h + 360 : h;
        out[1] = max == 0 ? 0 : d / max;
        out[2] = max;
    }

    static int hsvToRgb(float[] hsv) {
        float h = hsv[0], s = hsv[1], v = hsv[2];
        float c = v * s, x = c * (1 - Math.abs((h / 60) % 2 - 1)), m = v - c;
        float r, g, b;
        if (h < 60) { r = c; g = x; b = 0; }
        else if (h < 120) { r = x; g = c; b = 0; }
        else if (h < 180) { r = 0; g = c; b = x; }
        else if (h < 240) { r = 0; g = x; b = c; }
        else if (h < 300) { r = x; g = 0; b = c; }
        else { r = c; g = 0; b = x; }
        return 0xFF000000 | (Math.round((r + m) * 255) << 16) | (Math.round((g + m) * 255) << 8)
                | Math.round((b + m) * 255);
    }
}
