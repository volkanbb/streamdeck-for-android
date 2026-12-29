package com.streamdeck.tablet;

import android.content.Context;
import android.graphics.Typeface;

/** Tuş simgeleri: FontAwesome 4.7 (assets/fontawesome.ttf, SIL OFL 1.1). Ad = FontAwesome adı. */
public final class Icons {
    static final String[][] ALL = {
            {"play", "\uf04b"},
            {"pause", "\uf04c"},
            {"stop", "\uf04d"},
            {"step-backward", "\uf048"},
            {"step-forward", "\uf051"},
            {"backward", "\uf04a"},
            {"forward", "\uf04e"},
            {"volume-up", "\uf028"},
            {"volume-down", "\uf027"},
            {"volume-off", "\uf026"},
            {"microphone", "\uf130"},
            {"microphone-slash", "\uf131"},
            {"headphones", "\uf025"},
            {"music", "\uf001"},
            {"video-camera", "\uf03d"},
            {"camera", "\uf030"},
            {"film", "\uf008"},
            {"image", "\uf03e"},
            {"desktop", "\uf108"},
            {"terminal", "\uf120"},
            {"code", "\uf121"},
            {"keyboard-o", "\uf11c"},
            {"mouse-pointer", "\uf245"},
            {"window-maximize", "\uf2d0"},
            {"window-minimize", "\uf2d1"},
            {"clipboard", "\uf0ea"},
            {"files-o", "\uf0c5"},
            {"scissors", "\uf0c4"},
            {"globe", "\uf0ac"},
            {"chrome", "\uf268"},
            {"firefox", "\uf269"},
            {"youtube-play", "\uf16a"},
            {"spotify", "\uf1bc"},
            {"twitch", "\uf1e8"},
            {"steam", "\uf1b6"},
            {"gamepad", "\uf11b"},
            {"comment", "\uf075"},
            {"comments", "\uf086"},
            {"envelope", "\uf0e0"},
            {"telegram", "\uf2c6"},
            {"whatsapp", "\uf232"},
            {"slack", "\uf198"},
            {"github", "\uf09b"},
            {"reddit", "\uf1a1"},
            {"twitter", "\uf099"},
            {"instagram", "\uf16d"},
            {"folder-open", "\uf07c"},
            {"file", "\uf15b"},
            {"home", "\uf015"},
            {"search", "\uf002"},
            {"cog", "\uf013"},
            {"sliders", "\uf1de"},
            {"power-off", "\uf011"},
            {"lock", "\uf023"},
            {"unlock", "\uf09c"},
            {"moon-o", "\uf186"},
            {"sun-o", "\uf185"},
            {"lightbulb-o", "\uf0eb"},
            {"bolt", "\uf0e7"},
            {"star", "\uf005"},
            {"heart", "\uf004"},
            {"bell", "\uf0f3"},
            {"calendar", "\uf073"},
            {"clock-o", "\uf017"},
            {"download", "\uf019"},
            {"upload", "\uf093"},
            {"refresh", "\uf021"},
            {"trash", "\uf1f8"},
            {"pencil", "\uf040"},
            {"link", "\uf0c1"},
            {"external-link", "\uf08e"},
            {"rocket", "\uf135"},
            {"magic", "\uf0d0"},
            {"paint-brush", "\uf1fc"},
            {"bug", "\uf188"},
            {"database", "\uf1c0"},
            {"server", "\uf233"},
            {"wifi", "\uf1eb"},
            {"bluetooth", "\uf293"},
            {"print", "\uf02f"},
            {"eye", "\uf06e"},
            {"eye-slash", "\uf070"},
            {"user", "\uf007"},
            {"users", "\uf0c0"},
            {"thumbs-up", "\uf164"},
            {"coffee", "\uf0f4"},
            {"gift", "\uf06b"},
            {"shopping-cart", "\uf07a"},
            {"linux", "\uf17c"},
            {"windows", "\uf17a"},
            {"apple", "\uf179"},
            {"android", "\uf17b"},
            {"check", "\uf00c"},
            {"times", "\uf00d"},
            {"plus", "\uf067"},
            {"minus", "\uf068"}};

    private static Typeface face;

    private Icons() {
    }

    static synchronized Typeface face(Context c) {
        if (face == null) face = Typeface.createFromAsset(c.getAssets(), "fontawesome.ttf");
        return face;
    }

    /** Bilinmeyen ad -> null. */
    static String glyph(String name) {
        if (name == null || name.length() == 0) return null;
        for (String[] e : ALL) if (e[0].equals(name)) return e[1];
        return null;
    }
}
