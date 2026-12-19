package com.streamdeck.tablet;

import android.app.Activity;
import android.content.SharedPreferences;
import android.graphics.Color;
import android.os.Build;
import android.os.Bundle;
import android.text.InputType;
import android.util.DisplayMetrics;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import java.util.ArrayList;
import java.util.List;

/**
 * Üstte PC'nin sanal monitörü (dokununca fare gibi çalışır), altta Stream Deck tuş şeridi.
 */
public class MainActivity extends Activity implements StreamView.Listener {

    private static final String PREFS = "ayarlar";
    private static final String KEY_HOST = "pc_adresi";
    private static final String KEY_DECK = "deck_modu";
    private static final int PORT = 5555;
    /** Tuş şeridinin en az yüksekliği (dp). */
    private static final int DECK_MIN_DP = 76;

    private StreamView stream;
    private DeckView deck;
    private DeckModeView deckMode;
    private LinearLayout content;
    private boolean deckModeOn;
    private LinearLayout panel;
    private EditText hostInput;
    private TextView statusView;
    private TextView fpsView;

    private boolean streaming;
    private boolean connected;
    private String host = "";
    private final List<Btn> buttons = new ArrayList<Btn>();

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);

        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(Color.BLACK);

        // Üst: görüntü (oranı korur, ortalanır). Alt: tuş şeridi (kalan yükseklik).
        content = new LinearLayout(this);
        content.setOrientation(LinearLayout.VERTICAL);

        stream = new StreamView(this);
        stream.setListener(this);
        stream.setReserveBottom(dp(DECK_MIN_DP));
        LinearLayout.LayoutParams sp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        sp.gravity = Gravity.CENTER_HORIZONTAL;
        content.addView(stream, sp);

        deck = new DeckView(this);
        DeckView.Listener deckListener = new DeckView.Listener() {
            public void onPress(Btn b) {
                stream.sendPress(b.id);
            }

            public void onEdit(Btn b) {
                edit(b);
            }

            public void onAdd() {
                edit(null);
            }

            public void onMode() {
                setDeckMode(true);
            }
        };
        deck.setListener(deckListener);
        content.addView(deck, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        root.addView(content, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        deckMode = new DeckModeView(this);
        deckMode.deck().setListener(deckListener);
        deckMode.setListener(new DeckModeView.Listener() {
            public void onBack() {
                setDeckMode(false);
            }

            public void onMedia(int cmd) {
                stream.sendMedia(cmd);
            }
        });
        root.addView(deckMode, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        statusView = overlayText(Gravity.TOP | Gravity.START);
        fpsView = overlayText(Gravity.TOP | Gravity.END);
        root.addView(statusView);
        root.addView(fpsView);

        panel = buildPanel();
        root.addView(panel, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        setContentView(root);
        deckModeOn = prefs().getBoolean(KEY_DECK, false);
        applyMode();
        showPanel();
    }

    private SharedPreferences prefs() {
        return getSharedPreferences(PREFS, MODE_PRIVATE);
    }

    private void setDeckMode(boolean on) {
        deckModeOn = on;
        prefs().edit().putBoolean(KEY_DECK, on).apply();
        stream.setVideoEnabled(!on);
        applyMode();
    }

    private void applyMode() {
        deckMode.setVisibility(deckModeOn ? View.VISIBLE : View.GONE);
        content.setVisibility(deckModeOn ? View.GONE : View.VISIBLE);
        if (deckModeOn) fpsView.setVisibility(View.GONE);
    }

    private int dp(int v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }

    private TextView overlayText(int gravity) {
        TextView t = new TextView(this);
        t.setTextColor(Color.WHITE);
        t.setBackgroundColor(0x99000000);
        t.setTextSize(13);
        t.setPadding(dp(8), dp(4), dp(8), dp(4));
        t.setVisibility(View.GONE);
        t.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, gravity));
        return t;
    }

    /** Bağlantı ekranı: tüm ekranı kaplar, arkadaki görüntü/şerit dokunuşlarını engeller. */
    private LinearLayout buildPanel() {
        LinearLayout p = new LinearLayout(this);
        p.setOrientation(LinearLayout.VERTICAL);
        p.setGravity(Gravity.CENTER);
        p.setBackgroundColor(Color.BLACK);
        p.setClickable(true);
        p.setPadding(dp(24), dp(24), dp(24), dp(24));

        TextView title = new TextView(this);
        title.setText("Tablet Ekran");
        title.setTextColor(Color.WHITE);
        title.setTextSize(24);
        p.addView(title, new LinearLayout.LayoutParams(dp(280),
                ViewGroup.LayoutParams.WRAP_CONTENT));

        TextView hint = new TextView(this);
        hint.setText("Bilgisayarın IP adresini gir (pc-server çalışıyor olmalı)");
        hint.setTextColor(0xFFBBBBBB);
        hint.setTextSize(14);
        hint.setPadding(0, dp(8), 0, dp(16));
        p.addView(hint, new LinearLayout.LayoutParams(dp(280),
                ViewGroup.LayoutParams.WRAP_CONTENT));

        SharedPreferences prefs = getSharedPreferences(PREFS, MODE_PRIVATE);
        hostInput = new EditText(this);
        hostInput.setHint("192.168.1.10");
        hostInput.setText(prefs.getString(KEY_HOST, ""));
        // Eski temada alan zemini açık renk: okunur kalsın diye koyu zemin + beyaz yazı.
        hostInput.setBackgroundColor(0xFF263238);
        hostInput.setPadding(dp(12), dp(10), dp(12), dp(10));
        hostInput.setTextColor(Color.WHITE);
        hostInput.setHintTextColor(0xFF78909C);
        hostInput.setSingleLine(true);
        hostInput.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        hostInput.setImeOptions(EditorInfo.IME_ACTION_GO);
        hostInput.setOnEditorActionListener(new TextView.OnEditorActionListener() {
            public boolean onEditorAction(TextView v, int actionId, android.view.KeyEvent e) {
                connect();
                return true;
            }
        });
        p.addView(hostInput, new LinearLayout.LayoutParams(dp(280),
                ViewGroup.LayoutParams.WRAP_CONTENT));

        Button go = new Button(this);
        go.setText("Bağlan");
        go.setOnClickListener(new View.OnClickListener() {
            public void onClick(View v) {
                connect();
            }
        });
        p.addView(go, new LinearLayout.LayoutParams(dp(280),
                ViewGroup.LayoutParams.WRAP_CONTENT));
        return p;
    }

    private void connect() {
        String h = hostInput.getText().toString().trim();
        if (h.length() == 0) {
            hostInput.setError("Adres gerekli");
            return;
        }
        host = h;
        getSharedPreferences(PREFS, MODE_PRIVATE).edit().putString(KEY_HOST, h).apply();
        InputMethodManager imm = (InputMethodManager) getSystemService(INPUT_METHOD_SERVICE);
        if (imm != null) imm.hideSoftInputFromWindow(hostInput.getWindowToken(), 0);

        streaming = true;
        if (deckModeOn) stream.setVideoEnabled(false);
        panel.setVisibility(View.GONE);
        stream.start(host, PORT);
    }

    private void showPanel() {
        streaming = false;
        connected = false;
        stream.stop();
        panel.setVisibility(View.VISIBLE);
        statusView.setVisibility(View.GONE);
        fpsView.setVisibility(View.GONE);
    }

    // ---- tuş düzenleme ----

    private void edit(Btn existing) {
        if (!connected) {
            Toast.makeText(this, "Düzenlemek için PC'ye bağlı olmalısın", Toast.LENGTH_SHORT)
                    .show();
            return;
        }
        ButtonEditor.show(this, existing, Btn.nextId(buttons), new ButtonEditor.Callback() {
            public void onSave(Btn b) {
                List<Btn> list = new ArrayList<Btn>(buttons);
                boolean replaced = false;
                for (int i = 0; i < list.size(); i++) {
                    if (list.get(i).id == b.id) {
                        list.set(i, b);
                        replaced = true;
                    }
                }
                if (!replaced) list.add(b);
                // PC kaydeder ve herkese geri yayar; liste o zaman güncellenir.
                stream.sendConfig(Btn.toJson(list));
            }

            public void onDelete(Btn b) {
                List<Btn> list = new ArrayList<Btn>();
                for (Btn x : buttons) if (x.id != b.id) list.add(x);
                stream.sendConfig(Btn.toJson(list));
            }
        });
    }

    // ---- StreamView.Listener ----

    public void onStatus(String text, boolean isConnected) {
        if (!streaming) return;
        connected = isConnected;
        if (isConnected) {
            statusView.setVisibility(View.GONE);
        } else {
            statusView.setText(text);
            statusView.setVisibility(View.VISIBLE);
        }
    }

    public void onStats(String text) {
        if (!streaming || deckModeOn) return;
        DisplayMetrics m = getResources().getDisplayMetrics();
        fpsView.setText("ekran " + m.widthPixels + "x" + m.heightPixels + " · " + text);
        fpsView.setVisibility(View.VISIBLE);
    }

    public void onConfig(String json) {
        List<Btn> list = Btn.parseList(json);
        if (list == null) return; // bozuk ayar: eskisini koru
        buttons.clear();
        buttons.addAll(list);
        deck.setButtons(buttons);
        deckMode.deck().setButtons(buttons);
    }

    public void onPcStatus(String json) {
        PcStatus s = PcStatus.parse(json);
        if (s != null) deckMode.setStatus(s);
    }

    // ---- yaşam döngüsü ----

    @Override
    protected void onPause() {
        super.onPause();
        if (streaming) stream.stop();
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (streaming) stream.start(host, PORT);
    }

    @Override
    public void onBackPressed() {
        if (streaming && deckModeOn) {
            setDeckMode(false);
        } else if (streaming) {
            showPanel();
        } else {
            super.onBackPressed();
        }
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus && Build.VERSION.SDK_INT >= 19) {
            getWindow().getDecorView().setSystemUiVisibility(
                    View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                            | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                            | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                            | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                            | View.SYSTEM_UI_FLAG_FULLSCREEN
                            | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY);
        }
    }
}
