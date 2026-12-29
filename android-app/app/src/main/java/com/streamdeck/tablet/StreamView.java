package com.streamdeck.tablet;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.Looper;
import android.os.Process;
import android.os.SystemClock;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.SurfaceView;

import java.io.BufferedInputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.util.ArrayList;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;

/**
 * PC'den gelen JPEG karelerini çizen görünüm.
 *
 * İş parçacıkları:
 *  - ağ: kareleri okur, yalnızca EN YENİSİNİ saklar (gecikme birikmez);
 *  - çözücüler (1-3 adet): JPEG kareleri birbirinden bağımsız olduğundan PARALEL çözülür,
 *    çok çekirdekli eski tabletlerde çözme hızı çekirdek sayısıyla artar;
 *  - çizim: en yeni çözülmüş kareyi ekrana basar, sıra dışı kalan eski kareyi atar.
 *
 * Yüzey, video boyutuna SABİTLENİR (setFixedSize): kare 1:1 kopyalanır, ölçekleme
 * işini ekran bileşeni (GPU) yapar.
 *
 * PC→tablet çerçeve: [tür: 1 bayt][uzunluk: 4 bayt, büyük-endian][veri]
 *   tür 1 = JPEG, tür 2 = canlı tut. Tablet→PC: kare işlenince tek bayt 3 (akış kontrolü).
 */
public class StreamView extends SurfaceView implements SurfaceHolder.Callback {

    public interface Listener {
        /** Ana iş parçacığında çağrılır. */
        void onStatus(String text, boolean connected);

        /** Saniyede bir: ağ / çözme / çizim ölçümleri. */
        void onStats(String text);

        /** PC'den tuş ayarı (JSON) geldi. */
        void onConfig(String json);

        /** PC durumu (JSON: işlemci, bellek, sıcaklık, çalan medya); ~saniyede bir. */
        void onPcStatus(String json);

        /** Çalan parçanın kapağı değişti; null = kapak yok. */
        void onArt(android.graphics.Bitmap art);
    }

    private static final int MSG_FRAME = 1;
    private static final int MSG_CONFIG = 4;
    private static final int MSG_AVC = 5;
    private static final int MSG_STATUS = 6;
    private static final int MSG_ART = 7;
    private static final int C_APPVOL = 12;
    // tablet → PC
    private static final int ACK = 3;
    private static final int C_TOUCH = 4;
    private static final int C_PRESS = 5;
    private static final int C_SET_CONFIG = 6;
    private static final int C_HELLO = 8;
    private static final int C_VIDEO = 9;
    private static final int C_MEDIA = 10;
    private static final int C_LOG = 11;
    private static final byte[] ACK_BYTES = {ACK};
    private static final int MAX_FRAME = 8 * 1024 * 1024;
    private static final int MAX_WORKERS = 3;
    private static final byte[] EMPTY = new byte[0];

    private final Handler ui = new Handler(Looper.getMainLooper());
    private final Rect dst = new Rect();

    private Listener listener;
    private volatile int generation;
    private volatile Socket socket;
    private volatile OutputStream out;
    private final Object txLock = new Object();
    private final Handler tx;
    /** Alttaki tuş şeridine ayrılan en az yükseklik (piksel). */
    private volatile int reserveBottom;
    private volatile boolean surfaceReady;

    // video boyutu (en-boy oranı düzeni için)
    private volatile int videoW;
    private volatile int videoH;

    // ağ ölçümleri
    private volatile int rxFrames;
    private volatile long rxBytes;
    private long nextSeq; // yalnızca ağ iş parçacığı; yeniden bağlanmada da artmaya devam eder

    // çözücü ölçümleri
    private final AtomicLong decodeNs = new AtomicLong();
    private final AtomicInteger decodedCount = new AtomicInteger();

    // H.264: AU'lar kayıpsız, sırayla; çözücü avc iş parçacığında. avcMode: bu bağlantıda merhaba(1)
    // gönderildi → JPEG çizilmez (yüzeyde tek üretici: MediaCodec).
    private final boolean avcSupported = AvcDecoder.isSupported();
    private volatile boolean avcMode;
    private volatile boolean avcBroken; // uygulama ömrü boyunca JPEG'de kal
    private volatile int avcFails;
    private volatile AvcDecoder curDec;
    private final LinkedBlockingQueue<byte[]> avcQueue = new LinkedBlockingQueue<byte[]>();
    private final AtomicInteger avcShown = new AtomicInteger();

    // en yeni işlenmemiş ham kare (lock ile korunur)
    private final Object lock = new Object();
    private byte[] pendingJpeg;
    private long pendingSeq;

    // çözülmüş kareler (readyLock ile korunur)
    private final Object readyLock = new Object();
    private Bitmap ready;
    private long lastReadySeq;
    private boolean redraw;
    private final ArrayList<Bitmap> free = new ArrayList<Bitmap>();

    public StreamView(Context context) {
        super(context);
        // Ağa yazma ana iş parçacığında yapılamaz: dokunma/tuş mesajları bu iş parçacığından gider.
        HandlerThread ht = new HandlerThread("tx");
        ht.start();
        tx = new Handler(ht.getLooper());
        getHolder().addCallback(this);
        // Bitmap RGB_565 ile aynı biçim: kopyalarken renk dönüşümü gerekmez.
        getHolder().setFormat(PixelFormat.RGB_565);
    }

    public void setListener(Listener l) {
        listener = l;
    }

    public void setReserveBottom(int px) {
        reserveBottom = px;
        requestLayout();
    }

    public void start(final String host, final int port) {
        stop();
        final int gen = generation;
        thread("net", new Runnable() {
            public void run() {
                netLoop(gen, host, port);
            }
        });
        thread("render", new Runnable() {
            public void run() {
                renderLoop(gen);
            }
        });
        thread("avc", new Runnable() {
            public void run() {
                avcLoop(gen);
            }
        });
        int workers = Math.max(1, Math.min(MAX_WORKERS,
                Runtime.getRuntime().availableProcessors() - 1));
        for (int i = 0; i < workers; i++) {
            thread("decode" + i, new Runnable() {
                public void run() {
                    decodeLoop(gen);
                }
            });
        }
    }

    private static void thread(String name, Runnable r) {
        new Thread(r, name).start();
    }

    public void stop() {
        generation++;
        Socket s = socket;
        if (s != null) {
            try {
                s.close();
            } catch (IOException ignored) {
            }
        }
        synchronized (lock) {
            pendingJpeg = null;
            lock.notifyAll();
        }
        synchronized (readyLock) {
            readyLock.notifyAll();
        }
        avcQueue.clear();
        releaseDecoder(); // yenisi aynı yüzeye bağlanmadan önce eskisi bırakılmış olsun
    }

    private void releaseDecoder() {
        AvcDecoder d = curDec;
        if (d != null) d.release();
    }

    /** Merhaba: H.264 yeteneği. (1) tekrar gönderilince PC anahtar kare ister. */
    private void sendHello() {
        boolean on = avcSupported && !avcBroken;
        avcMode = on;
        writeAsync(new byte[]{C_HELLO, (byte) (on ? 1 : 0)});
    }

    // ---- yerleşim: video oranını koruyarak sığdır ----

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        int pw = MeasureSpec.getSize(widthSpec);
        int ph = Math.max(1, MeasureSpec.getSize(heightSpec) - reserveBottom);
        int vw = videoW;
        int vh = videoH;
        if (vw <= 0 || vh <= 0) {
            setMeasuredDimension(pw, ph);
            return;
        }
        float scale = Math.min(pw / (float) vw, ph / (float) vh);
        setMeasuredDimension(Math.round(vw * scale), Math.round(vh * scale));
    }

    // ---- SurfaceHolder.Callback ----

    public void surfaceCreated(SurfaceHolder holder) {
        surfaceReady = true;
        if (avcMode && out != null) sendHello(); // yüzey yeniden geldi: yeni IDR iste
    }

    public void surfaceChanged(SurfaceHolder holder, int format, int w, int h) {
        surfaceReady = true;
        requestRedraw();
    }

    public void surfaceDestroyed(SurfaceHolder holder) {
        surfaceReady = false;
        releaseDecoder(); // yüzey bu çağrıdan sonra kullanılamaz
    }

    private void requestRedraw() {
        synchronized (readyLock) {
            redraw = true;
            readyLock.notifyAll();
        }
    }

    // ---- ağ ----

    private void post(final String text, final boolean connected) {
        ui.post(new Runnable() {
            public void run() {
                if (listener != null) listener.onStatus(text, connected);
            }
        });
    }

    /** PC'ye "bir kareyi işledim" bildirir; PC en fazla birkaç işlenmemiş kare yollar. */
    private void sendAck() {
        write(ACK_BYTES);
    }

    private void write(byte[] data) {
        OutputStream o = out;
        if (o == null) return;
        try {
            synchronized (txLock) {
                o.write(data);
                o.flush();
            }
        } catch (IOException ignored) {
            // bağlantı kopmuşsa ağ iş parçacığı zaten yeniden bağlanır
        }
    }

    private void writeAsync(final byte[] data) {
        tx.post(new Runnable() {
            public void run() {
                write(data);
            }
        });
    }

    /** Tuşa basıldı: PC ayarındaki eylemi çalıştırır. */
    public void sendPress(int id) {
        writeAsync(new byte[]{C_PRESS, (byte) (id >>> 24), (byte) (id >>> 16),
                (byte) (id >>> 8), (byte) id});
    }

    private volatile boolean videoEnabled = true;

    /** Görüntüyü aç/kapat (Stream Deck modunda kapalı: PC kare göndermez, tablet çözmez). */
    public void setVideoEnabled(boolean on) {
        videoEnabled = on;
        writeAsync(new byte[]{C_VIDEO, (byte) (on ? 1 : 0)});
    }

    /** Mini oynatıcı: 0 önceki, 1 oynat/duraklat, 2 sonraki. */
    public void sendMedia(int cmd) {
        writeAsync(new byte[]{C_MEDIA, (byte) cmd});
    }

    /** Çalan uygulamanın ses düzeyi (0–100); PC yalnız o uygulamanın sesini değiştirir. */
    public void sendAppVolume(int percent) {
        writeAsync(new byte[]{C_APPVOL, (byte) Math.max(0, Math.min(100, percent))});
    }

    /** [id u32][PNG/JPEG]; en çok ~512 piksele küçültülerek çözülür. Boş/bozuk -> null. */
    static android.graphics.Bitmap decodeArt(byte[] d) {
        if (d.length <= 4) return null;
        android.graphics.BitmapFactory.Options o = new android.graphics.BitmapFactory.Options();
        o.inJustDecodeBounds = true;
        android.graphics.BitmapFactory.decodeByteArray(d, 4, d.length - 4, o);
        if (o.outWidth <= 0 || o.outHeight <= 0) return null;
        int sample = 1;
        while (Math.max(o.outWidth, o.outHeight) / (sample * 2) >= 512) sample *= 2;
        o = new android.graphics.BitmapFactory.Options();
        o.inSampleSize = sample;
        return android.graphics.BitmapFactory.decodeByteArray(d, 4, d.length - 4, o);
    }

    /** Tablet ölçümlerini PC günlüğüne yazdırır (sorun ayıklama için). */
    private void sendLog(String text) {
        byte[] t;
        try {
            t = text.getBytes("UTF-8");
        } catch (java.io.UnsupportedEncodingException e) {
            return;
        }
        int n = Math.min(t.length, 4000);
        byte[] m = new byte[3 + n];
        m[0] = C_LOG;
        m[1] = (byte) (n >>> 8);
        m[2] = (byte) n;
        System.arraycopy(t, 0, m, 3, n);
        writeAsync(m);
    }

    /** Tuş listesinin tamamını PC'ye kaydettirir. */
    public void sendConfig(String json) {
        byte[] j;
        try {
            j = json.getBytes("UTF-8");
        } catch (java.io.UnsupportedEncodingException e) {
            return;
        }
        byte[] m = new byte[5 + j.length];
        m[0] = C_SET_CONFIG;
        m[1] = (byte) (j.length >>> 24);
        m[2] = (byte) (j.length >>> 16);
        m[3] = (byte) (j.length >>> 8);
        m[4] = (byte) j.length;
        System.arraycopy(j, 0, m, 5, j.length);
        writeAsync(m);
    }

    // --- dokunma: tek parmak = fare, iki parmak = kaydırma ---
    private static final int C_SCROLL = 7;
    /** Parmak yer değiştirmeden bu kadar bekleyince basılı tutma sayılır (ms). */
    private static final long HOLD_MS = 180;
    /** Bir parmak pikseli kaç "tekerlek birimi" (120 = bir tık) kaydırır. */
    private static final float SCROLL_GAIN = 2.4f;

    private boolean tPending;   // ilk parmak indi, fare tuşu henüz bilgisayara gönderilmedi
    private boolean tPressed;   // fare tuşu basılı
    private boolean tScrolling; // iki parmak kaydırma modu
    private float tDownX, tDownY, tLastX, tLastY, tAccX, tAccY;
    private final Runnable holdPress = new Runnable() {
        @Override
        public void run() {
            if (tPending && !tScrolling) pressNow(tDownX, tDownY);
        }
    };

    private void sendTouch(int action, float px, float py) {
        int w = getWidth();
        int h = getHeight();
        if (w <= 0 || h <= 0) return;
        int x = clamp16(px / w);
        int y = clamp16(py / h);
        writeAsync(new byte[]{C_TOUCH, (byte) action,
                (byte) (x >>> 8), (byte) x, (byte) (y >>> 8), (byte) y});
    }

    private void pressNow(float x, float y) {
        tPending = false;
        tPressed = true;
        sendTouch(0, x, y);
    }

    private void sendScroll(int dx, int dy) {
        writeAsync(new byte[]{C_SCROLL, (byte) (dx >>> 8), (byte) dx, (byte) (dy >>> 8), (byte) dy});
    }

    /** İlk iki parmağın orta noktası. */
    private void centroid(MotionEvent e, int skip) {
        float sx = 0, sy = 0;
        int n = 0;
        for (int i = 0; i < e.getPointerCount() && n < 2; i++) {
            if (i == skip) continue;
            sx += e.getX(i);
            sy += e.getY(i);
            n++;
        }
        if (n == 0) return;
        tLastX = sx / n;
        tLastY = sy / n;
    }

    /**
     * Tek parmak: bilgisayardaki sanal monitörde fare gibi çalışır (fare tuşu, parmak
     * kıpırdayınca ya da kısa süre basılı kalınca basılır; böylece kaydırmadan önce tıklama olmaz).
     * İki parmak: sürükleyince tekerlek kaydırması.
     */
    @Override
    public boolean onTouchEvent(MotionEvent e) {
        if (getWidth() <= 0 || getHeight() <= 0 || videoW <= 0) return false;
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                removeCallbacks(holdPress);
                tDownX = e.getX();
                tDownY = e.getY();
                tPending = true;
                tPressed = false;
                tScrolling = false;
                postDelayed(holdPress, HOLD_MS);
                break;
            case MotionEvent.ACTION_POINTER_DOWN:
                removeCallbacks(holdPress);
                if (tPressed) { // zaten sürüklüyorduk: bırak, sonra kaydırmaya geç
                    sendTouch(2, e.getX(0), e.getY(0));
                    tPressed = false;
                }
                tPending = false;
                if (!tScrolling) {
                    tScrolling = true;
                    tAccX = 0;
                    tAccY = 0;
                    centroid(e, -1);
                    // İmleç kaydırılacak pencerenin üstüne gelsin (tuşsuz hareket).
                    sendTouch(1, tLastX, tLastY);
                } else {
                    centroid(e, -1);
                }
                break;
            case MotionEvent.ACTION_POINTER_UP:
                if (tScrolling) centroid(e, e.getActionIndex()); // kalan parmaklardan taban çizgisi
                break;
            case MotionEvent.ACTION_MOVE:
                if (tScrolling) {
                    float ox = tLastX, oy = tLastY;
                    centroid(e, -1);
                    // parmak aşağı = içerik aşağı = tekerlek yukarı
                    tAccY += (tLastY - oy) * SCROLL_GAIN;
                    tAccX -= (tLastX - ox) * SCROLL_GAIN;
                    int dy = (int) tAccY;
                    int dx = (int) tAccX;
                    if (dx != 0 || dy != 0) {
                        tAccX -= dx;
                        tAccY -= dy;
                        sendScroll(dx, dy);
                    }
                } else if (tPending) {
                    float slop = android.view.ViewConfiguration.get(getContext()).getScaledTouchSlop();
                    if (Math.abs(e.getX() - tDownX) > slop || Math.abs(e.getY() - tDownY) > slop) {
                        removeCallbacks(holdPress);
                        pressNow(tDownX, tDownY);
                        sendTouch(1, e.getX(), e.getY());
                    }
                } else if (tPressed) {
                    sendTouch(1, e.getX(), e.getY());
                }
                break;
            case MotionEvent.ACTION_UP:
                removeCallbacks(holdPress);
                if (tScrolling) {
                    // kaydırma bitti; tıklama yok
                } else if (tPending) { // kısa dokunuş = tıklama
                    pressNow(tDownX, tDownY);
                    sendTouch(2, tDownX, tDownY);
                } else if (tPressed) {
                    sendTouch(2, e.getX(), e.getY());
                }
                tPending = tPressed = tScrolling = false;
                break;
            case MotionEvent.ACTION_CANCEL:
                removeCallbacks(holdPress);
                if (tPressed) sendTouch(2, e.getX(), e.getY());
                tPending = tPressed = tScrolling = false;
                break;
            default:
                break;
        }
        return true;
    }

    private static int clamp16(float f) {
        return Math.max(0, Math.min(65535, Math.round(f * 65535f)));
    }

    private boolean pause(int gen, long ms) {
        long end = SystemClock.uptimeMillis() + ms;
        while (gen == generation && SystemClock.uptimeMillis() < end) {
            try {
                Thread.sleep(100);
            } catch (InterruptedException e) {
                return false;
            }
        }
        return gen == generation;
    }

    private void netLoop(int gen, String host, int port) {
        while (gen == generation) {
            Socket s = new Socket();
            try {
                post("Bağlanıyor: " + host + ":" + port + " ...", false);
                s.connect(new InetSocketAddress(host, port), 4000);
                s.setTcpNoDelay(true);
                // PC her saniye "canlı tut" yolluyor; 4 sn sessizlik = bağlantı kopmuş.
                s.setSoTimeout(4000);
                socket = s;
                out = s.getOutputStream();
                if (gen != generation) return;
                post("Bağlandı", true);
                avcQueue.clear();
                sendHello(); // ilk JPEG çizilmeden önce
                // Yeniden bağlanınca PC görüntü durumunu bilmez: Stream Deck modundaysak bildir.
                if (!videoEnabled) writeAsync(new byte[]{C_VIDEO, 0});

                DataInputStream in = new DataInputStream(
                        new BufferedInputStream(s.getInputStream(), 64 * 1024));
                while (gen == generation) {
                    int kind = in.readUnsignedByte();
                    int len = in.readInt();
                    if (len < 0 || len > MAX_FRAME) throw new IOException("bozuk çerçeve");
                    byte[] data = len == 0 ? EMPTY : new byte[len];
                    in.readFully(data);
                    if (kind == MSG_CONFIG) {
                        final String json = new String(data, "UTF-8");
                        ui.post(new Runnable() {
                            public void run() {
                                if (listener != null) listener.onConfig(json);
                            }
                        });
                    } else if (kind == MSG_STATUS) {
                        final String json = new String(data, "UTF-8");
                        ui.post(new Runnable() {
                            public void run() {
                                if (listener != null) listener.onPcStatus(json);
                            }
                        });
                    } else if (kind == MSG_ART) {
                        final android.graphics.Bitmap art = decodeArt(data);
                        ui.post(new Runnable() {
                            public void run() {
                                if (listener != null) listener.onArt(art);
                            }
                        });
                    } else if (kind == MSG_AVC) {
                        rxFrames++;
                        rxBytes += len;
                        avcQueue.add(data); // PC en fazla 4 onaysız kare yolladığından sınırlı
                    } else if (kind == MSG_FRAME) {
                        rxFrames++;
                        rxBytes += len;
                        boolean dropped;
                        synchronized (lock) {
                            // İşlenmemiş eski kare ezildiyse onun için de onay ver.
                            dropped = pendingJpeg != null;
                            pendingJpeg = data;
                            pendingSeq = ++nextSeq;
                            lock.notifyAll();
                        }
                        if (dropped) sendAck();
                    }
                }
            } catch (IOException e) {
                if (gen == generation) post("Bağlantı yok, yeniden deneniyor ...", false);
            } finally {
                try {
                    s.close();
                } catch (IOException ignored) {
                }
            }
            if (!pause(gen, 1500)) return;
        }
    }

    // ---- çözme (paralel) ----

    private void decodeLoop(int gen) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_DISPLAY);
        BitmapFactory.Options opts = new BitmapFactory.Options();
        // RGB_565: bellek ve çizim maliyetini yarıya indirir, eski tabletlerde fark yaratır.
        opts.inPreferredConfig = Bitmap.Config.RGB_565;
        opts.inMutable = true;
        // Hız > kalite: daha hızlı IDCT; dithering kapalı.
        opts.inPreferQualityOverSpeed = false;
        opts.inDither = false;

        while (gen == generation) {
            byte[] jpeg;
            long seq;
            synchronized (lock) {
                while (pendingJpeg == null) {
                    if (gen != generation) return;
                    try {
                        lock.wait(1000);
                    } catch (InterruptedException e) {
                        return;
                    }
                }
                if (gen != generation) return;
                jpeg = pendingJpeg;
                seq = pendingSeq;
                pendingJpeg = null;
            }
            if (avcMode) { // H.264 modunda JPEG çizilmez
                sendAck();
                continue;
            }

            Bitmap target = null;
            synchronized (readyLock) {
                if (!free.isEmpty()) target = free.remove(free.size() - 1);
            }

            long t0 = System.nanoTime();
            Bitmap b = decode(jpeg, opts, target);
            decodeNs.addAndGet(System.nanoTime() - t0);
            decodedCount.incrementAndGet();

            if (b != null) {
                synchronized (readyLock) {
                    if (seq > lastReadySeq) {
                        lastReadySeq = seq;
                        // Çizilmemiş eski kare, bir sonraki çözme için geri dönüşüme girer.
                        if (ready != null) free.add(ready);
                        ready = b;
                        readyLock.notifyAll();
                    } else {
                        free.add(b); // daha yeni bir kare önce bitti; bu eski, at
                    }
                }
            }
            sendAck();
        }
    }

    /** `target` (varsa) yeniden kullanılır; boyut uymazsa sıfırdan çözülür. */
    private Bitmap decode(byte[] jpeg, BitmapFactory.Options opts, Bitmap target) {
        opts.inBitmap = target;
        try {
            return BitmapFactory.decodeByteArray(jpeg, 0, jpeg.length, opts);
        } catch (IllegalArgumentException e) {
            // Boyut değişti (ör. PC tarafı yeniden başladı): sıfırdan çöz.
            opts.inBitmap = null;
            try {
                return BitmapFactory.decodeByteArray(jpeg, 0, jpeg.length, opts);
            } catch (RuntimeException e2) {
                return null;
            }
        } catch (RuntimeException e) {
            return null;
        }
    }

    // ---- çizim ----

    private void renderLoop(int gen) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_DISPLAY);

        Bitmap shown = null;
        int drawn = 0;
        long drawNs = 0;
        int lastRx = rxFrames;
        long lastRxBytes = rxBytes;
        long windowStart = SystemClock.uptimeMillis();
        int statWindows = 0;

        while (gen == generation) {
            Bitmap fresh = null;
            boolean wantRedraw;
            synchronized (readyLock) {
                if (ready == null && !redraw) {
                    try {
                        // En fazla 1 sn bekle: ekran hareketsizken de ölçümler güncellensin.
                        readyLock.wait(1000);
                    } catch (InterruptedException e) {
                        return;
                    }
                }
                if (gen != generation) return;
                fresh = ready;
                ready = null;
                wantRedraw = redraw;
                redraw = false;
                if (fresh != null && shown != null) free.add(shown);
            }

            if (fresh != null) {
                shown = fresh;
                if (shown.getWidth() != videoW || shown.getHeight() != videoH) {
                    applyVideoSize(shown.getWidth(), shown.getHeight());
                }
            }
            if (shown != null && !avcMode && (fresh != null || wantRedraw)) {
                long t1 = System.nanoTime();
                draw(shown);
                drawNs += System.nanoTime() - t1;
                if (fresh != null) drawn++;
            }

            long now = SystemClock.uptimeMillis();
            if (now - windowStart >= 1000) {
                float secs = (now - windowStart) / 1000f;
                int rx = rxFrames;
                long rxb = rxBytes;
                int decoded = decodedCount.getAndSet(0);
                long dns = decodeNs.getAndSet(0);
                drawn += avcShown.getAndSet(0);
                final String text = (avcMode ? "H.264 · " : "JPEG · ") + String.format(
                        "ağ %d/sn · çözülen %d/sn · çizilen %d/sn · çözme %d ms · çizim %d ms · %d KB/kare · %.1f Mbit/sn",
                        Math.round((rx - lastRx) / secs),
                        Math.round(decoded / secs),
                        Math.round(drawn / secs),
                        decoded == 0 ? 0 : dns / decoded / 1000000,
                        drawn == 0 ? 0 : drawNs / drawn / 1000000,
                        rx == lastRx ? 0 : (rxb - lastRxBytes) / (rx - lastRx) / 1024,
                        (rxb - lastRxBytes) * 8 / secs / 1e6);
                if (++statWindows % 5 == 0 && (rx != lastRx || decoded > 0)) sendLog(text);
                lastRx = rx;
                lastRxBytes = rxb;
                drawn = 0;
                drawNs = 0;
                windowStart = now;
                ui.post(new Runnable() {
                    public void run() {
                        if (listener != null) listener.onStats(text);
                    }
                });
            }
        }
    }

    // ---- H.264 (MediaCodec → Surface) ----

    private final AvcDecoder.Listener avcListener = new AvcDecoder.Listener() {
        public void onSize(int w, int h) {
            if (w != videoW || h != videoH) applyVideoSize(w, h);
        }

        public void onFrame(long latencyNs) {
            decodedCount.incrementAndGet();
            decodeNs.addAndGet(latencyNs);
            avcFails = 0;
        }

        public void onRendered() {
            avcShown.incrementAndGet();
        }
    };

    private void avcLoop(int gen) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_DISPLAY);
        AvcDecoder dec = null;
        try {
            while (gen == generation) {
                if (dec != null && dec.isClosed()) dec = null; // yüzey gitti / stop()
                byte[] au = avcQueue.poll();
                if (au == null) {
                    if (dec != null) {
                        try {
                            dec.drain(5000);
                        } catch (RuntimeException e) {
                            dec.release();
                            dec = null;
                            avcFailed(false);
                            continue;
                        }
                        au = avcQueue.poll();
                    } else {
                        try {
                            au = avcQueue.poll(100, TimeUnit.MILLISECONDS);
                        } catch (InterruptedException e) {
                            return;
                        }
                    }
                    if (au == null) continue;
                }
                boolean key = au.length > 1 && (au[0] & 1) != 0;
                if (!avcMode || !surfaceReady || au.length < 2 || (dec == null && !key)) {
                    sendAck(); // at (çözücü yok / yüzey yok / anahtar kare bekleniyor)
                    continue;
                }
                if (dec == null) {
                    try {
                        // shortcut: ipucu boyutu; gerçek boyut çıktı biçiminden gelir
                        dec = AvcDecoder.open(getHolder().getSurface(), au, 1,
                                videoW > 0 ? videoW : 1280, videoH > 0 ? videoH : 720, avcListener);
                        curDec = dec;
                    } catch (Exception e) { // configure: yüzey CPU ile kullanılmış olabilir
                        avcBroken = true;
                        sendHello(); // merhaba(0)
                        sendAck();
                        continue;
                    }
                }
                try {
                    dec.feed(au, 1);
                } catch (RuntimeException e) {
                    dec.release();
                    dec = null;
                    avcFailed(false);
                }
                sendAck();
            }
        } finally {
            if (dec != null) dec.release();
            if (curDec == dec) curDec = null;
        }
    }

    /** Çalışma hatası: bir kez yeniden dene (merhaba(1) → IDR), ikincisinde JPEG'e dön. */
    private void avcFailed(boolean configure) {
        if (configure || ++avcFails >= 2) avcBroken = true;
        sendHello();
    }

    /** Video boyutu değişince yüzeyi o boyuta sabitle ve yerleşimi yenile. */
    private void applyVideoSize(final int w, final int h) {
        videoW = w;
        videoH = h;
        ui.post(new Runnable() {
            public void run() {
                getHolder().setFixedSize(w, h);
                requestLayout();
            }
        });
    }

    private void draw(Bitmap b) {
        if (!surfaceReady) return;
        SurfaceHolder holder = getHolder();
        Canvas c = null;
        try {
            c = holder.lockCanvas();
            if (c == null) return;
            // Yüzey video boyutuna sabit olduğundan çoğunlukla 1:1 kopyalanır.
            // Geçiş anında boyutlar farklıysa tüm yüzeye sığdırılır.
            dst.set(0, 0, c.getWidth(), c.getHeight());
            c.drawBitmap(b, null, dst, null);
        } catch (RuntimeException ignored) {
            // yüzey arada yok olmuş olabilir
        } finally {
            if (c != null) {
                try {
                    holder.unlockCanvasAndPost(c);
                } catch (RuntimeException ignored) {
                }
            }
        }
    }
}
