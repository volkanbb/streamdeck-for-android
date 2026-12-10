//! Monitör listesi. Sıra: 0 = birincil monitör, sonrakiler soldan sağa / yukarıdan aşağıya.

use std::mem::size_of;

use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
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

/// `index`. monitörün güncel dikdörtgeni; yoksa birincil monitör.
pub fn rect(index: usize) -> Option<Rect> {
    let l = list();
    l.get(index).or_else(|| l.first()).copied()
}
