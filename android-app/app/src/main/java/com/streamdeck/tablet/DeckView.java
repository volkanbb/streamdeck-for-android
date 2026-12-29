package com.streamdeck.tablet;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;

import java.util.ArrayList;
import java.util.List;

/**
 * Alttaki tuş şeridi. Tuş sayısı sınırsızdır: hepsi sığıyorsa yan yana gösterilir,
 * sığmıyorsa iki yandaki oklarla sayfa sayfa kaydırılır. Listenin sonunda her zaman "+" hücresi var.
 *
 * Dokunma: kısa = bas, uzun basış = düzenle, "+" = yeni tuş.
 */
public class DeckView extends View {

    public interface Listener {
        void onPress(Btn b);

        void onEdit(Btn b);

        void onAdd();

        /** Şeritteki sol mod düğmesi (yalnız showModeButton açıkken). */
        void onMode();
    }

    private static final int CELL_NONE = -1;
    private static final int ARROW_LEFT = -2;
    private static final int ARROW_RIGHT = -3;
    private static final int MODE = -4;

    private final float density;
    private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint stroke = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint text = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint small = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint glyph = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint bmp = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final Path clip = new Path();
    private final RectF dst = new RectF();
    private int accent = Glass.DEFAULT_ACCENT;
    private final RectF rect = new RectF();
    private final Path chevron = new Path();

    private final List<Btn> buttons = new ArrayList<Btn>();
    private Listener listener;

    // yerleşim önbelleği
    private int first;      // ilk görünen hücre (hücreler = tuşlar + "+")
    private int visible;
    private boolean paged;
    private float cellW;
    private float pad, gap, arrowW, minCellW, minCellH;
    private boolean grid;           // çok satırlı ızgara modu
    private boolean modeButton = true;
    private int rows = 1, cols = 1;
    private float cellH, left0;     // left0: hücre bölgesinin sol başlangıcı

    // dokunma durumu
    private int downCell = CELL_NONE;
    private boolean longFired;
    private float downX, downY;
    private final Runnable longPress = new Runnable() {
        public void run() {
            if (downCell >= 0 && downCell < buttons.size()) {
                longFired = true;
                performHapticFeedback(android.view.HapticFeedbackConstants.LONG_PRESS);
                if (listener != null) listener.onEdit(buttons.get(downCell));
            }
        }
    };

    public DeckView(Context context) {
        super(context);
        density = context.getResources().getDisplayMetrics().density;
        pad = 8 * density;
        gap = 8 * density;
        arrowW = 52 * density;
        minCellW = 120 * density;
        minCellH = 96 * density;

        text.setColor(0xFFFFFFFF);
        text.setTextSize(15 * density);
        text.setTextAlign(Paint.Align.CENTER);
        text.setFakeBoldText(true);
        stroke.setStyle(Paint.Style.STROKE);
        stroke.setStrokeWidth(2 * density);
        stroke.setStrokeCap(Paint.Cap.ROUND);
        stroke.setStrokeJoin(Paint.Join.ROUND);
        small.setColor(0xE6FFFFFF);
        small.setTextAlign(Paint.Align.CENTER);
        small.setTextSize(12 * density);
        glyph.setColor(0xFFFFFFFF);
        glyph.setTextAlign(Paint.Align.CENTER);
        glyph.setTypeface(Icons.face(context));
        setBackground(new Glass());
    }

    public void setListener(Listener l) {
        listener = l;
    }

    /** Kapak rengi: şerit arka planı ve mod düğmesi buna boyanır. */
    public void setAccent(int c) {
        accent = c;
        if (getBackground() instanceof Glass) ((Glass) getBackground()).setAccent(c);
        invalidate();
    }

    /** Izgara modu: çok satır, büyük hücre ve yazı. Mod düğmesi gizlenir. */
    public void setGrid(boolean on) {
        grid = on;
        modeButton = !on;
        minCellW = (on ? 150 : 120) * density;
        text.setTextSize((on ? 21 : 15) * density);
        small.setTextSize((on ? 16 : 12) * density);
        // ızgarada arka planı üst görünüm (DeckModeView) çizer
        setBackground(on ? null : new Glass());
        relayout();
        invalidate();
    }

    public void setButtons(List<Btn> list) {
        buttons.clear();
        buttons.addAll(list);
        relayout();
        invalidate();
    }

    // ---- yerleşim ----

    @Override
    protected void onSizeChanged(int w, int h, int ow, int oh) {
        relayout();
    }

    private int total() {
        return buttons.size() + 1; // + "+" hücresi
    }

    private void relayout() {
        int w = getWidth();
        if (w <= 0) return;
        int total = total();
        left0 = pad + (modeButton ? arrowW + gap : 0);
        float avail = w - pad - left0;
        rows = grid ? Math.max(1, (int) ((getHeight() - 2 * pad + gap) / (minCellH + gap))) : 1;
        cellH = (getHeight() - 2 * pad - gap * (rows - 1)) / rows;
        int maxCols = Math.max(1, (int) ((avail + gap) / (minCellW + gap)));
        if (grid && total <= rows * maxCols) {
            // Stream Deck görünümü: hücreler kareye en yakın olacak sütun/satır sayısı
            int maxRows = rows;
            float best = Float.MAX_VALUE;
            for (int c = 1; c <= maxCols; c++) {
                int r = (total + c - 1) / c;
                if (r > maxRows) continue;
                float cw = (avail - gap * (c - 1)) / c;
                float ch = (getHeight() - 2 * pad - gap * (r - 1)) / r;
                float score = Math.abs((float) Math.log(cw / ch));
                if (score < best) {
                    best = score;
                    cols = c;
                    rows = r;
                }
            }
            paged = false;
            cellH = (getHeight() - 2 * pad - gap * (rows - 1)) / rows;
            cellW = (avail - gap * (cols - 1)) / cols;
            first = 0;
        } else if (total <= rows * maxCols) {
            paged = false;
            cols = grid ? Math.min(maxCols, (total + rows - 1) / rows) : total;
            cellW = (avail - gap * (cols - 1)) / cols;
            first = 0;
        } else {
            paged = true;
            float usable = avail - 2 * (arrowW + gap);
            cols = Math.max(1, (int) ((usable + gap) / (minCellW + gap)));
            cellW = (usable - gap * (cols - 1)) / cols;
        }
        visible = Math.min(total, rows * cols);
        first = Math.max(0, Math.min(first, total - visible));
    }

    private float cellLeft(int slot) {
        return left0 + (paged ? arrowW + gap : 0) + (slot % cols) * (cellW + gap);
    }

    private void cellRect(int slot, RectF r) {
        float t = pad + (slot / cols) * (cellH + gap);
        r.set(cellLeft(slot), t, cellLeft(slot) + cellW, t + cellH);
    }

    private int hitTest(float x, float y) {
        if (y < 0 || y > getHeight()) return CELL_NONE;
        if (modeButton && x >= pad && x <= pad + arrowW) return MODE;
        if (paged) {
            if (x >= left0 && x <= left0 + arrowW) return ARROW_LEFT;
            if (x >= getWidth() - pad - arrowW && x <= getWidth() - pad) return ARROW_RIGHT;
        }
        for (int slot = 0; slot < visible; slot++) {
            cellRect(slot, rect);
            if (rect.contains(x, y)) return first + slot;
        }
        return CELL_NONE;
    }

    private void page(int dir) {
        int total = total();
        first = Math.max(0, Math.min(first + dir * visible, total - visible));
        invalidate();
    }

    // ---- çizim ----

    @Override
    protected void onDraw(Canvas c) {
        float radius = 14 * density;
        for (int slot = 0; slot < visible; slot++) {
            int idx = first + slot;
            if (idx >= total()) break;
            cellRect(slot, rect);
            boolean pressed = idx == downCell;
            if (idx < buttons.size()) {
                drawTile(c, buttons.get(idx), rect, radius, pressed);
            } else {
                // "+" hücresi: renksiz cam
                Glass.panel(c, rect, radius, 0, pressed, density);
                stroke.setColor(pressed ? 0xFFFFFFFF : 0x99FFFFFF);
                float cx = rect.centerX();
                float cy = rect.centerY();
                float s = 14 * density;
                c.drawLine(cx - s, cy, cx + s, cy, stroke);
                c.drawLine(cx, cy - s, cx, cy + s, stroke);
            }
        }
        if (modeButton) drawModeButton(c);
        if (paged) {
            drawArrow(c, true, first > 0, downCell == ARROW_LEFT);
            drawArrow(c, false, first + visible < total(), downCell == ARROW_RIGHT);
        }
    }

    private void drawArrow(Canvas c, boolean left, boolean enabled, boolean pressed) {
        float l = left ? left0 : getWidth() - pad - arrowW;
        rect.set(l, pad, l + arrowW, getHeight() - pad);
        Glass.panel(c, rect, 14 * density, 0, pressed && enabled, density);
        stroke.setColor(enabled ? 0xFFFFFFFF : 0x40FFFFFF);
        float cx = rect.centerX();
        float cy = rect.centerY();
        float w = 7 * density;
        float h = 14 * density;
        chevron.reset();
        if (left) {
            chevron.moveTo(cx + w, cy - h);
            chevron.lineTo(cx - w, cy);
            chevron.lineTo(cx + w, cy + h);
        } else {
            chevron.moveTo(cx - w, cy - h);
            chevron.lineTo(cx + w, cy);
            chevron.lineTo(cx - w, cy + h);
        }
        c.drawPath(chevron, stroke);
    }

    /** Sol mod düğmesi: çift sol ok (Stream Deck moduna geç). */
    private void drawModeButton(Canvas c) {
        rect.set(pad, pad, pad + arrowW, getHeight() - pad);
        Glass.panel(c, rect, 14 * density, accent, downCell == MODE, density);
        stroke.setColor(0xFFFFFFFF);
        float cy = rect.centerY();
        float w = 6 * density;
        float h = 12 * density;
        for (int i = 0; i < 2; i++) {
            float cx = rect.centerX() + (i == 0 ? 7 : -7) * density;
            chevron.reset();
            chevron.moveTo(cx + w, cy - h);
            chevron.lineTo(cx - w, cy);
            chevron.lineTo(cx + w, cy + h);
            c.drawPath(chevron, stroke);
        }
    }

    /** Cam tuş: resim ya da simge varsa ortada büyük, etiket altta küçük; yoksa yalnız etiket. */
    private void drawTile(Canvas c, Btn b, RectF r, float radius, boolean pressed) {
        Glass.panel(c, r, radius, b.colorInt(), pressed, density);
        Bitmap bm = b.bitmap();
        String g = bm == null ? Icons.glyph(b.icon) : null;
        if (bm == null && g == null) {
            drawLabel(c, b.label, r);
            return;
        }
        boolean hasLabel = b.label.length() > 0;
        float labelH = hasLabel ? small.getFontSpacing() + 6 * density : 0;
        float s = Math.min(r.width() - 16 * density, r.height() - labelH - 14 * density);
        s = Math.min(s, (grid ? 72 : 44) * density);
        float cx = r.centerX(), cy = r.top + (r.height() - labelH) / 2 + (hasLabel ? 3 * density : 0);
        if (bm != null) {
            dst.set(cx - s / 2, cy - s / 2, cx + s / 2, cy + s / 2);
            c.save();
            clip.reset();
            clip.addRoundRect(dst, 10 * density, 10 * density, Path.Direction.CW);
            c.clipPath(clip);
            c.drawBitmap(bm, null, dst, bmp);
            c.restore();
        } else {
            glyph.setTextSize(s * 0.8f);
            Paint.FontMetrics fm = glyph.getFontMetrics();
            c.drawText(g, cx, cy - (fm.ascent + fm.descent) / 2, glyph);
        }
        if (hasLabel) {
            String l = DeckModeView.fit(b.label, small, r.width() - 12 * density);
            c.drawText(l, cx, r.bottom - 8 * density - small.descent(), small);
        }
    }

    /** En çok iki satır; sığmayan uzun etiket sonuna "…" alır. */
    private void drawLabel(Canvas c, String label, RectF r) {
        float maxW = r.width() - 12 * density;
        String l1 = label;
        String l2 = null;
        int n = text.breakText(label, true, maxW, null);
        if (n < label.length()) {
            int cut = label.lastIndexOf(' ', n);
            if (cut <= 0) cut = n;
            l1 = label.substring(0, cut).trim();
            l2 = label.substring(cut).trim();
            int m = text.breakText(l2, true, maxW, null);
            if (m < l2.length()) l2 = l2.substring(0, Math.max(0, m - 1)) + "…";
        }
        float lh = text.getFontSpacing();
        float cy = r.centerY();
        Paint.FontMetrics fm = text.getFontMetrics();
        if (l2 == null) {
            c.drawText(l1, r.centerX(), cy - (fm.ascent + fm.descent) / 2, text);
        } else {
            c.drawText(l1, r.centerX(), cy - lh / 2 - (fm.ascent + fm.descent) / 2, text);
            c.drawText(l2, r.centerX(), cy + lh / 2 - (fm.ascent + fm.descent) / 2, text);
        }
    }

    // ---- dokunma ----

    @Override
    public boolean onTouchEvent(MotionEvent e) {
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                downX = e.getX();
                downY = e.getY();
                downCell = hitTest(downX, downY);
                longFired = false;
                if (downCell >= 0 && downCell < buttons.size()) {
                    postDelayed(longPress, ViewConfiguration.getLongPressTimeout());
                }
                invalidate();
                return true;
            case MotionEvent.ACTION_MOVE: {
                float slop = ViewConfiguration.get(getContext()).getScaledTouchSlop();
                if (Math.abs(e.getX() - downX) > slop || Math.abs(e.getY() - downY) > slop) {
                    removeCallbacks(longPress);
                }
                return true;
            }
            case MotionEvent.ACTION_UP: {
                removeCallbacks(longPress);
                int cell = downCell;
                boolean fired = longFired;
                int up = hitTest(e.getX(), e.getY());
                downCell = CELL_NONE;
                invalidate();
                if (fired || up != cell) return true;
                if (cell == MODE) {
                    if (listener != null) listener.onMode();
                } else if (cell == ARROW_LEFT) {
                    page(-1);
                } else if (cell == ARROW_RIGHT) {
                    page(1);
                } else if (cell >= 0 && cell < buttons.size()) {
                    playSoundEffect(android.view.SoundEffectConstants.CLICK);
                    if (listener != null) listener.onPress(buttons.get(cell));
                } else if (cell == buttons.size() && listener != null) {
                    listener.onAdd();
                }
                return true;
            }
            case MotionEvent.ACTION_CANCEL:
                removeCallbacks(longPress);
                downCell = CELL_NONE;
                invalidate();
                return true;
            default:
                return true;
        }
    }
}
