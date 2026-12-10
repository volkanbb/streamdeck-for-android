//! Ekran yakalama (GDI BitBlt) + küçültme + JPEG. Her yeni kare `hub`'a yayınlanır.
//!
//! GDI: her Windows sürümünde çalışır, ek kurulum istemez. İmleç ayrıca çizilir.
//! Tam ekran özel (exclusive) oyunlar ve korumalı (DRM) içerik siyah görünebilir.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC,
    HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetIconInfo, HICON, ICONINFO,
};

use crate::hub::FrameHub;
use crate::monitor::{self, Rect, Selector};
use crate::scale;

pub struct Config {
    pub monitor: Selector,
    pub width: u32,
    pub height: u32,
    pub quality: u8,
    pub fps: u32,
}

/// Belirli boyutta bir DIB'e ekran görüntüsü alır.
struct Grabber {
    screen: HDC,
    mem: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
    /// (imleç tutamacı, tıklama noktası x, y) önbelleği
    cursor: Option<(isize, i32, i32)>,
}

impl Grabber {
    fn new(w: i32, h: i32) -> Result<Self> {
        unsafe {
            let screen = GetDC(None);
            anyhow::ensure!(!screen.is_invalid(), "ekran DC'si alınamadı");
            let mem = CreateCompatibleDC(Some(screen));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // yukarıdan aşağıya
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = null_mut();
            let bmp = CreateDIBSection(Some(screen), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .context("DIB oluşturulamadı")?;
            let old = SelectObject(mem, bmp.into());
            Ok(Grabber {
                screen,
                mem,
                bmp,
                old,
                bits: bits as *mut u8,
                w,
                h,
                cursor: None,
            })
        }
    }

    /// `r` dikdörtgenini yakalar; BGRA (4 bayt/piksel, yukarıdan aşağıya) döndürür.
    fn grab(&mut self, r: Rect) -> Result<&[u8]> {
        unsafe {
            BitBlt(
                self.mem,
                0,
                0,
                self.w,
                self.h,
                Some(self.screen),
                r.x,
                r.y,
                SRCCOPY | CAPTUREBLT,
            )
            .context("BitBlt başarısız (kilit ekranı / UAC penceresi?)")?;
            self.draw_cursor(r);
            let _ = GdiFlush();
            Ok(std::slice::from_raw_parts(
                self.bits,
                self.w as usize * self.h as usize * 4,
            ))
        }
    }

    unsafe fn draw_cursor(&mut self, r: Rect) {
        let mut ci = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetCursorInfo(&mut ci) }.is_err() || ci.flags.0 & CURSOR_SHOWING.0 == 0 {
            return;
        }
        let hcur = HICON(ci.hCursor.0);
        let key = ci.hCursor.0 as isize;
        let (hx, hy) = match self.cursor {
            Some((k, x, y)) if k == key => (x, y),
            _ => {
                let mut ii = ICONINFO::default();
                if unsafe { GetIconInfo(hcur, &mut ii) }.is_err() {
                    return;
                }
                unsafe {
                    if !ii.hbmMask.is_invalid() {
                        let _ = DeleteObject(ii.hbmMask.into());
                    }
                    if !ii.hbmColor.is_invalid() {
                        let _ = DeleteObject(ii.hbmColor.into());
                    }
                }
                let v = (ii.xHotspot as i32, ii.yHotspot as i32);
                self.cursor = Some((key, v.0, v.1));
                v
            }
        };
        let (x, y) = (ci.ptScreenPos.x - r.x - hx, ci.ptScreenPos.y - r.y - hy);
        let _ = unsafe { DrawIconEx(self.mem, x, y, hcur, 0, 0, 0, None, DI_NORMAL) };
    }
}

impl Drop for Grabber {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.mem);
            ReleaseDC(Some(HWND::default()), self.screen);
        }
    }
}

/// Sonsuz yakalama döngüsü. Bağlı istemci yokken CPU harcamaz.
pub fn run(cfg: Config, hub: Arc<FrameHub>) {
    let interval = Duration::from_micros(1_000_000 / cfg.fps.max(1) as u64);
    let mut grabber: Option<Grabber> = None;
    let mut rect: Option<Rect> = None;
    let mut rect_checked = Instant::now() - Duration::from_secs(10);
    let (mut tmp, mut small, mut prev) = (Vec::new(), Vec::new(), Vec::new());

    let (mut frames, mut enc_time, mut bytes) = (0u32, Duration::ZERO, 0usize);
    let mut stat_start = Instant::now();

    loop {
        if hub.clients() == 0 {
            sleep(Duration::from_millis(100));
            stat_start = Instant::now();
            frames = 0;
            continue;
        }
        let t0 = Instant::now();

        // Monitör yerleşimi/çözünürlüğü değişmiş olabilir: saniyede bir kontrol et.
        if rect.is_none() || rect_checked.elapsed() >= Duration::from_secs(1) {
            rect_checked = Instant::now();
            let now = monitor::rect(&cfg.monitor);
            if now != rect {
                match now {
                    Some(r) if r.w > 0 && r.h > 0 => {
                        let (dw, dh) = scale::fit(r.w as u32, r.h as u32, cfg.width, cfg.height);
                        println!(
                            "yakalanan monitör: {}x{} @({},{}) -> tablete {}x{}",
                            r.w, r.h, r.x, r.y, dw, dh
                        );
                        grabber = None; // yeni boyuta göre yeniden oluştur
                        prev.clear();
                    }
                    _ => {
                        eprintln!("uyarı: monitör bulunamadı");
                        sleep(Duration::from_secs(1));
                        continue;
                    }
                }
                rect = now;
            }
        }
        let Some(r) = rect else { continue };
        if grabber.is_none() {
            match Grabber::new(r.w, r.h) {
                Ok(g) => grabber = Some(g),
                Err(e) => {
                    eprintln!("yakalayıcı oluşturulamadı: {e:#}");
                    sleep(Duration::from_secs(1));
                    continue;
                }
            }
        }
        let g = grabber.as_mut().unwrap();
        let src = match g.grab(r) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{e:#}");
                sleep(Duration::from_millis(500));
                continue;
            }
        };

        let (dw, dh) = scale::fit(r.w as u32, r.h as u32, cfg.width, cfg.height);
        let (pixels, color): (&[u8], jpeg_encoder::ColorType) =
            if (dw, dh) == (r.w as u32, r.h as u32) {
                (src, jpeg_encoder::ColorType::Bgra)
            } else {
                scale::downscale_bgra_to_bgr(
                    src,
                    r.w as usize,
                    r.h as usize,
                    dw as usize,
                    dh as usize,
                    &mut tmp,
                    &mut small,
                );
                (&small, jpeg_encoder::ColorType::Bgr)
            };

        // Ekran değişmediyse yeniden kodlama (CPU ve WiFi tasarrufu).
        if prev.as_slice() != pixels {
            prev.clear();
            prev.extend_from_slice(pixels);
            let e0 = Instant::now();
            let mut out = Vec::with_capacity(64 * 1024);
            let mut enc = jpeg_encoder::Encoder::new(&mut out, cfg.quality);
            enc.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
            if let Err(e) = enc.encode(pixels, dw as u16, dh as u16, color) {
                eprintln!("JPEG hatası: {e}");
                continue;
            }
            enc_time += e0.elapsed();
            bytes += out.len();
            frames += 1;
            hub.publish(out);
        }

        if stat_start.elapsed() >= Duration::from_secs(5) {
            let secs = stat_start.elapsed().as_secs_f64();
            if frames > 0 {
                println!(
                    "istatistik: {:.1} kare/sn, sıkıştırma {:.1} ms/kare, {} KB/kare",
                    frames as f64 / secs,
                    enc_time.as_secs_f64() * 1000.0 / frames as f64,
                    bytes / frames as usize / 1024
                );
            }
            (frames, enc_time, bytes) = (0, Duration::ZERO, 0);
            stat_start = Instant::now();
        }

        if let Some(rest) = interval.checked_sub(t0.elapsed()) {
            sleep(rest);
        }
    }
}
