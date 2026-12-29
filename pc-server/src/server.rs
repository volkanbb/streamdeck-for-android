//! TCP sunucusu.
//!
//! PC → tablet çerçevesi: [tür: u8][uzunluk: u32 büyük-endian][veri]
//!   1 = JPEG kare, 2 = canlı tut (veri yok), 4 = tuş ayarı (JSON)
//!   5 = H.264 kare: [bayrak u8 (bit0 = anahtar kare)][Annex B erişim birimi]
//!   6 = PC durumu (JSON, ~saniyede bir; işlemci, bellek, çalan medya;
//!       `media.art` = kapak kimliği | null, `media.vol` = uygulama sesi 0-100 | null)
//!   7 = albüm kapağı: [id u32][PNG/JPEG baytları] (kapak yoksa id = 0, bayt yok)
//!
//! tablet → PC mesajları: [tür: u8][yük]
//!   3 = kare işlendi (yük yok; akış kontrolü)
//!   4 = dokunma: eylem u8 (0 bas, 1 sürükle, 2 bırak), x u16, y u16 (0..65535, büyük-endian)
//!   5 = tuşa basıldı: id u32
//!   6 = ayarı kaydet: uzunluk u32 + JSON
//!   7 = kaydırma: dx i16, dy i16 (120 = bir tekerlek tıkı)
//!   8 = merhaba: yetenek u8 (bit0 = H.264 çözebilir); tekrar gönderilebilir
//!   9 = görüntü: u8 (0 = kare gönderme, 1 = gönder)
//!  10 = medya: u8 (0 önceki, 1 oynat/duraklat, 2 sonraki)
//!  11 = günlük: uzunluk u16 + UTF-8 metin (tablet ölçümleri; sunucu günlüğüne yazılır)
//!  12 = çalan uygulamanın sesi: yüzde u8 (0-100; yalnızca Linux)
//!
//! Akış kontrolü: işlenmemiş (yolda olan) kare sayısı MAX_INFLIGHT'i geçerse yeni kare
//! gönderilmez. Böylece yavaş WiFi/tablet için kuyruk ve gecikme birikmez; kare hızı
//! kendiliğinden tabletin gerçek hızına uyar. H.264'te kare atlanamaz (P-kareler öncekine
//! dayanır): kodlayıcı yalnızca istemci beklerken kodlar; yine de atlanırsa anahtar kare istenir.

use std::io::{BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::actions;
use crate::config;
use crate::hub::{Event, FrameHub, Seen, Want};
use crate::input::Input;

// PC → tablet
const MSG_FRAME: u8 = 1;
const MSG_PING: u8 = 2;
const MSG_CONFIG: u8 = 4;
const MSG_AVC: u8 = 5;
const MSG_STATUS: u8 = 6;
const MSG_ART: u8 = 7;
// tablet → PC
const C_ACK: u8 = 3;
const C_TOUCH: u8 = 4;
const C_PRESS: u8 = 5;
const C_SET_CONFIG: u8 = 6;
/// Kaydırma: `dx i16, dy i16` (büyük-endian), 120 = bir tekerlek tıkı.
/// dy > 0 yukarı, dx > 0 sağa kaydırır.
const C_SCROLL: u8 = 7;
const C_HELLO: u8 = 8;
const C_VIDEO: u8 = 9;
const C_MEDIA: u8 = 10;
const C_LOG: u8 = 11;
const C_APPVOL: u8 = 12;

/// Aynı anda yoldaki en fazla kare: tabletin paralel çözücü sayısı (3) + sırada bekleyen 1.
const MAX_INFLIGHT: usize = 4;

fn send(s: &mut TcpStream, kind: u8, data: &[u8]) -> std::io::Result<()> {
    let mut head = [0u8; 5];
    head[0] = kind;
    head[1..].copy_from_slice(&(data.len() as u32).to_be_bytes());
    s.write_all(&head)?;
    s.write_all(data)
}

#[derive(Default)]
struct Gate {
    inflight: Mutex<usize>,
    cv: Condvar,
    alive: AtomicBool,
    /// Tablet H.264 çözebildiğini bildirdi (ve sunucu destekliyor).
    avc: AtomicBool,
    /// Tablet görüntü istiyor (Stream Deck modunda kapatır).
    video: AtomicBool,
    /// Bir sonraki H.264 karesi anahtar kare olmalı (öncesi atlanır).
    need_key: AtomicBool,
}

impl Gate {
    fn ack(&self) {
        let mut n = self.inflight.lock().unwrap();
        *n = n.saturating_sub(1);
        self.cv.notify_all();
    }
}

struct Ctx {
    hub: Arc<FrameHub>,
    input: Option<Arc<Input>>,
}

fn read_u32(r: &mut impl Read) -> std::io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_be_bytes(b))
}

/// Tabletten gelen mesajları okur ve işler. Bağlantı kapanınca döner.
fn read_client(rd: TcpStream, gate: &Gate, ctx: &Ctx) {
    let mut r = BufReader::new(rd);
    let mut pointer_down = false;
    loop {
        let mut kind = [0u8; 1];
        if r.read_exact(&mut kind).is_err() {
            break;
        }
        let ok: std::io::Result<()> = (|| {
            match kind[0] {
                C_ACK => gate.ack(),
                C_TOUCH => {
                    let mut b = [0u8; 5];
                    r.read_exact(&mut b)?;
                    let (action, x, y) = (
                        b[0],
                        u16::from_be_bytes([b[1], b[2]]),
                        u16::from_be_bytes([b[3], b[4]]),
                    );
                    if let Some(i) = &ctx.input {
                        i.touch(action, x, y);
                        pointer_down = action != 2;
                    }
                }
                C_SCROLL => {
                    let mut b = [0u8; 4];
                    r.read_exact(&mut b)?;
                    if let Some(i) = &ctx.input {
                        i.scroll(
                            i16::from_be_bytes([b[0], b[1]]) as i32,
                            i16::from_be_bytes([b[2], b[3]]) as i32,
                        );
                    }
                }
                C_HELLO => {
                    let mut b = [0u8; 1];
                    r.read_exact(&mut b)?;
                    let avc = b[0] & 1 != 0 && ctx.hub.avc_supported();
                    println!("tablet yetenekleri: {:#04x} -> {}", b[0], if avc { "H.264" } else { "JPEG" });
                    if avc {
                        gate.need_key.store(true, Ordering::Relaxed);
                        ctx.hub.request_keyframe();
                    }
                    gate.avc.store(avc, Ordering::Relaxed);
                }
                C_VIDEO => {
                    let mut b = [0u8; 1];
                    r.read_exact(&mut b)?;
                    let on = b[0] != 0;
                    if on && !gate.video.load(Ordering::Relaxed) {
                        // Kapalıyken kareler atlandı: H.264 zinciri yeniden başlasın.
                        gate.need_key.store(true, Ordering::Relaxed);
                        ctx.hub.request_keyframe();
                    }
                    gate.video.store(on, Ordering::Relaxed);
                }
                C_MEDIA => {
                    let mut b = [0u8; 1];
                    r.read_exact(&mut b)?;
                    let input = ctx.input.clone();
                    let cmd = b[0];
                    std::thread::spawn(move || actions::media(input.as_deref(), cmd));
                }
                C_APPVOL => {
                    let mut b = [0u8; 1];
                    r.read_exact(&mut b)?;
                    let percent = b[0].min(100);
                    std::thread::spawn(move || actions::app_volume(percent));
                }
                C_LOG => {
                    let mut b = [0u8; 2];
                    r.read_exact(&mut b)?;
                    let mut buf = vec![0u8; u16::from_be_bytes(b) as usize];
                    r.read_exact(&mut buf)?;
                    println!("tablet: {}", String::from_utf8_lossy(&buf));
                }
                C_PRESS => {
                    let id = read_u32(&mut r)?;
                    press(ctx, id);
                }
                C_SET_CONFIG => {
                    let len = read_u32(&mut r)? as usize;
                    if len > config::MAX_JSON {
                        return Err(std::io::ErrorKind::InvalidData.into());
                    }
                    let mut buf = vec![0u8; len];
                    r.read_exact(&mut buf)?;
                    set_config(ctx, &buf);
                }
                _ => return Err(std::io::ErrorKind::InvalidData.into()),
            }
            Ok(())
        })();
        if ok.is_err() {
            break;
        }
    }
    if pointer_down {
        if let Some(i) = &ctx.input {
            i.release_pointer();
        }
    }
    gate.alive.store(false, Ordering::Relaxed);
    gate.cv.notify_all();
}

fn press(ctx: &Ctx, id: u32) {
    let Some(json) = ctx.hub.config() else { return };
    let Some(cfg) = config::parse(&json) else { return };
    let Some(button) = cfg.buttons.into_iter().find(|b| b.id == id) else {
        return;
    };
    let input = ctx.input.clone();
    // Yavaş eylemler (ör. metin yapıştırma) mesaj okumayı engellemesin.
    std::thread::spawn(move || actions::run(input.as_deref(), &button));
}

fn set_config(ctx: &Ctx, raw: &[u8]) {
    let Ok(json) = std::str::from_utf8(raw) else { return };
    let Some(cfg) = config::parse(json) else {
        eprintln!("uyarı: geçersiz tuş ayarı reddedildi");
        return;
    };
    // Normalleştirilmiş halini kaydet ve yay.
    let Ok(pretty) = serde_json::to_string_pretty(&cfg) else { return };
    if let Err(e) = config::save(&pretty) {
        eprintln!("uyarı: ayar kaydedilemedi: {e}");
    }
    println!("tuş ayarı güncellendi: {} tuş", cfg.buttons.len());
    ctx.hub.publish_config(pretty);
}

fn serve_client(mut s: TcpStream, ctx: Arc<Ctx>) {
    let peer = s.peer_addr().map(|a| a.to_string()).unwrap_or_default();
    println!("istemci bağlandı: {peer}");
    let _ = s.set_nodelay(true);
    // Takılan istemci sunucuyu kilitlemesin.
    let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
    if let Some(i) = &ctx.input {
        i.refresh_area();
    }

    let gate = Arc::new(Gate::default());
    gate.alive.store(true, Ordering::Relaxed);
    gate.video.store(true, Ordering::Relaxed);

    if let Ok(rd) = s.try_clone() {
        let gate = gate.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || read_client(rd, &gate, &ctx));
    }

    let mut seen = Seen::default();
    let mut mode = Want::None;
    let mut last_avc = 0u64; // gönderilen son H.264 karesinin sırası
    let mut last_send = Instant::now();
    let mut gate_closed_since: Option<Instant> = None;
    while gate.alive.load(Ordering::Relaxed) {
        // Kapı: çok fazla işlenmemiş kare varsa yeni kare isteme (ayar/durum yine gider).
        let open = {
            let mut n = gate.inflight.lock().unwrap();
            if *n < MAX_INFLIGHT {
                gate_closed_since = None;
                true
            } else {
                let since = *gate_closed_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_secs(1) {
                    // Onay kaybolmuş olabilir; kendini toparla.
                    *n = 0;
                    gate_closed_since = None;
                }
                false
            }
        };
        let video = gate.video.load(Ordering::Relaxed);
        let avc = gate.avc.load(Ordering::Relaxed);
        let new_mode = match (video, avc) {
            (false, _) => Want::None,
            (true, false) => Want::Jpeg,
            (true, true) => Want::Avc,
        };
        ctx.hub.mode_changed(mode, new_mode);
        mode = new_mode;
        let want = if open { mode } else { Want::None };

        // Kapı kapalıyken onay gelince hemen fark etmek için kısa aralıkla yokla.
        let timeout = Duration::from_millis(if open { 250 } else { 10 });
        if want == Want::Avc {
            ctx.hub.avc_waiting_add(1);
        }
        let ev = ctx.hub.wait_event(&seen, want, timeout);
        if want == Want::Avc {
            ctx.hub.avc_waiting_add(-1);
        }
        let res = match ev {
            Some(Event::Frame(n, j)) => {
                seen.seq = n;
                *gate.inflight.lock().unwrap() += 1;
                Some(send(&mut s, MSG_FRAME, &j))
            }
            Some(Event::Avc(n, a, key)) => {
                seen.avc_seq = n;
                // Atlanan kare varsa (ya da yeni başladıysak) zincir kopuk: anahtar kare bekle.
                if !key && (n != last_avc + 1 || gate.need_key.load(Ordering::Relaxed)) {
                    gate.need_key.store(true, Ordering::Relaxed);
                    ctx.hub.request_keyframe();
                    None
                } else {
                    gate.need_key.store(false, Ordering::Relaxed);
                    last_avc = n;
                    *gate.inflight.lock().unwrap() += 1;
                    let mut buf = Vec::with_capacity(a.len() + 1);
                    buf.push(key as u8);
                    buf.extend_from_slice(&a);
                    Some(send(&mut s, MSG_AVC, &buf))
                }
            }
            Some(Event::Config(v, c)) => {
                seen.cfg_ver = v;
                Some(send(&mut s, MSG_CONFIG, c.as_bytes()))
            }
            Some(Event::Status(v, j)) => {
                seen.status_ver = v;
                Some(send(&mut s, MSG_STATUS, j.as_bytes()))
            }
            Some(Event::Art(v, a)) => {
                seen.art_ver = v;
                Some(send(&mut s, MSG_ART, &a))
            }
            None if last_send.elapsed() >= Duration::from_secs(1) => {
                Some(send(&mut s, MSG_PING, &[]))
            }
            None => None,
        };
        match res {
            Some(Ok(())) => last_send = Instant::now(),
            Some(Err(_)) => break,
            None => {}
        }
    }
    ctx.hub.mode_changed(mode, Want::None);
    // Okuma iş parçacığını da sonlandır.
    let _ = s.shutdown(Shutdown::Both);
    println!("istemci ayrıldı: {peer}");
}

pub fn run(port: u16, hub: Arc<FrameHub>, input: Option<Arc<Input>>) -> std::io::Result<()> {
    let listener = TcpListener::bind(("0.0.0.0", port))?;
    println!("dinleniyor: 0.0.0.0:{port}");
    let ctx = Arc::new(Ctx { hub, input });
    for conn in listener.incoming() {
        let Ok(stream) = conn else { continue };
        let ctx = ctx.clone();
        ctx.hub.client_connected();
        std::thread::spawn(move || {
            serve_client(stream, ctx.clone());
            ctx.hub.client_gone();
        });
    }
    Ok(())
}
