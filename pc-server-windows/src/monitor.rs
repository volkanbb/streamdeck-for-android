//! Monitör listesi. Sıra: 0 = birincil monitör, sonrakiler soldan sağa / yukarıdan aşağıya.

use std::mem::size_of;

use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    CDS_TYPE, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
    DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS,
    EnumDisplayDevicesW, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, HDC,
    HMONITOR, MONITORINFO,
};
use windows::core::PCWSTR;
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::BOOL;

/// Fiziksel piksel cinsinden ekran dikdörtgeni (sanal masaüstü koordinatları).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    let out = unsafe { &mut *(data.0 as *mut Vec<(Rect, bool)>) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(m, &mut info) }.as_bool() {
        let r = info.rcMonitor;
        out.push((
            Rect {
                x: r.left,
                y: r.top,
                w: r.right - r.left,
                h: r.bottom - r.top,
            },
            info.dwFlags & MONITORINFOF_PRIMARY != 0,
        ));
    }
    BOOL(1)
}

pub fn list() -> Vec<Rect> {
    let mut found: Vec<(Rect, bool)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut found as *mut _ as isize),
        );
    }
    // Birincil en başta, kalanlar konuma göre.
    found.sort_by_key(|(r, primary)| (!*primary, r.x, r.y));
    found.into_iter().map(|(r, _)| r).collect()
}

/// Hangi monitör yakalanacak.
#[derive(Clone, Debug)]
pub enum Selector {
    /// `list()` sırasındaki numara (0 = birincil).
    Index(usize),
    /// Ekran bağdaştırıcısının adında bu metin geçen monitör (Aygıt Yöneticisi → Görüntü
    /// bağdaştırıcıları). `virtual` = "Virtual Display Driver" gibi sanal ekran sürücüleri.
    Adapter(String),
}

impl Selector {
    pub fn parse(s: &str) -> Option<Selector> {
        if s.eq_ignore_ascii_case("virtual") {
            return Some(Selector::Adapter("virtual display".into()));
        }
        if let Some(name) = s.strip_prefix("name:") {
            return (!name.is_empty()).then(|| Selector::Adapter(name.to_lowercase()));
        }
        s.parse().ok().map(Selector::Index)
    }
}

fn wide(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// Masaüstüne bağlı ekran bağdaştırıcıları: (aygıt adı `\\.\DISPLAYn`, açıklama).
pub fn adapters() -> Vec<(String, String)> {
    let mut v = Vec::new();
    for i in 0.. {
        let mut dd = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut dd, 0) }.as_bool() {
            break;
        }
        if dd.StateFlags.0 & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP.0 != 0 {
            v.push((wide(&dd.DeviceName), wide(&dd.DeviceString)));
        }
    }
    v
}

fn find_adapter(needle: &str) -> Option<String> {
    adapters()
        .into_iter()
        .find(|(_, desc)| desc.to_lowercase().contains(needle))
        .map(|(name, _)| name)
}

fn devmode(device: &[u16], mode: u32) -> Option<DEVMODEW> {
    let mut dm = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    unsafe { EnumDisplaySettingsW(PCWSTR(device.as_ptr()), windows::Win32::Graphics::Gdi::ENUM_DISPLAY_SETTINGS_MODE(mode), &mut dm) }
        .as_bool()
        .then_some(dm)
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Seçilen monitörün güncel dikdörtgeni. `Index` bulunamazsa birincil monitör; `Adapter`
/// bulunamazsa `None` (sanal ekran sürücüsü kurulu/etkin değil).
pub fn rect(sel: &Selector) -> Option<Rect> {
    match sel {
        Selector::Index(i) => {
            let l = list();
            l.get(*i).or_else(|| l.first()).copied()
        }
        Selector::Adapter(needle) => {
            let dev = to_wide(&find_adapter(needle)?);
            let dm = devmode(&dev, ENUM_CURRENT_SETTINGS.0)?;
            let pos = unsafe { dm.Anonymous1.Anonymous2.dmPosition };
            Some(Rect {
                x: pos.x,
                y: pos.y,
                w: dm.dmPelsWidth as i32,
                h: dm.dmPelsHeight as i32,
            })
        }
    }
}

/// Sanal monitörün çözünürlüğünü `w x h` yapmayı dener (sürücünün modları arasında varsa).
/// Linux'taki sanal monitör gibi tablet boyutunda olsun diye. Başarılıysa `true`.
pub fn set_mode(sel: &Selector, w: u32, h: u32) -> bool {
    let Selector::Adapter(needle) = sel else {
        return false;
    };
    let Some(name) = find_adapter(needle) else {
        return false;
    };
    let dev = to_wide(&name);
    // Aynı boyuttaki en yüksek yenileme hızlı 32 bit modu seç.
    let mut best: Option<DEVMODEW> = None;
    for i in 0.. {
        let Some(dm) = devmode(&dev, i) else { break };
        if dm.dmPelsWidth == w
            && dm.dmPelsHeight == h
            && dm.dmBitsPerPel >= 24
            && best.is_none_or(|b| dm.dmDisplayFrequency > b.dmDisplayFrequency)
        {
            best = Some(dm);
        }
    }
    let Some(dm) = best else {
        eprintln!("uyarı: sanal monitörün {w}x{h} modu yok (vdd_settings.xml'e eklenmeli)");
        return false;
    };
    let r = unsafe { ChangeDisplaySettingsExW(PCWSTR(dev.as_ptr()), Some(&dm), None, CDS_TYPE(0), None) };
    r == DISP_CHANGE_SUCCESSFUL
}
