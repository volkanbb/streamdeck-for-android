//! uinput ile sanal giriş cihazları: mutlak konumlu imleç (dokunma) ve klavye.
//!
//! İmleç cihazı BTN_LEFT + ABS_X/ABS_Y taşır; KWin bunu "mutlak işaretçi" olarak görür ve
//! koordinatları TÜM ekranların birleşimine (bounding box) eşler. Biz de tablet
//! dokunuşunu o birleşim içindeki sanal monitörün konumuna çeviririz.

use std::process::Command;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context, Result};
use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, EventType, InputEvent, KeyCode, RelativeAxisCode,
    UinputAbsSetup,
};

const ABS_MAX: i32 = 65535;

/// Mantıksal piksel cinsinden dikdörtgen.
#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[derive(Clone, Copy, Debug)]
struct Area {
    virt: Rect,
    all: Rect,
}

pub struct Input {
    pointer: Mutex<VirtualDevice>,
    /// Tekerlek cihazı ve [dikey, yatay] için artakalan (120'lik tık) sayaçları.
    wheel: Mutex<(VirtualDevice, [i32; 2])>,
    kbd: Mutex<VirtualDevice>,
    area: Mutex<Option<Area>>,
}

fn ev(kind: EventType, code: u16, value: i32) -> InputEvent {
    InputEvent::new(kind.0, code, value)
}

impl Input {
    pub fn new() -> Result<Self> {
        let mut btns = AttributeSet::<KeyCode>::new();
        btns.insert(KeyCode::BTN_LEFT);
        let pointer = VirtualDevice::builder()
            .context("/dev/uinput açılamadı")?
            .name("Tablet Ekran Dokunma")
            .with_keys(&btns)?
            .with_absolute_axis(&UinputAbsSetup::new(
                AbsoluteAxisCode::ABS_X,
                AbsInfo::new(0, 0, ABS_MAX, 0, 0, 0),
            ))?
            .with_absolute_axis(&UinputAbsSetup::new(
                AbsoluteAxisCode::ABS_Y,
                AbsInfo::new(0, 0, ABS_MAX, 0, 0, 0),
            ))?
            .build()?;

        // Tekerlek için ayrı fare cihazı: mutlak konumlu imleç cihazına tekerlek eklemek
        // libinput'un onu yanlış sınıflandırmasına yol açabilir.
        let mut rel = AttributeSet::<RelativeAxisCode>::new();
        for a in [
            RelativeAxisCode::REL_X,
            RelativeAxisCode::REL_Y,
            RelativeAxisCode::REL_WHEEL,
            RelativeAxisCode::REL_HWHEEL,
            RelativeAxisCode::REL_WHEEL_HI_RES,
            RelativeAxisCode::REL_HWHEEL_HI_RES,
        ] {
            rel.insert(a);
        }
        let mut mbtns = AttributeSet::<KeyCode>::new();
        mbtns.insert(KeyCode::BTN_LEFT);
        let wheel = VirtualDevice::builder()?
            .name("Tablet Ekran Tekerlek")
            .with_keys(&mbtns)?
            .with_relative_axes(&rel)?
            .build()?;

        let mut keys = AttributeSet::<KeyCode>::new();
        for c in 1u16..249 {
            keys.insert(KeyCode::new(c));
        }
        let kbd = VirtualDevice::builder()?
            .name("Tablet Ekran Klavye")
            .with_keys(&keys)?
            .build()?;

        Ok(Self {
            pointer: Mutex::new(pointer),
            wheel: Mutex::new((wheel, [0; 2])),
            kbd: Mutex::new(kbd),
            area: Mutex::new(None),
        })
    }

    /// Sanal monitörün ve tüm ekranların güncel konumunu `kscreen-doctor` ile okur.
    /// Monitör konumu her açılışta değişebildiğinden bağlantı anında çağrılır.
    pub fn refresh_area(&self) {
        let area = compute_area();
        match &area {
            Some(a) => println!(
                "dokunma alanı: sanal monitör {:?}, tüm ekranlar {:?}",
                a.virt, a.all
            ),
            None => eprintln!("uyarı: sanal monitör bulunamadı, dokunma çalışmaz"),
        }
        *self.area.lock().unwrap() = area;
    }

    /// `x`,`y`: 0..=65535, sanal monitörün sol-üstünden başlayan oransal konum.
    /// action: 0 = bas, 1 = sürükle, 2 = bırak.
    pub fn touch(&self, action: u8, x: u16, y: u16) {
        let Some(a) = *self.area.lock().unwrap() else {
            return;
        };
        let gx = a.virt.x + (x as f64 / 65535.0) * a.virt.w;
        let gy = a.virt.y + (y as f64 / 65535.0) * a.virt.h;
        let ax = (((gx - a.all.x) / a.all.w) * ABS_MAX as f64).round() as i32;
        let ay = (((gy - a.all.y) / a.all.h) * ABS_MAX as f64).round() as i32;
        let (ax, ay) = (ax.clamp(0, ABS_MAX), ay.clamp(0, ABS_MAX));

        let mut p = self.pointer.lock().unwrap();
        let mut evs = vec![
            ev(EventType::ABSOLUTE, AbsoluteAxisCode::ABS_X.0, ax),
            ev(EventType::ABSOLUTE, AbsoluteAxisCode::ABS_Y.0, ay),
        ];
        if action == 2 {
            let _ = p.emit(&evs);
            evs.clear();
            evs.push(ev(EventType::KEY, KeyCode::BTN_LEFT.0, 0));
            let _ = p.emit(&evs);
        } else if action == 0 {
            // Önce imleci götür, sonra bas: tıklama doğru yere düşsün.
            let _ = p.emit(&evs);
            sleep(Duration::from_millis(8));
            let _ = p.emit(&[ev(EventType::KEY, KeyCode::BTN_LEFT.0, 1)]);
        } else {
            let _ = p.emit(&evs);
        }
    }

    /// Tekerlek kaydırması (imlecin altındaki pencereye gider). 120 = bir tık;
    /// `dy` > 0 yukarı, `dx` > 0 sağa.
    pub fn scroll(&self, dx: i32, dy: i32) {
        let mut w = self.wheel.lock().unwrap();
        let (dev, rem) = &mut *w;
        let mut evs = Vec::new();
        for (i, (hi, lo)) in [
            (RelativeAxisCode::REL_WHEEL_HI_RES, RelativeAxisCode::REL_WHEEL),
            (RelativeAxisCode::REL_HWHEEL_HI_RES, RelativeAxisCode::REL_HWHEEL),
        ]
        .into_iter()
        .enumerate()
        {
            let d = if i == 0 { dy } else { dx };
            if d == 0 {
                continue;
            }
            evs.push(ev(EventType::RELATIVE, hi.0, d));
            // Düşük çözünürlüklü tık sayacı: her 120 birimde bir tık.
            rem[i] += d;
            let notches = rem[i] / 120;
            if notches != 0 {
                rem[i] -= notches * 120;
                evs.push(ev(EventType::RELATIVE, lo.0, notches));
            }
        }
        if !evs.is_empty() {
            let _ = dev.emit(&evs);
        }
    }

    /// Bağlantı koparsa takılı kalan tuşu bırak.
    pub fn release_pointer(&self) {
        let _ = self
            .pointer
            .lock()
            .unwrap()
            .emit(&[ev(EventType::KEY, KeyCode::BTN_LEFT.0, 0)]);
    }

    /// Tuşlara sırayla bas, ters sırayla bırak (ör. Ctrl, Shift, M).
    pub fn key_combo(&self, codes: &[u16]) {
        let mut k = self.kbd.lock().unwrap();
        let mut failed = false;
        for &c in codes {
            failed |= k.emit(&[ev(EventType::KEY, c, 1)]).is_err();
            sleep(Duration::from_millis(8));
        }
        sleep(Duration::from_millis(20));
        for &c in codes.iter().rev() {
            failed |= k.emit(&[ev(EventType::KEY, c, 0)]).is_err();
            sleep(Duration::from_millis(8));
        }
        if failed {
            eprintln!("uyarı: klavye olayı yazılamadı (/dev/uinput erişimi?)");
        }
    }
}

fn compute_area() -> Option<Area> {
    let out = Command::new("kscreen-doctor").arg("-j").output().ok()?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let mut virt = None;
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for o in v["outputs"].as_array()? {
        if o["enabled"].as_bool() == Some(false) {
            continue;
        }
        let name = o["name"].as_str().unwrap_or("");
        let scale = o["scale"].as_f64().filter(|s| *s > 0.0).unwrap_or(1.0);
        let r = Rect {
            x: o["pos"]["x"].as_f64()?,
            y: o["pos"]["y"].as_f64()?,
            w: o["size"]["width"].as_f64()? / scale,
            h: o["size"]["height"].as_f64()? / scale,
        };
        x0 = x0.min(r.x);
        y0 = y0.min(r.y);
        x1 = x1.max(r.x + r.w);
        y1 = y1.max(r.y + r.h);
        if name.starts_with("Virtual-") {
            virt = Some(r);
        }
    }
    Some(Area {
        virt: virt?,
        all: Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        },
    })
}

/// "ctrl+shift+m" gibi bir metni tuş kodlarına çevirir.
pub fn parse_combo(s: &str) -> Option<Vec<u16>> {
    let codes: Option<Vec<u16>> = s
        .split('+')
        .map(|p| key_code(p.trim().to_lowercase().as_str()))
        .collect();
    codes.filter(|c| !c.is_empty())
}

fn key_code(name: &str) -> Option<u16> {
    const ROW1: &str = "qwertyuiop";
    const ROW2: &str = "asdfghjkl";
    const ROW3: &str = "zxcvbnm";
    const DIGITS: &str = "1234567890";
    if name.chars().count() == 1 {
        let c = name.chars().next()?;
        if let Some(i) = ROW1.find(c) {
            return Some(16 + i as u16);
        }
        if let Some(i) = ROW2.find(c) {
            return Some(30 + i as u16);
        }
        if let Some(i) = ROW3.find(c) {
            return Some(44 + i as u16);
        }
        if let Some(i) = DIGITS.find(c) {
            return Some(2 + i as u16);
        }
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        return match n {
            1..=10 => Some(58 + n),
            11 => Some(87),
            12 => Some(88),
            _ => None,
        };
    }
    Some(match name {
        "esc" | "escape" => 1,
        "minus" | "-" => 12,
        "equal" | "=" => 13,
        "backspace" => 14,
        "tab" => 15,
        "enter" | "return" => 28,
        "ctrl" | "control" => 29,
        "shift" => 42,
        "alt" => 56,
        "altgr" => 100,
        "space" => 57,
        "capslock" => 58,
        "super" | "meta" | "win" => 125,
        "print" | "printscreen" => 99,
        "home" => 102,
        "up" => 103,
        "pageup" => 104,
        "left" => 105,
        "right" => 106,
        "end" => 107,
        "down" => 108,
        "pagedown" => 109,
        "insert" => 110,
        "delete" | "del" => 111,
        "mute" => 113,
        "volumedown" => 114,
        "volumeup" => 115,
        "pause" => 119,
        "next" | "nextsong" => 163,
        "playpause" | "play" => 164,
        "prev" | "previous" => 165,
        "stop" => 166,
        "brightnessdown" => 224,
        "brightnessup" => 225,
        _ => return None,
    })
}
