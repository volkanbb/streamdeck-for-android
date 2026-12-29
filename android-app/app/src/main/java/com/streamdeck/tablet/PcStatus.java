package com.streamdeck.tablet;

import org.json.JSONException;
import org.json.JSONObject;

/** PC durum JSON'unun görünüm modeli. Bilinmeyen sayısal alan NaN, bilinmeyen metin null. */
public class PcStatus {
    public double cpu = Double.NaN, ram = Double.NaN, ramUsed = Double.NaN, ramTotal = Double.NaN;
    public double temp = Double.NaN, gpu = Double.NaN, gpuTemp = Double.NaN;
    public double netRx = Double.NaN, netTx = Double.NaN;
    public boolean hasMedia;
    public String title, artist, album, status, player;
    public double pos = Double.NaN, len = Double.NaN;
    /** Çalan uygulamanın ses düzeyi 0–100; bilinmiyorsa NaN. */
    public double vol = Double.NaN;

    public boolean playing() {
        return "Playing".equals(status);
    }

    /** Bozuk JSON'da null döner. */
    public static PcStatus parse(String json) {
        try {
            JSONObject o = new JSONObject(json);
            PcStatus s = new PcStatus();
            s.cpu = num(o, "cpu");
            s.ram = num(o, "ram");
            s.ramUsed = num(o, "ram_used");
            s.ramTotal = num(o, "ram_total");
            s.temp = num(o, "temp");
            s.gpu = num(o, "gpu");
            s.gpuTemp = num(o, "gpu_temp");
            s.netRx = num(o, "net_rx");
            s.netTx = num(o, "net_tx");
            JSONObject m = o.isNull("media") ? null : o.optJSONObject("media");
            if (m != null) {
                s.hasMedia = true;
                s.title = str(m, "title");
                s.artist = str(m, "artist");
                s.album = str(m, "album");
                s.status = str(m, "status");
                s.player = str(m, "player");
                s.pos = num(m, "pos");
                s.len = num(m, "len");
                s.vol = num(m, "vol");
            }
            return s;
        } catch (JSONException e) {
            return null;
        }
    }

    private static double num(JSONObject o, String k) {
        return o.isNull(k) ? Double.NaN : o.optDouble(k, Double.NaN);
    }

    private static String str(JSONObject o, String k) {
        if (o.isNull(k)) return null;
        String v = o.optString(k, "");
        return v.length() == 0 ? null : v;
    }

    /** 63.2 -> "1:03", 3725 -> "1:02:05"; bilinmeyen -> "--:--". */
    public static String fmtTime(double sec) {
        if (Double.isNaN(sec) || sec < 0) return "--:--";
        long t = (long) sec;
        long h = t / 3600, m = (t / 60) % 60, s = t % 60;
        return h > 0 ? String.format("%d:%02d:%02d", h, m, s) : String.format("%d:%02d", m, s);
    }

    /** KB/s -> "120 KB/s" / "1.5 MB/s"; bilinmeyen -> "—". */
    public static String fmtRate(double kb) {
        if (Double.isNaN(kb)) return "—";
        return kb >= 1024 ? String.format("%.1f MB/s", kb / 1024) : String.format("%.0f KB/s", kb);
    }
}
