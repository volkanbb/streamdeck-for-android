//! TCP sunucusu.
//!
//! PC → tablet çerçevesi: [tür: u8][uzunluk: u32 büyük-endian][veri]
//!   1 = JPEG kare, 2 = canlı tut (veri yok), 4 = tuş ayarı (JSON)
//!
//! tablet → PC mesajları: [tür: u8][yük]
//!   3 = kare işlendi (yük yok; akış kontrolü)
//!   4 = dokunma: eylem u8 (0 bas, 1 sürükle, 2 bırak), x u16, y u16 (0..65535, büyük-endian)
//!   5 = tuşa basıldı: id u32
//!   6 = ayarı kaydet: uzunluk u32 + JSON
//!
//! Akış kontrolü: işlenmemiş (yolda olan) kare sayısı MAX_INFLIGHT'i geçerse yeni kare
//! gönderilmez. Böylece yavaş WiFi/tablet için kuyruk ve gecikme birikmez; kare hızı
//! kendiliğinden tabletin gerçek hızına uyar.

use std::io::{BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crate::actions;
use crate::config;
use crate::hub::{Event, FrameHub};
use crate::input::Input;

// PC → tablet
const MSG_FRAME: u8 = 1;
const MSG_PING: u8 = 2;
const MSG_CONFIG: u8 = 4;
// tablet → PC
const C_ACK: u8 = 3;
const C_TOUCH: u8 = 4;
const C_PRESS: u8 = 5;
const C_SET_CONFIG: u8 = 6;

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

    if let Ok(rd) = s.try_clone() {
        let gate = gate.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || read_client(rd, &gate, &ctx));
    }

    let (mut seq, mut cfg_ver) = (0u64, 0u64);
    while gate.alive.load(Ordering::Relaxed) {
        // Kapı: çok fazla işlenmemiş kare varsa bekle.
        {
            let mut n = gate.inflight.lock().unwrap();
            if *n >= MAX_INFLIGHT {
                let (g, t) = gate.cv.wait_timeout(n, Duration::from_secs(1)).unwrap();
                n = g;
                if t.timed_out() && *n >= MAX_INFLIGHT {
                    // Onay kaybolmuş olabilir; kendini toparla.
                    *n = 0;
                }
            }
            if *n >= MAX_INFLIGHT {
                continue;
            }
        }
        let ok = match ctx.hub.wait_event(seq, cfg_ver, Duration::from_secs(1)) {
            Some(Event::Frame(n, j)) => {
                seq = n;
                *gate.inflight.lock().unwrap() += 1;
                send(&mut s, MSG_FRAME, &j).is_ok()
            }
            Some(Event::Config(v, c)) => {
                cfg_ver = v;
                send(&mut s, MSG_CONFIG, c.as_bytes()).is_ok()
            }
            None => send(&mut s, MSG_PING, &[]).is_ok(),
        };
        if !ok {
            break;
        }
    }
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
