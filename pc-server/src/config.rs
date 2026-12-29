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
    /// Yerleşik simge adı (ör. "play").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// base64 PNG/JPEG (tablet üretir).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub image: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Config {
    pub buttons: Vec<Button>,
}

pub const MAX_JSON: usize = 2 * 1024 * 1024;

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
            && b.icon.len() < 64
            && b.image.len() < 200_000
    });
    valid.then_some(c)
}

fn sample() -> Config {
    let b = |id, label: &str, color: &str, kind: &str, value: &str, icon: &str| Button {
        id,
        label: label.into(),
        color: color.into(),
        kind: kind.into(),
        value: value.into(),
        icon: icon.into(),
        image: String::new(),
    };
    Config {
        buttons: vec![
            b(1, "Oynat / Durdur", "#1976d2", "media", "playpause", "play"),
            b(2, "Önceki", "#455a64", "media", "prev", "step-backward"),
            b(3, "Sonraki", "#455a64", "media", "next", "step-forward"),
            b(4, "Sesi Kıs", "#00897b", "media", "volumedown", "volume-down"),
            b(5, "Sesi Aç", "#00897b", "media", "volumeup", "volume-up"),
            b(6, "Sessiz", "#c62828", "media", "mute", "volume-off"),
            if cfg!(windows) {
                b(7, "Terminal", "#6a1b9a", "cmd", "start cmd", "terminal")
            } else {
                b(7, "Terminal", "#6a1b9a", "cmd", "konsole", "terminal")
            },
            if cfg!(windows) {
                b(8, "Ekran Görüntüsü", "#ef6c00", "keys", "super+shift+s", "camera")
            } else {
                b(8, "Ekran Görüntüsü", "#ef6c00", "keys", "print", "camera")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_image_round_trip() {
        let old = r#"{"buttons":[{"id":1,"label":"a","color":"","type":"cmd","value":"x"}]}"#;
        let c = parse(old).unwrap();
        assert_eq!(serde_json::to_string(&c).unwrap(), old);

        let mut c = c;
        c.buttons[0].icon = "play".into();
        c.buttons[0].image = "aGVsbG8=".into();
        let back = parse(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!((back.buttons[0].icon.as_str(), back.buttons[0].image.as_str()), ("play", "aGVsbG8="));

        c.buttons[0].icon = "x".repeat(64);
        assert!(parse(&serde_json::to_string(&c).unwrap()).is_none());
        c.buttons[0].icon.clear();
        c.buttons[0].image = "x".repeat(200_000);
        assert!(parse(&serde_json::to_string(&c).unwrap()).is_none());
    }
}
