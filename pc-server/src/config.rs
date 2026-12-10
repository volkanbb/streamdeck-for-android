//! Tuş ayarı: ~/.config/streamdeck-android/buttons.json
//! Tablet düzenleyicisi tüm listeyi yollar; burada doğrulanır, kaydedilir, herkese yayılır.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Button {
    pub id: u32,
    pub label: String,
    #[serde(default)]
    pub color: String,
    /// keys | media | cmd | text
    #[serde(rename = "type")]
    pub kind: String,
    pub value: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Config {
    pub buttons: Vec<Button>,
}

pub const MAX_JSON: usize = 256 * 1024;

fn path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        // Windows: %APPDATA%\streamdeck-android\buttons.json
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("streamdeck-android").join("buttons.json")
}

pub fn parse(json: &str) -> Option<Config> {
    let c: Config = serde_json::from_str(json).ok()?;
    let valid = c.buttons.iter().all(|b| {
        matches!(b.kind.as_str(), "keys" | "media" | "cmd" | "text")
            && b.label.len() < 200
            && b.value.len() < 10_000
    });
    valid.then_some(c)
}

fn sample() -> Config {
    let b = |id, label: &str, color: &str, kind: &str, value: &str| Button {
        id,
        label: label.into(),
        color: color.into(),
        kind: kind.into(),
        value: value.into(),
    };
    Config {
        buttons: vec![
            b(1, "Oynat / Durdur", "#1976d2", "media", "playpause"),
            b(2, "Önceki", "#455a64", "media", "prev"),
            b(3, "Sonraki", "#455a64", "media", "next"),
            b(4, "Sesi Kıs", "#00897b", "media", "volumedown"),
            b(5, "Sesi Aç", "#00897b", "media", "volumeup"),
            b(6, "Sessiz", "#c62828", "media", "mute"),
            if cfg!(windows) {
                b(7, "Terminal", "#6a1b9a", "cmd", "start cmd")
            } else {
                b(7, "Terminal", "#6a1b9a", "cmd", "konsole")
            },
            if cfg!(windows) {
                b(8, "Ekran Görüntüsü", "#ef6c00", "keys", "super+shift+s")
            } else {
                b(8, "Ekran Görüntüsü", "#ef6c00", "keys", "print")
            },
        ],
    }
}

/// Kayıtlı ayarı döndürür; yoksa örnek tuşlarla oluşturur.
pub fn load_or_create() -> String {
    if let Ok(s) = std::fs::read_to_string(path()) {
        if parse(&s).is_some() {
            return s;
        }
        eprintln!("uyarı: buttons.json bozuk, örnek tuşlar yüklendi");
    }
    let json = serde_json::to_string_pretty(&sample()).unwrap();
    let _ = save(&json);
    json
}

pub fn save(json: &str) -> std::io::Result<()> {
    let p = path();
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Atomik yazma: yarım dosya kalmasın.
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, &p)
}
