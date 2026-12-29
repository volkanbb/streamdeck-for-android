//! Yakalama/ağ iş parçacıkları arasındaki ortak durum: en son kare (JPEG ve/veya H.264),
//! tuş ayarı, PC durumu ve albüm kapağı. Yavaş bir istemci kare biriktirmez: her zaman yalnızca en yenisi gönderilir.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Inner {
    seq: u64,
    jpeg: Option<Arc<Vec<u8>>>,
    avc_seq: u64,
    avc: Option<(Arc<Vec<u8>>, bool)>,
    cfg_ver: u64,
    cfg: Option<Arc<String>>,
    status_ver: u64,
    status: Option<Arc<String>>,
    art_ver: u64,
    art: Option<Arc<Vec<u8>>>,
}

pub enum Event {
    Frame(u64, Arc<Vec<u8>>),
    /// H.264 erişim birimi (Annex B) ve anahtar kare (IDR) olup olmadığı.
    Avc(u64, Arc<Vec<u8>>, bool),
    Config(u64, Arc<String>),
    Status(u64, Arc<String>),
    /// Albüm kapağı: `[id u32 BE][görüntü baytları]`.
    Art(u64, Arc<Vec<u8>>),
}

/// İstemcinin şu an hangi biçimde görüntü istediği.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Want {
    None,
    Jpeg,
    Avc,
}

/// İstemcinin son gördüğü sürümler.
#[derive(Default, Clone, Copy)]
pub struct Seen {
    pub seq: u64,
    pub avc_seq: u64,
    pub cfg_ver: u64,
    pub status_ver: u64,
    pub art_ver: u64,
}

#[derive(Default)]
pub struct FrameHub {
    inner: Mutex<Inner>,
    cv: Condvar,
    clients: AtomicUsize,
    /// JPEG isteyen (görüntüsü açık) istemci sayısı.
    jpeg_clients: AtomicUsize,
    /// Şu an yeni H.264 karesi bekleyen (akış kontrolü kapısı açık) istemci sayısı.
    avc_waiting: AtomicUsize,
    keyframe_request: AtomicBool,
    avc_supported: AtomicBool,
}

impl FrameHub {
    pub fn publish(&self, jpeg: Vec<u8>) {
        let mut g = self.inner.lock().unwrap();
        g.seq += 1;
        g.jpeg = Some(Arc::new(jpeg));
        self.cv.notify_all();
    }

    /// H.264 erişim birimi yayınlar (Annex B, SPS/PPS anahtar karede gömülü).
    #[allow(dead_code)]
    pub fn publish_avc(&self, au: Vec<u8>, key: bool) {
        let mut g = self.inner.lock().unwrap();
        g.avc_seq += 1;
        g.avc = Some((Arc::new(au), key));
        self.cv.notify_all();
    }

    /// Yeni tuş ayarını (JSON) tüm istemcilere duyurur.
    pub fn publish_config(&self, json: String) {
        let mut g = self.inner.lock().unwrap();
        g.cfg_ver += 1;
        g.cfg = Some(Arc::new(json));
        self.cv.notify_all();
    }

    /// PC durumunu (işlemci, bellek, çalan medya; JSON) tüm istemcilere duyurur.
    #[allow(dead_code)]
    pub fn publish_status(&self, json: String) {
        let mut g = self.inner.lock().unwrap();
        g.status_ver += 1;
        g.status = Some(Arc::new(json));
        self.cv.notify_all();
    }

    /// Albüm kapağını duyurur; `id` 0 ve boş `image` = kapak yok.
    #[allow(dead_code)]
    pub fn publish_art(&self, id: u32, image: &[u8]) {
        let data = [&id.to_be_bytes()[..], image].concat();
        let mut g = self.inner.lock().unwrap();
        g.art_ver += 1;
        g.art = Some(Arc::new(data));
        self.cv.notify_all();
    }

    pub fn config(&self) -> Option<Arc<String>> {
        self.inner.lock().unwrap().cfg.clone()
    }

    /// Ayar, kapak, durum ya da (istenen biçimde) yeni kare gelene kadar en çok `timeout` bekler.
    pub fn wait_event(&self, seen: &Seen, want: Want, timeout: Duration) -> Option<Event> {
        let fresh = |i: &Inner| {
            i.cfg_ver != seen.cfg_ver
                || i.status_ver != seen.status_ver
                || i.art_ver != seen.art_ver
                || (want == Want::Jpeg && i.seq != seen.seq)
                || (want == Want::Avc && i.avc_seq != seen.avc_seq)
        };
        let g = self.inner.lock().unwrap();
        let (g, _) = self.cv.wait_timeout_while(g, timeout, |i| !fresh(i)).unwrap();
        if g.cfg_ver != seen.cfg_ver {
            return g.cfg.clone().map(|c| Event::Config(g.cfg_ver, c));
        }
        if g.art_ver != seen.art_ver {
            return g.art.clone().map(|a| Event::Art(g.art_ver, a));
        }
        if g.status_ver != seen.status_ver {
            return g.status.clone().map(|s| Event::Status(g.status_ver, s));
        }
        match want {
            Want::Jpeg if g.seq != seen.seq => g.jpeg.clone().map(|j| Event::Frame(g.seq, j)),
            Want::Avc if g.avc_seq != seen.avc_seq => g
                .avc
                .as_ref()
                .map(|(a, k)| Event::Avc(g.avc_seq, a.clone(), *k)),
            _ => None,
        }
    }

    /// Şu an bağlı istemci sayısı (Windows sunucusu boştayken yakalamayı durdurur).
    #[allow(dead_code)]
    pub fn clients(&self) -> usize {
        self.clients.load(Ordering::Relaxed)
    }

    pub fn client_connected(&self) {
        self.clients.fetch_add(1, Ordering::Relaxed);
    }

    pub fn client_gone(&self) {
        self.clients.fetch_sub(1, Ordering::Relaxed);
    }

    /// İstemcinin istediği biçim değişti: sayaçları güncelle.
    pub fn mode_changed(&self, old: Want, new: Want) {
        if old == new {
            return;
        }
        if old == Want::Jpeg {
            self.jpeg_clients.fetch_sub(1, Ordering::Relaxed);
        }
        if new == Want::Jpeg {
            self.jpeg_clients.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// JPEG isteyen istemci var mı (kodlayıcı yoksa JPEG sıkıştırmaz).
    #[allow(dead_code)]
    pub fn jpeg_wanted(&self) -> bool {
        self.jpeg_clients.load(Ordering::Relaxed) > 0
    }

    pub fn avc_waiting_add(&self, d: isize) {
        if d >= 0 {
            self.avc_waiting.fetch_add(d as usize, Ordering::Relaxed);
        } else {
            self.avc_waiting.fetch_sub((-d) as usize, Ordering::Relaxed);
        }
    }

    /// Şu an yeni H.264 karesi bekleyen istemci var mı: kodlayıcı yalnızca o zaman kodlar,
    /// böylece istemcinin alamadığı kare hiç üretilmez (P-kare zinciri kopmaz).
    #[allow(dead_code)]
    pub fn avc_wanted(&self) -> bool {
        self.avc_waiting.load(Ordering::Relaxed) > 0
    }

    pub fn request_keyframe(&self) {
        self.keyframe_request.store(true, Ordering::Relaxed);
    }

    /// Bekleyen anahtar kare isteğini alır ve sıfırlar.
    #[allow(dead_code)]
    pub fn take_keyframe_request(&self) -> bool {
        self.keyframe_request.swap(false, Ordering::Relaxed)
    }

    /// Bu sunucu H.264 üretebiliyor mu (Linux yakalayıcısı başlarken bildirir).
    #[allow(dead_code)]
    pub fn set_avc_supported(&self, v: bool) {
        self.avc_supported.store(v, Ordering::Relaxed);
    }

    pub fn avc_supported(&self) -> bool {
        self.avc_supported.load(Ordering::Relaxed)
    }
}
