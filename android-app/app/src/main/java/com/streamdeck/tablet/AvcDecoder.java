package com.streamdeck.tablet;

import android.media.MediaCodec;
import android.media.MediaCodecInfo;
import android.media.MediaCodecList;
import android.media.MediaFormat;
import android.os.Build;
import android.view.Surface;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;

/**
 * H.264 (Annex B) erişim birimlerini donanım çözücüyle doğrudan bir Surface'e çözer.
 * Tüm çağrılar tek bir çözme iş parçacığından yapılır; {@link #release()} her iş parçacığından
 * çağrılabilir (bekleyen feed en geç ~10 ms içinde bırakır).
 */
public final class AvcDecoder {

    public interface Listener {
        /** Çıktı boyutu (crop uygulanmış) belli ya da değişti. */
        void onSize(int w, int h);

        /** Çözücüden bir kare çıktı; kuyruğa giriş → çıkış süresi. */
        void onFrame(long latencyNs);

        /** Bir kare yüzeye gönderildi (birikmiş eskiler atılıp en yenisi gösterilir). */
        void onRendered();
    }

    private static final String MIME = "video/avc";

    private final Listener listener;
    private final MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
    private final long[] enqueuedNs = new long[64]; // presentationTimeUs = sıra no → giriş zamanı
    private ByteBuffer[] inBufs; // yalnızca API < 21
    private MediaCodec codec;
    private volatile boolean closed;
    private long seq;

    private AvcDecoder(MediaCodec codec, Listener l) {
        this.codec = codec;
        this.listener = l;
    }

    /** Cihazda "video/avc" çözücü var mı (API 16 uyumlu). */
    public static boolean isSupported() {
        try {
            for (int i = 0; i < MediaCodecList.getCodecCount(); i++) {
                MediaCodecInfo ci = MediaCodecList.getCodecInfoAt(i);
                if (ci.isEncoder()) continue;
                for (String t : ci.getSupportedTypes()) {
                    if (MIME.equalsIgnoreCase(t)) return true;
                }
            }
        } catch (RuntimeException ignored) {
        }
        return false;
    }

    /**
     * Çözücüyü açar. {@code au[off..]} ilk anahtar karedir; SPS/PPS varsa csd-0/csd-1 verilir.
     * Yüzey başka bir üreticiye bağlıysa configure hata verir (RuntimeException).
     * shortcut: w/h yalnızca ipucu (SPS ayrıştırılmıyor), çözücü akıştaki SPS'ten uyarlanır.
     */
    public static AvcDecoder open(Surface s, byte[] au, int off, int w, int h, Listener l)
            throws IOException {
        MediaFormat f = MediaFormat.createVideoFormat(MIME, w, h);
        byte[][] csd = spsPps(au, off);
        if (csd != null) {
            f.setByteBuffer("csd-0", ByteBuffer.wrap(csd[0]));
            f.setByteBuffer("csd-1", ByteBuffer.wrap(csd[1]));
        }
        f.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 1 << 20);
        if (Build.VERSION.SDK_INT >= 30) f.setInteger("low-latency", 1);
        MediaCodec mc = MediaCodec.createDecoderByType(MIME);
        try {
            mc.configure(f, s, null, 0);
            mc.start();
        } catch (RuntimeException e) {
            try {
                mc.release();
            } catch (RuntimeException ignored) {
            }
            throw e;
        }
        AvcDecoder d = new AvcDecoder(mc, l);
        if (Build.VERSION.SDK_INT < 21) d.inBufs = mc.getInputBuffers();
        return d;
    }

    public boolean isClosed() {
        return closed;
    }

    /** Bir AU'yu çözücüye verir (dolu ise çıktıyı boşaltarak bekler). Hata: RuntimeException. */
    public synchronized void feed(byte[] au, int off) {
        int len = au.length - off;
        while (!closed) {
            int i = codec.dequeueInputBuffer(10000);
            if (i >= 0) {
                ByteBuffer b = inBufs != null ? inBufs[i] : codec.getInputBuffer(i);
                b.clear();
                if (len > b.capacity()) throw new IllegalStateException("AU çok büyük");
                b.put(au, off, len);
                enqueuedNs[(int) (seq & 63)] = System.nanoTime();
                codec.queueInputBuffer(i, 0, len, seq++, 0);
                drain(0);
                return;
            }
            drain(0);
        }
    }

    /** Hazır çıktıları boşaltır; birden çok varsa eskileri göstermeden bırakır, en yenisini çizer. */
    public synchronized void drain(int timeoutUs) {
        if (closed) return;
        int pending = -1;
        int to = timeoutUs;
        while (true) {
            int i = codec.dequeueOutputBuffer(info, to);
            to = 0;
            if (i >= 0) {
                long t0 = enqueuedNs[(int) (info.presentationTimeUs & 63)];
                listener.onFrame(System.nanoTime() - t0);
                if (pending >= 0) codec.releaseOutputBuffer(pending, false);
                pending = i;
            } else if (i == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                MediaFormat f = codec.getOutputFormat();
                int w = f.getInteger("width");
                int h = f.getInteger("height");
                if (f.containsKey("crop-right") && f.containsKey("crop-left")
                        && f.containsKey("crop-bottom") && f.containsKey("crop-top")) {
                    w = f.getInteger("crop-right") - f.getInteger("crop-left") + 1;
                    h = f.getInteger("crop-bottom") - f.getInteger("crop-top") + 1;
                }
                listener.onSize(w, h);
            } else if (i == MediaCodec.INFO_TRY_AGAIN_LATER) {
                break;
            } // INFO_OUTPUT_BUFFERS_CHANGED: Surface çıktısında önemsiz
        }
        if (pending >= 0) {
            codec.releaseOutputBuffer(pending, true);
            listener.onRendered();
        }
    }

    public void release() {
        closed = true;
        synchronized (this) {
            if (codec == null) return;
            try {
                codec.stop();
            } catch (RuntimeException ignored) {
            }
            try {
                codec.release();
            } catch (RuntimeException ignored) {
            }
            codec = null;
        }
    }

    // ---- Annex B yardımcıları (saf Java) ----

    /** {@code d[off..]} içindeki NAL'ler: {başlangıç (start code sonrası), bitiş (hariç)}; sondaki sıfırlar atılır. */
    static List<int[]> nals(byte[] d, int off) {
        List<int[]> r = new ArrayList<int[]>();
        int start = -1;
        int i = off;
        while (i + 2 < d.length) {
            if (d[i] == 0 && d[i + 1] == 0 && d[i + 2] == 1) {
                if (start >= 0) r.add(new int[]{start, trimEnd(d, start, i)});
                start = i + 3;
                i += 3;
            } else {
                i++;
            }
        }
        if (start >= 0) r.add(new int[]{start, trimEnd(d, start, d.length)});
        return r;
    }

    private static int trimEnd(byte[] d, int s, int e) {
        while (e > s && d[e - 1] == 0) e--;
        return e;
    }

    /** {SPS, PPS}, her biri 4 baytlık start code ile; ikisi de yoksa null. */
    static byte[][] spsPps(byte[] d, int off) {
        byte[] sps = null;
        byte[] pps = null;
        for (int[] n : nals(d, off)) {
            if (n[0] >= n[1]) continue;
            int t = d[n[0]] & 0x1f;
            if (t == 7 && sps == null) sps = withStartCode(d, n);
            else if (t == 8 && pps == null) pps = withStartCode(d, n);
        }
        return sps != null && pps != null ? new byte[][]{sps, pps} : null;
    }

    private static byte[] withStartCode(byte[] d, int[] n) {
        byte[] r = new byte[4 + n[1] - n[0]];
        r[3] = 1;
        System.arraycopy(d, n[0], r, 4, n[1] - n[0]);
        return r;
    }
}
