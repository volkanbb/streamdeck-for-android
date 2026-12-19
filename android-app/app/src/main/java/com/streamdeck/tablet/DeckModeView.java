package com.streamdeck.tablet;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.os.SystemClock;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;

/**
 * Tam ekran Stream Deck modu. Sol sütun (~%40): "ekrana dön" çubuğu, PC durum kartları, mini oynatıcı.
 * Sağ (~%60): çok satırlı tuş ızgarası. Yerleşim yalnız boyut değişince yapılır; saniyelik güncelleme invalidate.
 */
public class DeckModeView extends ViewGroup {

    public interface Listener {
        void onBack();

        /** 0 önceki, 1 oynat/duraklat, 2 sonraki. */
        void onMedia(int cmd);
    }

    static final int BG = 0xFF10151A;
    static final int CARD = 0xFF1C242B;

    private final float d;
    private final BackBar back;
    private final StatsView stats;
    private final PlayerView player;
    private final DeckView deck;
    private Listener listener;

    public DeckModeView(Context c) {
        super(c);
        d = c.getResources().getDisplayMetrics().density;
        setBackgroundColor(BG);
        setClickable(true); // arkadaki görüntüye dokunuş sızmasın
        back = new BackBar(c);
        stats = new StatsView(c);
        player = new PlayerView(c);
        deck = new DeckView(c);
        deck.setGrid(true);
        addView(back);
        addView(stats);
        addView(player);
        addView(deck);
    }

    public DeckView deck() {
        return deck;
    }

    public void setListener(Listener l) {
        listener = l;
    }

    public void setStatus(PcStatus s) {
        stats.s = s;
        stats.invalidate();
        player.setStatus(s);
    }

    @Override
    protected void onMeasure(int wSpec, int hSpec) {
        setMeasuredDimension(resolveSize(0, wSpec), resolveSize(0, hSpec));
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        int w = r - l, h = b - t;
        int lw = (int) (w * 0.4f);
        int backH = (int) (52 * d);
        int statsH = (int) ((h - backH) * 0.45f);
        place(back, 0, 0, lw, backH);
        place(stats, 0, backH, lw, backH + statsH);
        place(player, 0, backH + statsH, lw, h);
        place(deck, lw, 0, w, h);
    }

    private static void place(View v, int l, int t, int r, int b) {
        v.measure(MeasureSpec.makeMeasureSpec(r - l, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(b - t, MeasureSpec.EXACTLY));
        v.layout(l, t, r, b);
    }

    static String fit(String s, Paint p, float maxW) {
        int n = p.breakText(s, true, maxW, null);
        return n >= s.length() ? s : s.substring(0, Math.max(0, n - 1)) + "…";
    }

    static void chevrons(Canvas c, Path path, Paint p, float cx, float cy, float w, float h,
                         boolean right) {
        for (int i = 0; i < 2; i++) {
            float x = cx + (i - 0.5f) * w * 1.2f;
            path.reset();
            float s = right ? -w : w;
            path.moveTo(x + s, cy - h);
            path.lineTo(x - s, cy);
            path.lineTo(x + s, cy + h);
            c.drawPath(path, p);
        }
    }

    // ---- "ekrana dön" çubuğu ----
    private class BackBar extends View {
        private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint txt = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Path path = new Path();
        private final RectF r = new RectF();
        private boolean down;

        BackBar(Context c) {
            super(c);
            txt.setColor(0xFFFFFFFF);
            txt.setTextSize(18 * d);
            txt.setFakeBoldText(true);
            txt.setTextAlign(Paint.Align.CENTER);
            fill.setStyle(Paint.Style.FILL);
        }

        @Override
        protected void onDraw(Canvas c) {
            float p = 6 * d;
            r.set(p, p, getWidth() - p, getHeight() - p);
            fill.setColor(down ? 0xFF2E7D9A : 0xFF1F5F7A);
            c.drawRoundRect(r, 10 * d, 10 * d, fill);
            c.drawText("Ekrana dön", r.centerX() - 12 * d,
                    r.centerY() - (txt.ascent() + txt.descent()) / 2, txt);
            fill.setStyle(Paint.Style.STROKE);
            fill.setStrokeWidth(2.5f * d);
            fill.setStrokeCap(Paint.Cap.ROUND);
            fill.setStrokeJoin(Paint.Join.ROUND);
            fill.setColor(0xFFFFFFFF);
            chevrons(c, path, fill, r.right - 28 * d, r.centerY(), 6 * d, 11 * d, true);
            fill.setStyle(Paint.Style.FILL);
        }

        @Override
        public boolean onTouchEvent(MotionEvent e) {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    down = true;
                    invalidate();
                    return true;
                case MotionEvent.ACTION_UP:
                    boolean in = e.getX() >= 0 && e.getX() <= getWidth()
                            && e.getY() >= 0 && e.getY() <= getHeight();
                    down = false;
                    invalidate();
                    if (in && listener != null) listener.onBack();
                    return true;
                case MotionEvent.ACTION_CANCEL:
                    down = false;
                    invalidate();
                    return true;
                default:
                    return true;
            }
        }
    }

    // ---- PC durum kartları (2 sütun x 3 satır) ----
    private class StatsView extends View {
        PcStatus s;
        private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint label = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint value = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF r = new RectF();

        StatsView(Context c) {
            super(c);
            label.setColor(0xFF90A4AE);
            label.setTextSize(13 * d);
            value.setColor(0xFFFFFFFF);
            value.setTextSize(24 * d);
            value.setFakeBoldText(true);
        }

        @Override
        protected void onDraw(Canvas c) {
            PcStatus p = s != null ? s : new PcStatus();
            float g = 6 * d;
            float cw = (getWidth() - 3 * g) / 2, ch = (getHeight() - 4 * g) / 3;
            String ramSub = Double.isNaN(p.ramUsed) || Double.isNaN(p.ramTotal) ? null
                    : String.format("%.1f/%.1f GB", p.ramUsed, p.ramTotal);
            String gpuSub = Double.isNaN(p.gpuTemp) ? null : String.format("%.0f°C", p.gpuTemp);
            card(c, 0, g, cw, ch, "CPU", pct(p.cpu), null, p.cpu);
            card(c, 1, g, cw, ch, "CPU SICAKLIK", deg(p.temp), null, p.temp);
            card(c, 2, g, cw, ch, "RAM", pct(p.ram), ramSub, p.ram);
            card(c, 3, g, cw, ch, "GPU", pct(p.gpu), gpuSub, p.gpu);
            card(c, 4, g, cw, ch, "AĞ ↓", PcStatus.fmtRate(p.netRx), null, Double.NaN);
            card(c, 5, g, cw, ch, "AĞ ↑", PcStatus.fmtRate(p.netTx), null, Double.NaN);
        }

        private String pct(double v) {
            return Double.isNaN(v) ? "—" : String.format("%.0f%%", v);
        }

        private String deg(double v) {
            return Double.isNaN(v) ? "—" : String.format("%.0f°C", v);
        }

        private void card(Canvas c, int i, float g, float cw, float ch, String name, String val,
                          String sub, double frac100) {
            float x = g + (i % 2) * (cw + g), y = g + (i / 2) * (ch + g);
            r.set(x, y, x + cw, y + ch);
            fill.setColor(CARD);
            c.drawRoundRect(r, 8 * d, 8 * d, fill);
            float in = 8 * d;
            c.drawText(name, x + in, y + in - label.ascent(), label);
            if (sub != null) {
                label.setTextAlign(Paint.Align.RIGHT);
                c.drawText(sub, x + cw - in, y + in - label.ascent(), label);
                label.setTextAlign(Paint.Align.LEFT);
            }
            c.drawText(val, x + in, y + ch - 19 * d, value);
            if (!Double.isNaN(frac100)) {
                float f = (float) Math.max(0, Math.min(1, frac100 / 100));
                float bh = 5 * d, by = y + ch - in + 1 * d;
                fill.setColor(0xFF2B363F);
                c.drawRect(x + in, by - bh, x + cw - in, by, fill);
                fill.setColor(f < 0.6f ? 0xFF4CAF50 : f < 0.85f ? 0xFFFFB300 : 0xFFE53935);
                c.drawRect(x + in, by - bh, x + in + f * (cw - 2 * in), by, fill);
            }
        }
    }

    // ---- mini oynatıcı ----
    private class PlayerView extends View {
        private PcStatus s;
        private long stamp;
        private int pressed = -1;
        private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint txt = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Path path = new Path();
        private final RectF r = new RectF();
        private final RectF[] btn = {new RectF(), new RectF(), new RectF()};
        private final Runnable tick = new Runnable() {
            public void run() {
                invalidate();
                if (s != null && s.hasMedia && s.playing()) postDelayed(this, 1000);
            }
        };

        PlayerView(Context c) {
            super(c);
        }

        void setStatus(PcStatus st) {
            s = st;
            stamp = SystemClock.elapsedRealtime();
            removeCallbacks(tick);
            tick.run();
        }

        @Override
        protected void onDetachedFromWindow() {
            removeCallbacks(tick);
            super.onDetachedFromWindow();
        }

        @Override
        protected void onSizeChanged(int w, int h, int ow, int oh) {
            float bw = Math.min(96 * d, (w - 4 * 12 * d) / 3), bh = Math.min(76 * d, h * 0.28f);
            float gap = 12 * d, x = (w - 3 * bw - 2 * gap) / 2, y = h - bh - 10 * d;
            for (int i = 0; i < 3; i++) {
                btn[i].set(x + i * (bw + gap), y, x + i * (bw + gap) + bw, y + bh);
            }
        }

        @Override
        protected void onDraw(Canvas c) {
            float w = getWidth(), p = 12 * d;
            r.set(6 * d, 0, w - 6 * d, getHeight() - 6 * d);
            fill.setColor(CARD);
            c.drawRoundRect(r, 8 * d, 8 * d, fill);
            boolean has = s != null && s.hasMedia;
            txt.setTextAlign(Paint.Align.LEFT);
            txt.setFakeBoldText(true);
            txt.setColor(0xFFFFFFFF);
            txt.setTextSize(24 * d);
            float y = 12 * d - txt.ascent();
            c.drawText(fit(has && s.title != null ? s.title : "Çalan medya yok", txt, w - 2 * p),
                    p, y, txt);
            txt.setFakeBoldText(false);
            if (has) {
                txt.setTextSize(17 * d);
                txt.setColor(0xFFCFD8DC);
                y += 6 * d - txt.ascent();
                if (s.artist != null) c.drawText(fit(s.artist, txt, w - 2 * p), p, y, txt);
                txt.setTextSize(13 * d);
                txt.setColor(0xFF78909C);
                y += 4 * d - txt.ascent();
                if (s.player != null) c.drawText(fit(s.player, txt, w - 2 * p), p, y, txt);
            }
            // ilerleme
            double len = has ? s.len : Double.NaN, pos = has ? s.pos : Double.NaN;
            if (has && s.playing() && !Double.isNaN(pos)) {
                pos += (SystemClock.elapsedRealtime() - stamp) / 1000.0;
                if (!Double.isNaN(len)) pos = Math.min(pos, len);
            }
            float py = btn[0].top - 40 * d;
            fill.setColor(0xFF2B363F);
            c.drawRect(p, py, w - p, py + 6 * d, fill);
            if (!Double.isNaN(pos) && !Double.isNaN(len) && len > 0) {
                fill.setColor(0xFF29B6F6);
                c.drawRect(p, py, p + (float) (pos / len) * (w - 2 * p), py + 6 * d, fill);
            }
            txt.setTextSize(14 * d);
            txt.setColor(0xFFB0BEC5);
            c.drawText(PcStatus.fmtTime(pos), p, py + 24 * d, txt);
            txt.setTextAlign(Paint.Align.RIGHT);
            c.drawText(PcStatus.fmtTime(len), w - p, py + 24 * d, txt);
            // düğmeler
            boolean playing = has && s.playing();
            for (int i = 0; i < 3; i++) {
                fill.setColor(pressed == i ? 0xFF4A5A66 : i == 1 ? 0xFF1F5F7A : 0xFF2B363F);
                c.drawRoundRect(btn[i], 12 * d, 12 * d, fill);
                fill.setColor(0xFFFFFFFF);
                icon(c, i, playing, btn[i].centerX(), btn[i].centerY(), btn[i].height() * 0.26f);
            }
        }

        private void icon(Canvas c, int i, boolean playing, float cx, float cy, float s) {
            path.reset();
            if (i == 1 && playing) {
                c.drawRect(cx - s, cy - s, cx - s * 0.3f, cy + s, fill);
                c.drawRect(cx + s * 0.3f, cy - s, cx + s, cy + s, fill);
            } else if (i == 1) {
                path.moveTo(cx - s * 0.8f, cy - s);
                path.lineTo(cx + s, cy);
                path.lineTo(cx - s * 0.8f, cy + s);
                path.close();
                c.drawPath(path, fill);
            } else {
                float k = i == 0 ? 1 : -1; // yön: önceki sola (|◀), sonraki sağa (▶|) bakar
                path.moveTo(cx + k * s * 0.9f, cy - s);
                path.lineTo(cx - k * s * 0.5f, cy);
                path.lineTo(cx + k * s * 0.9f, cy + s);
                path.close();
                c.drawPath(path, fill);
                float bx = cx - k * s * 0.7f;
                c.drawRect(bx - s * 0.18f, cy - s, bx + s * 0.18f, cy + s, fill);
            }
        }

        private int hit(MotionEvent e) {
            for (int i = 0; i < 3; i++) if (btn[i].contains(e.getX(), e.getY())) return i;
            return -1;
        }

        @Override
        public boolean onTouchEvent(MotionEvent e) {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    pressed = hit(e);
                    invalidate();
                    return true;
                case MotionEvent.ACTION_UP:
                    int i = pressed;
                    pressed = -1;
                    invalidate();
                    if (i >= 0 && i == hit(e) && listener != null) {
                        playSoundEffect(android.view.SoundEffectConstants.CLICK);
                        listener.onMedia(i);
                    }
                    return true;
                case MotionEvent.ACTION_CANCEL:
                    pressed = -1;
                    invalidate();
                    return true;
                default:
                    return true;
            }
        }
    }
}
