//! Tuş eylemlerini çalıştırır: klavye kısayolu, medya tuşu, komut, metin.

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use crate::config::Button;
use crate::input::{Input, parse_combo};

/// Mini oynatıcı tuşları: 0 önceki, 1 oynat/duraklat, 2 sonraki (medya tuşu olarak).
pub fn media(input: Option<&Input>, cmd: u8) {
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

/// Uygulama sesi Windows'ta desteklenmiyor.
pub fn app_volume(_percent: u8) {}

/// Komut için konsol penceresi açma.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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
                input.type_text(&b.value);
            }
        }
        _ => {}
    }
}

/// Komutu `cmd /C` ile, sunucudan bağımsız başlatır. `start https://...`, `notepad`,
/// `"C:\Program Files\...\app.exe" arg` gibi komutlar çalışır.
fn run_command(cmd: &str) {
    let child = Command::new("cmd")
        .arg("/C")
        .raw_arg(cmd) // tırnakları olduğu gibi bırak
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    match child {
        Ok(mut c) => {
            std::thread::spawn(move || {
                let _ = c.wait();
            });
        }
        Err(e) => eprintln!("komut başlatılamadı: {e}"),
    }
}
