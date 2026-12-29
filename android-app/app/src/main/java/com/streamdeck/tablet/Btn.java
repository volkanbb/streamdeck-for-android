package com.streamdeck.tablet;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.util.Base64;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.List;

/** Bir Stream Deck tuşu. PC'deki buttons.json ile aynı alanlar. */
public class Btn {
    public static final String KEYS = "keys";
    public static final String MEDIA = "media";
    public static final String CMD = "cmd";
    public static final String TEXT = "text";

    public static final int DEFAULT_COLOR = 0xFF455A64;

    public int id;
    public String label = "";
    public String color = "#455A64";
    public String type = KEYS;
    public String value = "";
    /** FontAwesome simge adı (Icons) ya da boş. */
    public String icon = "";
    /** Base64 PNG/JPEG ya da boş; varsa simgenin yerine çizilir. */
    public String image = "";
    private Bitmap bitmap;
    private String bitmapOf;

    public Btn() {
    }

    public Btn(Btn o) {
        id = o.id;
        label = o.label;
        color = o.color;
        type = o.type;
        value = o.value;
        icon = o.icon;
        image = o.image;
    }

    /** Tuş resmi (önbellekli); yoksa ya da bozuksa null. */
    public Bitmap bitmap() {
        if (image.length() == 0) return null;
        if (!image.equals(bitmapOf)) {
            bitmapOf = image;
            try {
                byte[] b = Base64.decode(image, Base64.DEFAULT);
                bitmap = BitmapFactory.decodeByteArray(b, 0, b.length);
            } catch (IllegalArgumentException e) {
                bitmap = null;
            }
        }
        return bitmap;
    }

    public int colorInt() {
        try {
            return Color.parseColor(color);
        } catch (IllegalArgumentException e) {
            return DEFAULT_COLOR;
        }
    }

    public static List<Btn> parseList(String json) {
        List<Btn> list = new ArrayList<Btn>();
        try {
            JSONArray a = new JSONObject(json).getJSONArray("buttons");
            for (int i = 0; i < a.length(); i++) {
                JSONObject o = a.getJSONObject(i);
                Btn b = new Btn();
                b.id = o.getInt("id");
                b.label = o.optString("label", "");
                b.color = o.optString("color", "#455A64");
                b.type = o.optString("type", KEYS);
                b.value = o.optString("value", "");
                b.icon = o.optString("icon", "");
                b.image = o.optString("image", "");
                list.add(b);
            }
        } catch (JSONException e) {
            // bozuk ayar: boş liste döner, mevcut tuşlar korunur (çağıran karar verir)
            return null;
        }
        return list;
    }

    public static String toJson(List<Btn> list) {
        try {
            JSONArray a = new JSONArray();
            for (Btn b : list) {
                JSONObject o = new JSONObject();
                o.put("id", b.id);
                o.put("label", b.label);
                o.put("color", b.color);
                o.put("type", b.type);
                o.put("value", b.value);
                if (b.icon.length() > 0) o.put("icon", b.icon);
                if (b.image.length() > 0) o.put("image", b.image);
                a.put(o);
            }
            return new JSONObject().put("buttons", a).toString();
        } catch (JSONException e) {
            throw new IllegalStateException(e);
        }
    }

    public static int nextId(List<Btn> list) {
        int max = 0;
        for (Btn b : list) max = Math.max(max, b.id);
        return max + 1;
    }
}
