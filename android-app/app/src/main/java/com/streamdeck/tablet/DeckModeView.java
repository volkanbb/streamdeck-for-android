package com.streamdeck.tablet;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.os.SystemClock;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;

/**
 * Tam ekran Stream Deck modu, cam görünüm. Sol sütun (~%40): "ekrana dön" çubuğu, PC durum kartları,
 * mini oynatıcı (kapak, ilerleme, düğmeler, uygulamanın kendi ses sürgüsü). Sağ: tuş ızgarası.
 * Arka plan ve oynatıcı, çalan parçanın kapağından çıkarılan renge boyanır.
 */
public class DeckModeView extends ViewGroup {

    public interface Listener {
        void onBack();

        /** 0 önceki, 1 oynat/duraklat, 2 sonraki. */
        void onMedia(int cmd);

        /** Çalan uygulamanın ses düzeyi, 0–100. */
        void onAppVolume(int percent);
    }

    private final float d;
    private final Glass bg = new Glass();
    private final BackBar back;
    private final ClockView clock;
    private final StatsView stats;
    private final PlayerView player;
    private final DeckView deck;
    private final Typeface icons;
    private Listener listener;
    private int accent = Glass.DEFAULT_ACCENT;

    public DeckModeView(Context c) {
        super(c);
        d = c.getResources().getDisplayMetrics().density;
        icons = Icons.face(c);
        setBackground(bg);
        setClickable(true); // arkadaki görüntüye dokunuş sızmasın
        back = new BackBar(c);
        clock = new ClockView(c);
        stats = new StatsView(c);
        player = new PlayerView(c);
        deck = new DeckView(c);
        deck.setGrid(true);
        addView(back);
        addView(clock);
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

    /** Kapak değişti (null = kapak yok). Yeni vurgu rengini döndürür. */
    public int setArt(Bitmap art) {
        accent = Glass.DEFAULT_ACCENT;
        if (art != null) {
            Bitmap small = Bitmap.createScaledBitmap(art, 24, 24, true);
            int[] px = new int[24 * 24];
            small.getPixels(px, 0, 24, 0, 0, 24, 24);
            accent = Glass.accentOf(px);
        }
        bg.setAccent(accent);
        deck.setAccent(accent);
        player.art = art;
        player.invalidate();
        back.invalidate();
        stats.invalidate();
        return accent;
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
        int statsH = (int) ((h - backH) * 0.36f);
        place(back, 0, 0, lw / 2, backH);
        place(clock, lw / 2, 0, lw, backH);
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

    /** Yazıyı (ya da simgeyi) dikeyde ortalayarak çizer. */
    static void centered(Canvas c, String s, float cx, float cy, Paint p) {
        Paint.FontMetrics fm = p.getFontMetrics();
        c.drawText(s, cx, cy - (fm.ascent + fm.descent) / 2, p);
    }

    /** Basılı tutma/bırakma takibi olan basit dokunma yardımcısı. */
    private abstract class Pressable extends View {
        int pressed = -1;

        Pressable(Context c) {
            super(c);
        }

        abstract int hit(float x, float y);

        abstract void onClick(int i);

        @Override
        public boolean onTouchEvent(MotionEvent e) {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    pressed = hit(e.getX(), e.getY());
                    invalidate();
                    return true;
                case MotionEvent.ACTION_UP:
                    int i = pressed;
                    pressed = -1;
                    invalidate();
                    if (i >= 0 && i == hit(e.getX(), e.getY()) && listener != null) {
                        playSoundEffect(android.view.SoundEffectConstants.CLICK);
                        onClick(i);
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

    // ---- "ekrana dön" çubuğu ----
    private class BackBar extends Pressable {
        private final Paint txt = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint ic = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF r = new RectF();

        BackBar(Context c) {
            super(c);
            txt.setColor(0xFFFFFFFF);
            txt.setTextSize(15 * d);
            txt.setFakeBoldText(true);
            txt.setTextAlign(Paint.Align.CENTER);
            ic.setColor(0xFFFFFFFF);
            ic.setTypeface(icons);
            ic.setTextAlign(Paint.Align.CENTER);
            ic.setTextSize(18 * d);
        }

        int hit(float x, float y) {
            return x >= 0 && x <= getWidth() && y >= 0 && y <= getHeight() ? 0 : -1;
        }

        void onClick(int i) {
            listener.onBack();
        }

        @Override
        protected void onDraw(Canvas c) {
            float p = 6 * d;
            r.set(p, p, getWidth() - p, getHeight() - p);
            Glass.panel(c, r, 14 * d, accent, pressed == 0, d);
            centered(c, "Ekrana dön", r.centerX(), r.centerY(), txt);
            centered(c, "\uf108", r.left + 26 * d, r.centerY(), ic); // desktop
            centered(c, "\uf101", r.right - 24 * d, r.centerY(), ic); // angle-double-right
        }
    }

    // ---- saat: üst sıranın sağ yarısı, dakika başında yenilenir ----
    private class ClockView extends View {
        private final Paint time = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint date = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF r = new RectF();
        private final java.text.SimpleDateFormat hm =
                new java.text.SimpleDateFormat("HH:mm", java.util.Locale.getDefault());
        private final java.text.SimpleDateFormat day =
                new java.text.SimpleDateFormat("EEE", new java.util.Locale("tr"));
        private final java.text.SimpleDateFormat dm =
                new java.text.SimpleDateFormat("d MMM", new java.util.Locale("tr"));
        private final Runnable tick = new Runnable() {
            public void run() {
                invalidate();
                long now = System.currentTimeMillis();
                postDelayed(this, 60_000 - now % 60_000 + 50);
            }
        };

        ClockView(Context c) {
            super(c);
            time.setColor(0xFFFFFFFF);
            time.setTextSize(24 * d);
            time.setFakeBoldText(true);
            date.setColor(0xB3FFFFFF);
            date.setTextSize(11 * d);
        }

        @Override
        protected void onAttachedToWindow() {
            super.onAttachedToWindow();
            removeCallbacks(tick);
            tick.run();
        }

        @Override
        protected void onDetachedFromWindow() {
            removeCallbacks(tick);
            super.onDetachedFromWindow();
        }

        @Override
        protected void onDraw(Canvas c) {
            float p = 6 * d;
            r.set(p, p, getWidth() - p, getHeight() - p);
            Glass.panel(c, r, 14 * d, 0, false, d);
            java.util.Date now = new java.util.Date();
            String t = hm.format(now);
            String d1 = day.format(now), d2 = dm.format(now);
            float tw = time.measureText(t), gap = 10 * d;
            float dw = Math.max(date.measureText(d1), date.measureText(d2));
            float x = r.centerX() - (tw + gap + dw) / 2, cy = r.centerY();
            centered(c, t, x, cy, time); // sola hizalı Paint: x başlangıç
            c.drawText(d1, x + tw + gap, cy - 1 * d - date.descent(), date);
            c.drawText(d2, x + tw + gap, cy + 1 * d - date.ascent(), date);
        }
    }

    // ---- PC durum kartları (3 sütun x 2 satır) ----
    private class StatsView extends View {
        PcStatus s;
        private final Paint label = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint value = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint bar = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF r = new RectF();
        private final RectF br = new RectF();

        StatsView(Context c) {
            super(c);
            label.setColor(0xB3FFFFFF);
            label.setTextSize(11 * d);
            if (android.os.Build.VERSION.SDK_INT >= 21) label.setLetterSpacing(0.08f);
            value.setColor(0xFFFFFFFF);
            value.setTextSize(20 * d);
            value.setFakeBoldText(true);
        }

        @Override
        protected void onDraw(Canvas c) {
            PcStatus p = s != null ? s : new PcStatus();
            float g = 6 * d;
            float cw = (getWidth() - 4 * g) / 3, ch = (getHeight() - 2 * g) / 2;
            String ramSub = Double.isNaN(p.ramUsed) || Double.isNaN(p.ramTotal) ? null
                    : String.format("%.1f/%.0f GB", p.ramUsed, p.ramTotal);
            String gpuSub = Double.isNaN(p.gpuTemp) ? null : String.format("%.0f°C", p.gpuTemp);
            card(c, 0, g, cw, ch, "CPU", pct(p.cpu), null, p.cpu);
            card(c, 1, g, cw, ch, "RAM", pct(p.ram), ramSub, p.ram);
            card(c, 2, g, cw, ch, "GPU", pct(p.gpu), gpuSub, p.gpu);
            card(c, 3, g, cw, ch, "SICAKLIK", deg(p.temp), null, p.temp);
            card(c, 4, g, cw, ch, "İNDİRME", PcStatus.fmtRate(p.netRx), null, Double.NaN);
            card(c, 5, g, cw, ch, "YÜKLEME", PcStatus.fmtRate(p.netTx), null, Double.NaN);
        }

        private String pct(double v) {
            return Double.isNaN(v) ? "—" : String.format("%.0f%%", v);
        }

        private String deg(double v) {
            return Double.isNaN(v) ? null : String.format("%.0f°C", v);
        }

        private void card(Canvas c, int i, float g, float cw, float ch, String name, String val,
                          String sub, double frac100) {
            float x = g + (i % 3) * (cw + g), y = (i / 3) * (ch + g);
            r.set(x, y, x + cw, y + ch);
            Glass.panel(c, r, 12 * d, 0, false, d);
            float in = 9 * d;
            c.drawText(name, x + in, y + in - label.ascent(), label);
            if (val == null) val = "—";
            value.setTextSize((val.length() > 7 ? 15 : 20) * d);
            c.drawText(fit(val, value, cw - 2 * in), x + in, y + ch * 0.62f - value.ascent() / 2, value);
            if (sub != null) {
                label.setTextAlign(Paint.Align.RIGHT);
                c.drawText(sub, x + cw - in, y + in - label.ascent(), label);
                label.setTextAlign(Paint.Align.LEFT);
            }
            if (!Double.isNaN(frac100)) {
                float f = (float) Math.max(0, Math.min(1, frac100 / 100));
                float bh = 4 * d, by = y + ch - in;
                br.set(x + in, by - bh, x + cw - in, by);
                bar.setColor(0x26FFFFFF);
                c.drawRoundRect(br, bh / 2, bh / 2, bar);
                br.right = br.left + Math.max(bh, f * br.width());
                bar.setColor(f < 0.6f ? accent : f < 0.85f ? 0xFFFFC14D : 0xFFFF5A5F);
                c.drawRoundRect(br, bh / 2, bh / 2, bar);
            }
        }
    }

    // ---- mini oynatıcı ----
    private class PlayerView extends Pressable {
        private static final int VOL = 3;
        Bitmap art;
        private PcStatus s;
        private long stamp;
        private final Paint txt = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint ic = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint bmp = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
        private final Path clip = new Path();
        private final RectF card = new RectF(), artR = new RectF(), bar = new RectF();
        private final RectF volR = new RectF(), track = new RectF();
        private final RectF[] btn = {new RectF(), new RectF(), new RectF()};
        private float progY;
        // sürgü: sürüklerken ve hemen sonrasında PC'nin eski değeri ekranda geri zıplamasın
        private int dragVol = -1;
        private long dragUntil;
        private long lastSent;
        private final Runnable tick = new Runnable() {
            public void run() {
                invalidate();
                if (s != null && s.hasMedia && s.playing()) postDelayed(this, 1000);
            }
        };

        PlayerView(Context c) {
            super(c);
            ic.setTypeface(icons);
            ic.setTextAlign(Paint.Align.CENTER);
            ic.setColor(0xFFFFFFFF);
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
            float g = 6 * d, p = 12 * d;
            card.set(g, 0, w - g, h - g);
            float volH = 34 * d;
            volR.set(card.left + p, card.bottom - p - volH, card.right - p, card.bottom - p);
            float bh = Math.min(56 * d, h * 0.2f), bw = Math.min(84 * d, (card.width() - 4 * p) / 3);
            float by = volR.top - 10 * d - bh, gap = 14 * d;
            float bx = card.centerX() - 1.5f * bw - gap;
            for (int i = 0; i < 3; i++) {
                btn[i].set(bx + i * (bw + gap), by, bx + i * (bw + gap) + bw, by + bh);
            }
            progY = by - 30 * d;
            float a = Math.max(40 * d, Math.min(118 * d, progY - 12 * d - (card.top + p)));
            artR.set(card.left + p, card.top + p, card.left + p + a, card.top + p + a);
            track.set(volR.left + 34 * d, volR.centerY() - 3 * d, volR.right - 46 * d,
                    volR.centerY() + 3 * d);
        }

        private int shownVol() {
            if (dragVol >= 0 && SystemClock.elapsedRealtime() < dragUntil) return dragVol;
            return s == null || Double.isNaN(s.vol) ? -1 : (int) Math.round(s.vol);
        }

        @Override
        protected void onDraw(Canvas c) {
            float p = 12 * d;
            Glass.panel(c, card, 16 * d, Glass.withAlpha(accent, 0x55), false, d);
            boolean has = s != null && s.hasMedia;

            // kapak
            if (art != null) {
                c.save();
                clip.reset();
                clip.addRoundRect(artR, 12 * d, 12 * d, Path.Direction.CW);
                c.clipPath(clip);
                c.drawBitmap(art, null, artR, bmp);
                c.restore();
            } else {
                Glass.panel(c, artR, 12 * d, 0, false, d);
                ic.setTextSize(artR.width() * 0.4f);
                ic.setColor(0x99FFFFFF);
                centered(c, "\uf001", artR.centerX(), artR.centerY(), ic); // music
                ic.setColor(0xFFFFFFFF);
            }

            // başlık / sanatçı / oynatıcı
            float tx = artR.right + p, tw = card.right - p - tx;
            txt.setTextAlign(Paint.Align.LEFT);
            txt.setFakeBoldText(true);
            txt.setColor(0xFFFFFFFF);
            txt.setTextSize(19 * d);
            float y = artR.top + 4 * d - txt.ascent();
            c.drawText(fit(has && s.title != null ? s.title : "Çalan medya yok", txt, tw), tx, y, txt);
            txt.setFakeBoldText(false);
            if (has) {
                txt.setTextSize(15 * d);
                txt.setColor(0xD9FFFFFF);
                y += 6 * d - txt.ascent();
                if (s.artist != null) c.drawText(fit(s.artist, txt, tw), tx, y, txt);
                txt.setTextSize(12 * d);
                txt.setColor(0x99FFFFFF);
                y += 6 * d - txt.ascent();
                if (s.player != null) c.drawText(fit(s.player, txt, tw), tx, y, txt);
            }

            // ilerleme
            double len = has ? s.len : Double.NaN, pos = has ? s.pos : Double.NaN;
            if (has && s.playing() && !Double.isNaN(pos)) {
                pos += (SystemClock.elapsedRealtime() - stamp) / 1000.0;
                if (!Double.isNaN(len)) pos = Math.min(pos, len);
            }
            float bl = card.left + p, brt = card.right - p, bh = 4 * d;
            bar.set(bl, progY, brt, progY + bh);
            fill.setColor(0x33FFFFFF);
            c.drawRoundRect(bar, bh / 2, bh / 2, fill);
            if (!Double.isNaN(pos) && !Double.isNaN(len) && len > 0) {
                bar.right = bl + (float) Math.min(1, pos / len) * (brt - bl);
                fill.setColor(0xFFFFFFFF);
                c.drawRoundRect(bar, bh / 2, bh / 2, fill);
            }
            txt.setTextSize(11 * d);
            txt.setColor(0xB3FFFFFF);
            c.drawText(PcStatus.fmtTime(pos), bl, progY + bh + 4 * d - txt.ascent(), txt);
            txt.setTextAlign(Paint.Align.RIGHT);
            c.drawText(PcStatus.fmtTime(len), brt, progY + bh + 4 * d - txt.ascent(), txt);

            // düğmeler: ortadaki dolu vurgu rengi, yanlar cam
            boolean playing = has && s.playing();
            String[] g = {"\uf048", playing ? "\uf04c" : "\uf04b", "\uf051"};
            for (int i = 0; i < 3; i++) {
                RectF r = btn[i];
                float rad = r.height() / 2;
                if (i == 1) {
                    fill.setColor(pressed == 1 ? 0xFFDDDDDD : 0xFFFFFFFF);
                    c.drawRoundRect(r, rad, rad, fill);
                    ic.setColor(Glass.BASE);
                } else {
                    Glass.panel(c, r, rad, 0, pressed == i, d);
                    ic.setColor(0xFFFFFFFF);
                }
                ic.setTextSize(r.height() * 0.38f);
                // oynat simgesi görsel olarak sola kaçık durur: biraz sağa
                centered(c, g[i], r.centerX() + (i == 1 && !playing ? 2 * d : 0), r.centerY(), ic);
            }
            ic.setColor(0xFFFFFFFF);

            // uygulama sesi
            int v = shownVol();
            ic.setTextSize(16 * d);
            ic.setColor(v < 0 ? 0x66FFFFFF : 0xFFFFFFFF);
            centered(c, v == 0 ? "\uf026" : v < 50 ? "\uf027" : "\uf028", volR.left + 12 * d,
                    volR.centerY(), ic);
            ic.setColor(0xFFFFFFFF);
            fill.setColor(0x33FFFFFF);
            c.drawRoundRect(track, 3 * d, 3 * d, fill);
            txt.setTextAlign(Paint.Align.RIGHT);
            txt.setTextSize(13 * d);
            txt.setColor(v < 0 ? 0x66FFFFFF : 0xFFFFFFFF);
            centered(c, v < 0 ? "—" : v + "%", volR.right, volR.centerY(), txt);
            if (v >= 0) {
                float kx = track.left + track.width() * Math.min(100, v) / 100f;
                bar.set(track.left, track.top, kx, track.bottom);
                fill.setColor(0xFFFFFFFF);
                c.drawRoundRect(bar, 3 * d, 3 * d, fill);
                c.drawCircle(kx, track.centerY(), (dragVol >= 0 && pressed == VOL ? 10 : 8) * d, fill);
            }
        }

        int hit(float x, float y) {
            for (int i = 0; i < 3; i++) if (btn[i].contains(x, y)) return i;
            if (y >= volR.top - 6 * d && y <= volR.bottom + 6 * d && x >= track.left - 16 * d
                    && x <= track.right + 16 * d && shownVol() >= 0) return VOL;
            return -1;
        }

        void onClick(int i) {
            if (i < 3) listener.onMedia(i);
        }

        private void drag(float x, boolean last) {
            int v = Math.round(Math.max(0, Math.min(1, (x - track.left) / track.width())) * 100);
            long now = SystemClock.elapsedRealtime();
            boolean changed = v != dragVol;
            dragVol = v;
            dragUntil = now + 2500;
            if (listener != null && (last || (changed && now - lastSent >= 60))) {
                lastSent = now;
                listener.onAppVolume(v);
            }
            invalidate();
        }

        @Override
        public boolean onTouchEvent(MotionEvent e) {
            if (pressed == VOL || (e.getActionMasked() == MotionEvent.ACTION_DOWN
                    && hit(e.getX(), e.getY()) == VOL)) {
                pressed = VOL;
                int a = e.getActionMasked();
                if (a == MotionEvent.ACTION_UP || a == MotionEvent.ACTION_CANCEL) {
                    drag(e.getX(), true);
                    pressed = -1;
                } else {
                    getParent().requestDisallowInterceptTouchEvent(true);
                    drag(e.getX(), false);
                }
                return true;
            }
            return super.onTouchEvent(e);
        }
    }
}
