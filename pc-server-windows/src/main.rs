//! Tablet Ekran + Stream Deck — Windows PC sunucusu.
//!
//! Linux sunucusuyla aynı protokolü konuşur (`../pc-server`); ağ, tuş ayarı ve ortak durum
//! kodu oradan paylaşılır. Yalnızca ekran yakalama, giriş ve eylemler Windows'a özgüdür.

#[path = "../../pc-server/src/config.rs"]
mod config;
#[path = "../../pc-server/src/hub.rs"]
mod hub;
#[path = "../../pc-server/src/server.rs"]
mod server;

mod actions;
mod capture;
mod input;
mod monitor;
mod scale;

use std::sync::Arc;

use anyhow::{Context, bail};

struct Args {
    port: u16,
    width: u32,
    height: u32,
    quality: u8,
    fps: u32,
    monitor: monitor::Selector,
    list: bool,
    no_console: bool,
}

const HELP: &str = "kullanım: pc-server-windows [seçenekler]
  --monitor N        yakalanacak monitör (0 = birincil; sıra için --list-monitors) [0]
  --monitor virtual  sanal ekran sürücüsünün monitörü (gerçek ikinci ekran, bkz. README)
  --monitor name:XYZ ekran bağdaştırıcısının adında XYZ geçen monitör
  --size GENxYÜK     tablete gidecek en büyük görüntü boyutu, oran korunur [1024x480]
  --quality K        JPEG kalitesi 1-100 [60]
  --fps N            en çok saniyedeki kare [30]
  --port P           TCP portu [5555]
  --list-monitors    monitörleri listele ve çık
  --no-console       konsol penceresini gizle (otomatik başlatma için)";

fn parse_args() -> anyhow::Result<Args> {
    let mut a = Args {
        port: 5555,
        width: 1024,
        height: 480,
        quality: 60,
        fps: 30,
        monitor: monitor::Selector::Index(0),
        list: false,
        no_console: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut val = || it.next().context("değer eksik");
        match k.as_str() {
            "--port" => a.port = val()?.parse()?,
            "--quality" => a.quality = val()?.parse::<u8>()?.clamp(1, 100),
            "--fps" => a.fps = val()?.parse::<u32>()?.clamp(1, 120),
            "--monitor" => {
                let v = val()?;
                a.monitor = monitor::Selector::parse(&v)
                    .context("--monitor: numara, `virtual` veya `name:METİN` olmalı")?;
            }
            "--size" => {
                let v = val()?;
                let (w, h) = v.split_once('x').context("--size GENxYÜK olmalı")?;
                a.width = w.parse()?;
                a.height = h.parse()?;
            }
            "--list-monitors" => a.list = true,
            "--no-console" => a.no_console = true,
            "-h" | "--help" => {
                println!("{HELP}");
                std::process::exit(0);
            }
            other => bail!("bilinmeyen seçenek: {other}\n{HELP}"),
        }
    }
    Ok(a)
}

fn main() -> anyhow::Result<()> {
    let args = parse_args()?;

    // Piksel koordinatları gerçek (ölçeklenmemiş) olsun: yakalama ve dokunma doğru eşlensin.
    unsafe {
        use windows::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
        };
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    if args.list {
        for (i, r) in monitor::list().iter().enumerate() {
            println!("{i}: {}x{} konum ({}, {})", r.w, r.h, r.x, r.y);
        }
        for (dev, desc) in monitor::adapters() {
            println!("bağdaştırıcı: {dev} = {desc}");
        }
        return Ok(());
    }
    if let monitor::Selector::Adapter(_) = &args.monitor {
        if monitor::rect(&args.monitor).is_none() {
            bail!(
                "sanal ekran sürücüsü bulunamadı. Önce scripts\\windows\\setup-virtual-display.ps1 \
                 dosyasını yönetici olarak çalıştır (README: Windows bölümü); \
                 bağdaştırıcılar için --list-monitors"
            );
        }
        // Linux'taki gibi monitör tablet boyutunda olsun: yoksa görüntü küçültülerek yansır.
        if monitor::set_mode(&args.monitor, args.width, args.height) {
            println!("sanal monitör {}x{} yapıldı", args.width, args.height);
            std::thread::sleep(std::time::Duration::from_millis(1500)); // mod değişimi otursun
        }
    } else if monitor::rect(&args.monitor).is_none() {
        bail!("monitör bulunamadı");
    }

    let hub = Arc::new(hub::FrameHub::default());
    hub.publish_config(config::load_or_create());
    let input = Arc::new(input::Input::new(args.monitor.clone()));

    let net_hub = hub.clone();
    let port = args.port;
    std::thread::spawn(move || {
        if let Err(e) = server::run(port, net_hub, Some(input)) {
            eprintln!("sunucu hatası: {e}");
            std::process::exit(1);
        }
    });

    if args.no_console {
        unsafe {
            let _ = windows::Win32::System::Console::FreeConsole();
        }
    }

    capture::run(
        capture::Config {
            monitor: args.monitor,
            width: args.width,
            height: args.height,
            quality: args.quality,
            fps: args.fps,
        },
        hub,
    );
    Ok(())
}
