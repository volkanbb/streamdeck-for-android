//! Windows girişi: SendInput ile fare (dokunma), klavye kısayolu ve metin yazma.
//!
//! Not: Yönetici olarak çalışan pencerelere giriş göndermek için sunucunun da yönetici
//! olarak çalışması gerekir (Windows UIPI kuralı).

use std::mem::size_of;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::Duration;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC,
    MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_HWHEEL, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT,
    MapVirtualKeyW, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};

use crate::monitor::{self, Rect, Selector};

pub struct Input {
    monitor: Selector,
    area: Mutex<Option<Rect>>,
}

fn send(inputs: &[INPUT]) -> bool {
    let n = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    n as usize == inputs.len()
}

fn mouse_input(flags: MOUSE_EVENT_FLAGS, x: i32, y: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn key_input(vk: u16, up: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if is_extended(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// UTF-16 kod birimini "unicode tuşu" olarak yazar (klavye düzeninden bağımsız).
fn unicode_input(unit: u16, up: bool) -> INPUT {
    let mut flags = KEYEVENTF_UNICODE;
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// "Genişletilmiş" tuşlar: bunlarda KEYEVENTF_EXTENDEDKEY gerekir (yön tuşları, Win, ...).
fn is_extended(vk: u16) -> bool {
    matches!(
        vk,
        0x21..=0x28 // PgUp PgDn End Home ← ↑ → ↓
            | 0x2C    // PrintScreen
            | 0x2D | 0x2E // Insert Delete
            | 0x5B | 0x5C // Win
            | 0xA3 | 0xA5 // sağ Ctrl, sağ Alt (AltGr)
            | 0xAD..=0xB3 // ses ve medya tuşları
    )
}

impl Input {
    pub fn new(monitor: Selector) -> Self {
        Input {
            area: Mutex::new(monitor::rect(&monitor)),
            monitor,
        }
    }

    /// Yakalanan monitörün güncel konumunu okur (çözünürlük/yerleşim değişmiş olabilir).
    pub fn refresh_area(&self) {
        let r = monitor::rect(&self.monitor);
        match r {
            Some(r) => println!("dokunma alanı: monitör {:?}", r),
            None => eprintln!("uyarı: monitör bulunamadı, dokunma çalışmaz"),
        }
        *self.area.lock().unwrap() = r;
    }

    /// `x`,`y`: 0..=65535, yakalanan monitörün sol-üstünden başlayan oransal konum.
    /// action: 0 = bas, 1 = sürükle, 2 = bırak.
    pub fn touch(&self, action: u8, x: u16, y: u16) {
        let Some(r) = *self.area.lock().unwrap() else {
            return;
        };
        let px = r.x as f64 + (x as f64 / 65535.0) * (r.w - 1).max(0) as f64;
        let py = r.y as f64 + (y as f64 / 65535.0) * (r.h - 1).max(0) as f64;
        let (vx, vy, vw, vh) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        };
        // Sanal masaüstü üzerinde 0..65535 mutlak koordinat.
        let ax = (((px - vx as f64) / (vw - 1).max(1) as f64) * 65535.0).round() as i32;
        let ay = (((py - vy as f64) / (vh - 1).max(1) as f64) * 65535.0).round() as i32;
        let (ax, ay) = (ax.clamp(0, 65535), ay.clamp(0, 65535));

        let mv = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
        match action {
            0 => {
                // Önce imleci götür, sonra bas: tıklama doğru yere düşsün.
                send(&[mouse_input(mv, ax, ay)]);
                sleep(Duration::from_millis(8));
                send(&[mouse_input(MOUSEEVENTF_LEFTDOWN, 0, 0)]);
            }
            2 => {
                send(&[mouse_input(mv, ax, ay)]);
                send(&[mouse_input(MOUSEEVENTF_LEFTUP, 0, 0)]);
            }
            _ => {
                send(&[mouse_input(mv, ax, ay)]);
            }
        }
    }

    /// Tekerlek kaydırması (imlecin altındaki pencere). 120 = bir tık (WHEEL_DELTA);
    /// `dy` > 0 yukarı, `dx` > 0 sağa. Windows'ta da aynı işaretler geçerlidir.
    pub fn scroll(&self, dx: i32, dy: i32) {
        let wheel = |flags: MOUSE_EVENT_FLAGS, amount: i32| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: amount as _, // işaretli değer, DWORD olarak taşınır
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        if dy != 0 {
            send(&[wheel(MOUSEEVENTF_WHEEL, dy)]);
        }
        if dx != 0 {
            send(&[wheel(MOUSEEVENTF_HWHEEL, dx)]);
        }
    }

    /// Bağlantı koparsa takılı kalan fare tuşunu bırak.
    pub fn release_pointer(&self) {
        send(&[mouse_input(MOUSEEVENTF_LEFTUP, 0, 0)]);
    }

    /// Tuşlara sırayla bas, ters sırayla bırak (ör. Ctrl, Shift, M). Kodlar sanal tuş (VK) kodudur.
    pub fn key_combo(&self, codes: &[u16]) {
        let mut failed = false;
        for &c in codes {
            failed |= !send(&[key_input(c, false)]);
            sleep(Duration::from_millis(8));
        }
        sleep(Duration::from_millis(20));
        for &c in codes.iter().rev() {
            failed |= !send(&[key_input(c, true)]);
            sleep(Duration::from_millis(8));
        }
        if failed {
            eprintln!("uyarı: klavye olayı gönderilemedi (yönetici pencere mi?)");
        }
    }

    /// Metni yazar gibi girer (pano kullanmaz; Türkçe karakterler dahil her karakter çalışır).
    pub fn type_text(&self, text: &str) {
        const VK_RETURN: u16 = 0x0D;
        const VK_TAB: u16 = 0x09;
        let mut failed = false;
        for ch in text.chars() {
            match ch {
                '\r' => continue,
                '\n' => {
                    failed |= !send(&[key_input(VK_RETURN, false), key_input(VK_RETURN, true)]);
                }
                '\t' => {
                    failed |= !send(&[key_input(VK_TAB, false), key_input(VK_TAB, true)]);
                }
                _ => {
                    let mut buf = [0u16; 2];
                    for &u in ch.encode_utf16(&mut buf).iter() {
                        failed |= !send(&[unicode_input(u, false), unicode_input(u, true)]);
                    }
                }
            }
            sleep(Duration::from_millis(3));
        }
        if failed {
            eprintln!("uyarı: metin bazı karakterler için gönderilemedi");
        }
    }
}

/// "ctrl+shift+m" gibi bir metni sanal tuş (VK) kodlarına çevirir.
pub fn parse_combo(s: &str) -> Option<Vec<u16>> {
    let codes: Option<Vec<u16>> = s
        .split('+')
        .map(|p| key_code(p.trim().to_lowercase().as_str()))
        .collect();
    codes.filter(|c| !c.is_empty())
}

fn key_code(name: &str) -> Option<u16> {
    if name.chars().count() == 1 {
        let c = name.chars().next()?;
        if c.is_ascii_lowercase() {
            return Some(c.to_ascii_uppercase() as u16); // VK_A..VK_Z = 'A'..'Z'
        }
        if c.is_ascii_digit() {
            return Some(c as u16); // VK_0..VK_9 = '0'..'9'
        }
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        return (1..=24).contains(&n).then_some(0x6F + n); // VK_F1 = 0x70
    }
    Some(match name {
        "esc" | "escape" => 0x1B,
        "minus" | "-" => 0xBD,
        "equal" | "=" => 0xBB,
        "backspace" => 0x08,
        "tab" => 0x09,
        "enter" | "return" => 0x0D,
        "ctrl" | "control" => 0x11,
        "shift" => 0x10,
        "alt" => 0x12,
        "altgr" => 0xA5,
        "space" => 0x20,
        "capslock" => 0x14,
        "super" | "meta" | "win" => 0x5B,
        "print" | "printscreen" => 0x2C,
        "home" => 0x24,
        "up" => 0x26,
        "pageup" => 0x21,
        "left" => 0x25,
        "right" => 0x27,
        "end" => 0x23,
        "down" => 0x28,
        "pagedown" => 0x22,
        "insert" => 0x2D,
        "delete" | "del" => 0x2E,
        "pause" => 0x13,
        "comma" | "," => 0xBC,
        "period" | "." => 0xBE,
        "slash" | "/" => 0xBF,
        "semicolon" | ";" => 0xBA,
        "apostrophe" | "'" => 0xDE,
        "grave" | "`" => 0xC0,
        "leftbracket" | "[" => 0xDB,
        "rightbracket" | "]" => 0xDD,
        "backslash" | "\\" => 0xDC,
        "mute" => 0xAD,
        "volumedown" => 0xAE,
        "volumeup" => 0xAF,
        "next" | "nextsong" => 0xB0,
        "prev" | "previous" => 0xB1,
        "stop" => 0xB2,
        "playpause" | "play" => 0xB3,
        // Windows'ta parlaklık için sanal tuş yoktur.
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kisayol_cozumleme() {
        assert_eq!(parse_combo("ctrl+shift+m"), Some(vec![0x11, 0x10, 0x4D]));
        assert_eq!(parse_combo("Alt+Tab"), Some(vec![0x12, 0x09]));
        assert_eq!(parse_combo("f5"), Some(vec![0x74]));
        assert_eq!(parse_combo("super+d"), Some(vec![0x5B, 0x44]));
        assert_eq!(parse_combo("playpause"), Some(vec![0xB3]));
        assert_eq!(parse_combo("volumeup"), Some(vec![0xAF]));
        assert_eq!(parse_combo("5"), Some(vec![0x35]));
    }

    #[test]
    fn gecersiz_kisayol() {
        assert_eq!(parse_combo("brightnessup"), None); // Windows'ta VK yok
        assert_eq!(parse_combo("ctrl+bilinmeyen"), None);
        assert_eq!(parse_combo("f25"), None);
    }
}
