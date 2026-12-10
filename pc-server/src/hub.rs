//! Yakalama/ağ iş parçacıkları arasındaki ortak durum: en son kare ve tuş ayarı.
//! Yavaş bir istemci kare biriktirmez: her zaman yalnızca en yenisi gönderilir.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Inner {
    seq: u64,
    jpeg: Option<Arc<Vec<u8>>>,
    cfg_ver: u64,
    cfg: Option<Arc<String>>,
}

pub enum Event {
    Frame(u64, Arc<Vec<u8>>),
    Config(u64, Arc<String>),
}

#[derive(Default)]
pub struct FrameHub {
    inner: Mutex<Inner>,
    cv: Condvar,
    clients: AtomicUsize,
}

impl FrameHub {
    pub fn publish(&self, jpeg: Vec<u8>) {
        let mut g = self.inner.lock().unwrap();
        g.seq += 1;
        g.jpeg = Some(Arc::new(jpeg));
        self.cv.notify_all();
    }

    /// Yeni tuş ayarını (JSON) tüm istemcilere duyurur.
    pub fn publish_config(&self, json: String) {
        let mut g = self.inner.lock().unwrap();
        g.cfg_ver += 1;
        g.cfg = Some(Arc::new(json));
        self.cv.notify_all();
    }

    pub fn config(&self) -> Option<Arc<String>> {
        self.inner.lock().unwrap().cfg.clone()
    }

    /// Ayar değişikliği varsa önce onu, yoksa `last_seq`'ten yeni kareyi bekler.
    pub fn wait_event(&self, last_seq: u64, last_cfg: u64, timeout: Duration) -> Option<Event> {
        let g = self.inner.lock().unwrap();
        let (g, _) = self
            .cv
            .wait_timeout_while(g, timeout, |i| i.seq == last_seq && i.cfg_ver == last_cfg)
            .unwrap();
        if g.cfg_ver != last_cfg {
            return g.cfg.clone().map(|c| Event::Config(g.cfg_ver, c));
        }
        if g.seq != last_seq {
            return g.jpeg.clone().map(|j| Event::Frame(g.seq, j));
        }
        None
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
}
