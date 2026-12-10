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
    }

    private static final int MSG_FRAME = 1;
    private static final int MSG_CONFIG = 4;
    // tablet → PC
    private static final int ACK = 3;
    private static final int C_TOUCH = 4;
    private static final int C_PRESS = 5;
    private static final int C_SET_CONFIG = 6;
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
    }

    public void surfaceChanged(SurfaceHolder holder, int format, int w, int h) {
        surfaceReady = true;
        requestRedraw();
    }

    public void surfaceDestroyed(SurfaceHolder holder) {
        surfaceReady = false;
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

    /** İlk parmak: bilgisayardaki sanal monitörde fare gibi çalışır. */
    @Override
    public boolean onTouchEvent(MotionEvent e) {
        int w = getWidth();
        int h = getHeight();
        if (w <= 0 || h <= 0 || videoW <= 0) return false;
        int action;
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                action = 0;
                break;
            case MotionEvent.ACTION_MOVE:
                action = 1;
                break;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                action = 2;
                break;
            default:
                return true; // ikinci parmak vb. yok sayılır
        }
        int x = clamp16(e.getX() / w);
        int y = clamp16(e.getY() / h);
        writeAsync(new byte[]{C_TOUCH, (byte) action,
                (byte) (x >>> 8), (byte) x, (byte) (y >>> 8), (byte) y});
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
            if (shown != null && (fresh != null || wantRedraw)) {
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
                final String text = String.format(
                        "ağ %d/sn · çözülen %d/sn · çizilen %d/sn · çözme %d ms · çizim %d ms · %d KB/kare · %.1f Mbit/sn",
                        Math.round((rx - lastRx) / secs),
                        Math.round(decoded / secs),
                        Math.round(drawn / secs),
                        decoded == 0 ? 0 : dns / decoded / 1000000,
                        drawn == 0 ? 0 : drawNs / drawn / 1000000,
                        rx == lastRx ? 0 : (rxb - lastRxBytes) / (rx - lastRx) / 1024,
                        (rxb - lastRxBytes) * 8 / secs / 1e6);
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
