package com.streamdeck.tablet;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.DialogInterface;
import android.graphics.Color;
import android.text.InputType;
import android.view.View;
import android.view.ViewGroup;
import android.widget.AdapterView;
import android.widget.ArrayAdapter;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.Spinner;
import android.widget.TextView;

/** Tuş ekleme / düzenleme / silme penceresi. */
public class ButtonEditor {

    public interface Callback {
        void onSave(Btn b);

        void onDelete(Btn b);
    }

    private static final String[] TYPE_LABELS = {
            "Klavye kısayolu", "Medya tuşu", "Komut / program", "Metin yaz"};
    private static final String[] TYPE_VALUES = {Btn.KEYS, Btn.MEDIA, Btn.CMD, Btn.TEXT};

    private static final String[][] MEDIA = {
            {"Oynat / Durdur", "playpause"},
            {"Önceki parça", "prev"},
            {"Sonraki parça", "next"},
            {"Durdur", "stop"},
            {"Sesi aç", "volumeup"},
            {"Sesi kıs", "volumedown"},
            {"Sessiz", "mute"},
            {"Parlaklık +", "brightnessup"},
            {"Parlaklık -", "brightnessdown"}};

    private static final String[] COLORS = {
            "#1976D2", "#00897B", "#43A047", "#F9A825",
            "#EF6C00", "#C62828", "#6A1B9A", "#455A64"};

    private static final String[] HINTS = {
            "ctrl+shift+m", null, "konsole", "Yazılacak metin"};
    private static final String[] HELP = {
            "Örnekler: ctrl+c, alt+tab, super+d, f5, ctrl+shift+esc",
            "",
            "Program adı veya kabuk komutu. Örn: firefox https://example.com",
            "Metin, aktif pencereye yapıştırılarak yazılır (Türkçe karakterler dahil)."};

    private static int dp(Activity a, int v) {
        return Math.round(v * a.getResources().getDisplayMetrics().density);
    }

    private static int indexOf(String[] arr, String v) {
        for (int i = 0; i < arr.length; i++) if (arr[i].equals(v)) return i;
        return 0;
    }

    /** `existing` null ise yeni tuş eklenir. */
    public static void show(final Activity act, final Btn existing, final int newId,
                            final Callback cb) {
        final Btn work = existing != null ? new Btn(existing) : new Btn();
        if (existing == null) {
            work.id = newId;
            work.color = COLORS[0];
        }

        AlertDialog.Builder builder = new AlertDialog.Builder(act);
        final android.content.Context ctx = builder.getContext();

        LinearLayout col = new LinearLayout(ctx);
        col.setOrientation(LinearLayout.VERTICAL);
        col.setPadding(dp(act, 20), dp(act, 8), dp(act, 20), dp(act, 8));

        col.addView(caption(ctx, "Etiket"));
        final EditText label = new EditText(ctx);
        label.setSingleLine(true);
        label.setText(work.label);
        label.setHint("Tuşun üzerindeki yazı");
        col.addView(label);

        col.addView(caption(ctx, "Ne yapsın?"));
        final Spinner type = new Spinner(ctx);
        type.setAdapter(new ArrayAdapter<String>(ctx,
                android.R.layout.simple_spinner_dropdown_item, TYPE_LABELS));
        type.setSelection(indexOf(TYPE_VALUES, work.type));
        col.addView(type);

        final EditText value = new EditText(ctx);
        value.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE);
        value.setMaxLines(4);
        // Kayıtlı değer başlangıçta görünsün (medya tuşunda değer listeden seçilir).
        if (!Btn.MEDIA.equals(work.type)) value.setText(work.value);
        col.addView(value);

        final Spinner media = new Spinner(ctx);
        String[] mediaNames = new String[MEDIA.length];
        for (int i = 0; i < MEDIA.length; i++) mediaNames[i] = MEDIA[i][0];
        media.setAdapter(new ArrayAdapter<String>(ctx,
                android.R.layout.simple_spinner_dropdown_item, mediaNames));
        for (int i = 0; i < MEDIA.length; i++) {
            if (MEDIA[i][1].equals(work.value)) media.setSelection(i);
        }
        col.addView(media);

        final TextView help = new TextView(ctx);
        help.setTextSize(12);
        help.setTextColor(0xFF888888);
        col.addView(help);

        // Kullanıcının yazdığı değer, tür değişince kaybolmasın.
        final String[] typed = {Btn.MEDIA.equals(work.type) ? "" : work.value};
        final int[] lastType = {indexOf(TYPE_VALUES, work.type)};
        type.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
            public void onItemSelected(AdapterView<?> p, View v, int pos, long id) {
                if (lastType[0] != 1) typed[0] = value.getText().toString();
                lastType[0] = pos;
                boolean isMedia = pos == 1;
                media.setVisibility(isMedia ? View.VISIBLE : View.GONE);
                value.setVisibility(isMedia ? View.GONE : View.VISIBLE);
                if (!isMedia) {
                    value.setHint(HINTS[pos]);
                    value.setText(typed[0]);
                }
                help.setText(HELP[pos]);
            }

            public void onNothingSelected(AdapterView<?> p) {
            }
        });

        col.addView(caption(ctx, "Renk"));
        final String[] chosen = {work.color};
        final LinearLayout swatches = new LinearLayout(ctx);
        swatches.setOrientation(LinearLayout.HORIZONTAL);
        final FrameLayout[] frames = new FrameLayout[COLORS.length];
        for (int i = 0; i < COLORS.length; i++) {
            final String hex = COLORS[i];
            FrameLayout f = new FrameLayout(ctx);
            f.setPadding(dp(act, 3), dp(act, 3), dp(act, 3), dp(act, 3));
            View inner = new View(ctx);
            inner.setBackgroundColor(Color.parseColor(hex));
            f.addView(inner, new FrameLayout.LayoutParams(dp(act, 30), dp(act, 30)));
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            lp.rightMargin = dp(act, 4);
            swatches.addView(f, lp);
            frames[i] = f;
            f.setOnClickListener(new View.OnClickListener() {
                public void onClick(View v) {
                    chosen[0] = hex;
                    markSwatches(frames, chosen[0]);
                }
            });
        }
        markSwatches(frames, chosen[0]);
        col.addView(swatches);

        ScrollView scroll = new ScrollView(ctx);
        scroll.addView(col);

        builder.setTitle(existing == null ? "Yeni tuş" : "Tuşu düzenle")
                .setView(scroll)
                .setPositiveButton("Kaydet", null)
                .setNegativeButton("İptal", null);
        if (existing != null) {
            builder.setNeutralButton("Sil", new DialogInterface.OnClickListener() {
                public void onClick(DialogInterface d, int w) {
                    cb.onDelete(existing);
                }
            });
        }
        final AlertDialog dialog = builder.create();
        dialog.show();

        // Geçersizse pencere kapanmasın.
        dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener(
                new View.OnClickListener() {
                    public void onClick(View v) {
                        int t = type.getSelectedItemPosition();
                        String val = t == 1 ? MEDIA[media.getSelectedItemPosition()][1]
                                : value.getText().toString().trim();
                        String lab = label.getText().toString().trim();
                        if (val.length() == 0) {
                            value.setError("Boş olamaz");
                            return;
                        }
                        if (lab.length() == 0) {
                            lab = t == 1 ? MEDIA[media.getSelectedItemPosition()][0] : val;
                            if (lab.length() > 24) lab = lab.substring(0, 24);
                        }
                        work.label = lab;
                        work.type = TYPE_VALUES[t];
                        work.value = val;
                        work.color = chosen[0];
                        dialog.dismiss();
                        cb.onSave(work);
                    }
                });
    }

    private static void markSwatches(FrameLayout[] frames, String chosen) {
        for (int i = 0; i < frames.length; i++) {
            boolean on = COLORS[i].equalsIgnoreCase(chosen);
            frames[i].setBackgroundColor(on ? 0xFFFFFFFF : 0x00000000);
        }
    }

    private static TextView caption(android.content.Context ctx, String s) {
        TextView t = new TextView(ctx);
        t.setText(s);
        t.setTextSize(12);
        t.setTextColor(0xFF888888);
        t.setPadding(0, 16, 0, 0);
        return t;
    }
}
