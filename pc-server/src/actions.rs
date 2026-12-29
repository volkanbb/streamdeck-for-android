//! Tuş eylemlerini çalıştırır: klavye kısayolu, medya tuşu, komut, metin.

use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use crate::config::Button;
use crate::input::{Input, parse_combo};

pub fn run(input: Option<&Input>, b: &Button) {
    println!("tuş: {} ({} = {})", b.label, b.kind, b.value);
    match b.kind.as_str() {
        "keys" | "media" => {
            let (Some(input), Some(codes)) = (input, parse_combo(&b.value)) else {
                eprintln!("uyarı: kısayol çalıştırılamadı: {}", b.value);
                return;
            };
            input.key_combo(&codes);
        }
        "cmd" => run_command(&b.value),
        "text" => {
            if let Some(input) = input {
                type_text(input, &b.value);
            }
        }
        _ => {}
    }
}

/// Mini oynatıcı tuşları: 0 önceki, 1 oynat/duraklat, 2 sonraki (medya tuşu olarak).
pub fn media(input: Option<&Input>, cmd: u8) {
    if crate::status::media(cmd) {
        return;
    }
    let name = match cmd {
        0 => "prev",
        1 => "playpause",
        2 => "next",
        _ => return,
    };
    if let (Some(input), Some(codes)) = (input, parse_combo(name)) {
        input.key_combo(&codes);
    }
}

/// Çalan oynatıcının kendi ses düzeyi (0-100).
pub fn app_volume(percent: u8) {
    crate::status::set_volume(percent);
}

/// Komutu ayrı bir süreç grubunda, sunucudan bağımsız başlatır.
fn run_command(cmd: &str) {
    let child = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    match child {
        // Zombi süreç kalmasın diye bekle (ayrı iş parçacığında).
        Ok(mut c) => {
            std::thread::spawn(move || {
                let _ = c.wait();
            });
        }
        Err(e) => eprintln!("komut başlatılamadı: {e}"),
    }
}

const KLIPPER_SERVICE: &str = "org.kde.klipper";
const KLIPPER_PATH: &str = "/klipper";
const KLIPPER_IFACE: &str = "org.kde.klipper.klipper";

fn klipper(method: &str, arg: Option<&str>) -> Option<String> {
    let mut c = Command::new("busctl");
    c.args([
        "--user",
        "--json=short",
        "call",
        KLIPPER_SERVICE,
        KLIPPER_PATH,
        KLIPPER_IFACE,
        method,
    ]);
    if let Some(a) = arg {
        c.args(["s", a]);
    }
    let out = c.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    Some(v["data"][0].as_str().unwrap_or("").to_string())
}

/// Metni yazar gibi girer: Türkçe karakterler dahil her metin için panoyu (Klipper)
/// kullanıp Ctrl+V yapar, sonra eski pano içeriğini geri koyar.
fn type_text(input: &Input, text: &str) {
    let previous = klipper("getClipboardContents", None);
    if klipper("setClipboardContents", Some(text)).is_none() {
        eprintln!("uyarı: pano (Klipper) kullanılamadı, metin yazılamadı");
        return;
    }
    sleep(Duration::from_millis(120));
    input.key_combo(&[29, 47]); // Ctrl+V
    sleep(Duration::from_millis(250));
    if let Some(p) = previous {
        klipper("setClipboardContents", Some(&p));
    }
}
