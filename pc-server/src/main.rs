mod actions;
mod capture;
mod config;
mod hub;
mod input;
mod server;
mod status;

use std::sync::Arc;

use anyhow::{Context, bail};

struct Args {
    port: u16,
    width: u32,
    height: u32,
    quality: i32,
}

fn parse_args() -> anyhow::Result<Args> {
    let mut a = Args {
        port: 5555,
        width: 1024,
        height: 480,
        quality: 60,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut val = || it.next().context("değer eksik");
        match k.as_str() {
            "--port" => a.port = val()?.parse()?,
            "--quality" => a.quality = val()?.parse()?,
            "--size" => {
                let v = val()?;
                let (w, h) = v.split_once('x').context("--size GENxYÜK olmalı")?;
                a.width = w.parse()?;
                a.height = h.parse()?;
            }
            "-h" | "--help" => {
                println!("kullanım: pc-server [--size 1024x480] [--quality 60] [--port 5555]");
                std::process::exit(0);
            }
            other => bail!("bilinmeyen seçenek: {other}"),
        }
    }
    Ok(a)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = parse_args()?;
    let hub = Arc::new(hub::FrameHub::default());
    hub.publish_config(config::load_or_create());
    status::spawn(hub.clone());

    // Sanal giriş cihazları (dokunma, klavye). /dev/uinput yazılamıyorsa yalnızca ekran çalışır.
    let input = match input::Input::new() {
        Ok(i) => Some(Arc::new(i)),
        Err(e) => {
            eprintln!("uyarı: sanal giriş cihazı yok, dokunma ve tuşlar çalışmaz: {e:#}");
            None
        }
    };

    let (stream, fd) = capture::open_portal().await?;
    println!(
        "sanal monitör hazır: {}x{} (node {})",
        args.width,
        args.height,
        stream.pipe_wire_node_id()
    );

    let net_hub = hub.clone();
    let port = args.port;
    std::thread::spawn(move || {
        if let Err(e) = server::run(port, net_hub, input) {
            eprintln!("sunucu hatası: {e}");
            std::process::exit(1);
        }
    });

    let cfg = capture::Config {
        width: args.width,
        height: args.height,
        quality: args.quality,
    };
    let node = stream.pipe_wire_node_id();
    tokio::task::spawn_blocking(move || capture::run(node, fd, cfg, hub)).await??;
    Ok(())
}
