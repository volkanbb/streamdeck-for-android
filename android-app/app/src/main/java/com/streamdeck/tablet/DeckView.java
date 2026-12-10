package com.streamdeck.tablet;

import android.content.Context;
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
    }

    private static final int CELL_NONE = -1;
    private static final int ARROW_LEFT = -2;
    private static final int ARROW_RIGHT = -3;

    private final float density;
    private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint stroke = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint text = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private final Path chevron = new Path();

    private final List<Btn> buttons = new ArrayList<Btn>();
    private Listener listener;

    // yerleşim önbelleği
    private int first;      // ilk görünen hücre (hücreler = tuşlar + "+")
    private int visible;
    private boolean paged;
    private float cellW;
    private float pad, gap, arrowW, minCellW;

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

        text.setColor(0xFFFFFFFF);
        text.setTextSize(15 * density);
        text.setTextAlign(Paint.Align.CENTER);
        text.setFakeBoldText(true);
        stroke.setStyle(Paint.Style.STROKE);
        stroke.setStrokeWidth(2 * density);
        stroke.setStrokeCap(Paint.Cap.ROUND);
        stroke.setStrokeJoin(Paint.Join.ROUND);
        setBackgroundColor(0xFF10151A);
    }

    public void setListener(Listener l) {
        listener = l;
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
        float avail = w - 2 * pad;
        if (total * minCellW + (total - 1) * gap <= avail) {
            paged = false;
            visible = total;
            cellW = (avail - gap * (total - 1)) / total;
            first = 0;
        } else {
            paged = true;
            float usable = avail - 2 * (arrowW + gap);
            visible = Math.max(1, (int) ((usable + gap) / (minCellW + gap)));
            cellW = (usable - gap * (visible - 1)) / visible;
            first = Math.max(0, Math.min(first, total - visible));
        }
    }

    private float cellLeft(int slot) {
        return pad + (paged ? arrowW + gap : 0) + slot * (cellW + gap);
    }

    private void cellRect(int slot, RectF r) {
        r.set(cellLeft(slot), pad, cellLeft(slot) + cellW, getHeight() - pad);
    }

    private int hitTest(float x, float y) {
        if (y < 0 || y > getHeight()) return CELL_NONE;
        if (paged) {
            if (x >= pad && x <= pad + arrowW) return ARROW_LEFT;
            if (x >= getWidth() - pad - arrowW && x <= getWidth() - pad) return ARROW_RIGHT;
        }
        for (int slot = 0; slot < visible; slot++) {
            float l = cellLeft(slot);
            if (x >= l && x <= l + cellW) {
                int idx = first + slot;
                return idx < total() ? idx : CELL_NONE;
            }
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
        float radius = 10 * density;
        for (int slot = 0; slot < visible; slot++) {
            int idx = first + slot;
            if (idx >= total()) break;
            cellRect(slot, rect);
            boolean pressed = idx == downCell;
            if (idx < buttons.size()) {
                Btn b = buttons.get(idx);
                fill.setColor(b.colorInt());
                c.drawRoundRect(rect, radius, radius, fill);
                if (pressed) {
                    fill.setColor(0x55FFFFFF);
                    c.drawRoundRect(rect, radius, radius, fill);
                }
                drawLabel(c, b.label, rect);
            } else {
                // "+" hücresi
                stroke.setColor(pressed ? 0xFFFFFFFF : 0xFF78909C);
                c.drawRoundRect(rect, radius, radius, stroke);
                float cx = rect.centerX();
                float cy = rect.centerY();
                float s = 14 * density;
                c.drawLine(cx - s, cy, cx + s, cy, stroke);
                c.drawLine(cx, cy - s, cx, cy + s, stroke);
            }
        }
        if (paged) {
            drawArrow(c, true, first > 0, downCell == ARROW_LEFT);
            drawArrow(c, false, first + visible < total(), downCell == ARROW_RIGHT);
        }
    }

    private void drawArrow(Canvas c, boolean left, boolean enabled, boolean pressed) {
        float l = left ? pad : getWidth() - pad - arrowW;
        rect.set(l, pad, l + arrowW, getHeight() - pad);
        fill.setColor(pressed && enabled ? 0xFF37474F : 0xFF1C242B);
        c.drawRoundRect(rect, 10 * density, 10 * density, fill);
        stroke.setColor(enabled ? 0xFFFFFFFF : 0xFF37474F);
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
                if (cell == ARROW_LEFT) {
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
