//! KDE sanal monitörü (portal) + PipeWire yakalama + JPEG/H.264 kodlama (ayrı iş parçacığı).

use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use ashpd::desktop::{
    PersistMode,
    screencast::{CursorMode, Screencast, SourceType, Stream as CastStream},
};
use pipewire as pw;
use pw::{properties::properties, spa};
use spa::param::video::VideoFormat;

use openh264::OpenH264API;
use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod, Profile,
    RateControlMode, SpsPpsStrategy, UsageType,
};
use openh264::formats::{BgraSliceU8, RgbaSliceU8, YUVBuffer, YUVSource};

use crate::hub::FrameHub;

pub struct Config {
    pub width: u32,
    pub height: u32,
    pub quality: i32,
}

fn token_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("streamdeck-android").join("restore_token")
}

/// Portal üzerinden sanal monitör oluşturur. Onay bir kez verilince
/// `restore_token` sayesinde sonraki açılışlarda pencere çıkmaz.
pub async fn open_portal() -> ashpd::Result<(CastStream, OwnedFd)> {
    let proxy = Screencast::new().await?;
    let session = proxy.create_session().await?;
    let token = std::fs::read_to_string(token_path()).ok();
    proxy
        .select_sources(
            &session,
            CursorMode::Embedded,
            SourceType::Virtual.into(),
            false,
            token.as_deref().map(str::trim).filter(|t| !t.is_empty()),
            PersistMode::ExplicitlyRevoked,
        )
        .await?;
    println!("portal onayı bekleniyor (ilk seferde pencere çıkabilir)...");
    let response = proxy.start(&session, None).await?.response()?;
    if let Some(t) = response.restore_token() {
        let p = token_path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, t);
    }
    let stream = response.streams().first().expect("akış dönmedi").to_owned();
    let fd = proxy.open_pipe_wire_remote(&session).await?;
    // Oturum kapanırsa sanal monitör de kaybolur; süreç boyunca canlı tut.
    std::mem::forget(session);
    Ok((stream, fd))
}

/// PipeWire geri çağrısının bıraktığı en son ham kare.
#[derive(Default)]
struct Raw {
    buf: Vec<u8>,
    w: usize,
    h: usize,
    pitch: usize,
    /// Bayt sırası B,G,R,x (aksi halde R,G,B,x).
    bgr: bool,
    seq: u64,
}

struct Shared {
    raw: Mutex<Raw>,
    cv: Condvar,
}

struct State {
    format: spa::param::video::VideoInfoRaw,
    shared: Arc<Shared>,
}

fn tj_format(bgr: bool) -> turbojpeg::PixelFormat {
    // x/alfa baytı JPEG'de yok sayılır; BGRX/RGBX yeterli.
    if bgr { turbojpeg::PixelFormat::BGRX } else { turbojpeg::PixelFormat::RGBX }
}

/// 5 saniyelik istatistik penceresi.
struct Stat {
    label: &'static str,
    window: Instant,
    frames: u64,
    bytes: u64,
    time: Duration,
}

impl Stat {
    fn new(label: &'static str) -> Self {
        Stat { label, window: Instant::now(), frames: 0, bytes: 0, time: Duration::ZERO }
    }

    fn record(&mut self, bytes: usize, dt: Duration) {
        self.frames += 1;
        self.bytes += bytes as u64;
        self.time += dt;
        if self.window.elapsed() >= Duration::from_secs(5) {
            let n = self.frames as f64;
            println!(
                "istatistik{}: {:.1} kare/sn, {} {:.1} ms/kare, {:.1} KB/kare",
                self.label,
                n / self.window.elapsed().as_secs_f64(),
                if self.label.is_empty() { "sıkıştırma" } else { "kodlama" },
                self.time.as_secs_f64() * 1000.0 / n,
                self.bytes as f64 / n / 1024.0
            );
            *self = Stat::new(self.label);
        }
    }
}

struct Avc {
    enc: Encoder,
    yuv: YUVBuffer,
    packed: Vec<u8>,
}

fn make_encoder() -> Result<Encoder, openh264::Error> {
    // Ekran içeriği, gerçek zamanlı, Baseline (B-kare yok), periyodik IDR yok (istek üzerine).
    let cfg = EncoderConfig::new()
        .usage_type(UsageType::ScreenContentRealTime)
        .profile(Profile::Baseline)
        .rate_control_mode(RateControlMode::Bitrate)
        .bitrate(BitRate::from_bps(4_000_000))
        .max_frame_rate(FrameRate::from_hz(60.0))
        .complexity(Complexity::Low)
        .skip_frames(false)
        .adaptive_quantization(false)
        .background_detection(false)
        .intra_frame_period(IntraFramePeriod::from_num_frames(0))
        .sps_pps_strategy(SpsPpsStrategy::ConstantId);
    Encoder::with_api_config(OpenH264API::from_source(), cfg)
}

impl Avc {
    fn new() -> Result<Self, openh264::Error> {
        Ok(Avc { enc: make_encoder()?, yuv: YUVBuffer::new(2, 2), packed: Vec::new() })
    }

    /// Ham kareyi (satır aralıklı, 4 bayt/piksel) kodlar; (Annex B AU, IDR mi).
    fn encode(&mut self, px: &[u8], w: usize, h: usize, pitch: usize, bgr: bool, force: bool)
        -> Result<Option<(Vec<u8>, bool)>, openh264::Error>
    {
        // Çift boyut gerekli; fazla piksel kırpılır.
        let (w, h) = (w & !1, h & !1);
        if w == 0 || h == 0 || px.len() < pitch * (h - 1) + w * 4 {
            return Ok(None);
        }
        self.packed.clear();
        for row in px.chunks(pitch).take(h) {
            self.packed.extend_from_slice(&row[..w * 4]);
        }
        if self.yuv.dimensions() != (w, h) {
            self.yuv = YUVBuffer::new(w, h);
        }
        if bgr {
            self.yuv.read_rgb(BgraSliceU8::new(&self.packed, (w, h)));
        } else {
            self.yuv.read_rgb(RgbaSliceU8::new(&self.packed, (w, h)));
        }
        if force {
            self.enc.force_intra_frame();
        }
        let bs = self.enc.encode(&self.yuv)?;
        let key = bs.frame_type() == FrameType::IDR;
        let au = bs.to_vec();
        Ok(if au.is_empty() || matches!(bs.frame_type(), FrameType::Skip | FrameType::Invalid) {
            None
        } else {
            Some((au, key))
        })
    }
}

fn encoder_thread(shared: Arc<Shared>, hub: Arc<FrameHub>, quality: i32, mut avc: Option<Avc>) {
    let mut jpeg = turbojpeg::Compressor::new().expect("turbojpeg başlatılamadı");
    jpeg.set_quality(quality).expect("kalite");
    jpeg.set_subsamp(turbojpeg::Subsamp::Sub2x2).expect("subsamp");

    let mut local = Raw::default();
    let (mut jpeg_seq, mut avc_seq) = (0u64, 0u64);
    let mut idr_pending = false;
    let (mut jstat, mut astat) = (Stat::new(""), Stat::new(" (H.264)"));

    loop {
        {
            let mut g = shared.raw.lock().unwrap();
            if g.seq == local.seq {
                g = shared.cv.wait_timeout(g, Duration::from_millis(5)).unwrap().0;
            }
            if g.seq != local.seq && hub.clients() > 0 {
                std::mem::swap(&mut *g, &mut local); // kopyasız devir; üretici eski tamponu yeniden kullanır
                // Sıra yuvada kalsın: üretici bir sonrakini local.seq+1 yapar, geri takas olmaz.
                g.seq = local.seq;
            }
        }
        if hub.clients() == 0 || local.seq == 0 {
            continue;
        }
        idr_pending |= hub.take_keyframe_request();
        let px = &local.buf[..];

        if hub.jpeg_wanted() && local.seq != jpeg_seq {
            jpeg_seq = local.seq;
            let img = turbojpeg::Image {
                pixels: px,
                width: local.w,
                pitch: local.pitch,
                height: local.h,
                format: tj_format(local.bgr),
            };
            let t0 = Instant::now();
            match jpeg.compress_to_vec(img) {
                Ok(j) => {
                    let n = j.len();
                    hub.publish(j);
                    jstat.record(n, t0.elapsed());
                }
                Err(e) => eprintln!("JPEG hatası: {e}"),
            }
        }

        if let Some(a) = avc.as_mut() {
            if hub.avc_wanted() && (local.seq != avc_seq || idr_pending) {
                avc_seq = local.seq;
                let t0 = Instant::now();
                match a.encode(px, local.w, local.h, local.pitch, local.bgr, idr_pending) {
                    Ok(Some((au, key))) => {
                        idr_pending = false;
                        let n = au.len();
                        hub.publish_avc(au, key);
                        astat.record(n, t0.elapsed());
                    }
                    Ok(None) => {}
                    Err(e) => eprintln!("H.264 hatası: {e}"),
                }
            }
        }
    }
}

pub fn run(node_id: u32, fd: OwnedFd, cfg: Config, hub: Arc<FrameHub>) -> Result<(), pw::Error> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&mainloop, None)?;
    let core = context.connect_fd(fd, None)?;

    let shared = Arc::new(Shared { raw: Mutex::new(Raw::default()), cv: Condvar::new() });
    let avc = match Avc::new() {
        Ok(a) => {
            hub.set_avc_supported(true);
            Some(a)
        }
        Err(e) => {
            eprintln!("H.264 kodlayıcı oluşturulamadı, yalnızca JPEG: {e}");
            None
        }
    };
    {
        let (sh, hub, q) = (shared.clone(), hub, cfg.quality);
        std::thread::spawn(move || encoder_thread(sh, hub, q, avc));
    }
    let state = State { format: Default::default(), shared };
    let (want_w, want_h) = (cfg.width, cfg.height);

    let stream = pw::stream::StreamBox::new(
        &core,
        "tablet-ekran",
        properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        },
    )?;

    let _listener = stream
        .add_local_listener_with_user_data(state)
        .state_changed(|_, _, old, new| {
            println!("pipewire: {old:?} -> {new:?}");
            // Akış koptuysa (elektrik/ekran kesintisi, portal oturumu kapandı) sanal monitör de
            // gitmiştir. Sürece devam etmenin anlamı yok: çık, systemd yeni oturumla başlatsın.
            let dead = match new {
                pw::stream::StreamState::Error(_) => true,
                pw::stream::StreamState::Unconnected => {
                    !matches!(old, pw::stream::StreamState::Unconnected)
                }
                _ => false,
            };
            if dead {
                eprintln!("akış koptu, sunucu yeniden başlatılıyor");
                std::process::exit(2);
            }
        })
        .param_changed(move |_, st, id, param| {
            let Some(param) = param else { return };
            if id != spa::param::ParamType::Format.as_raw() {
                return;
            }
            let Ok((mt, sub)) = spa::param::format_utils::parse_format(param) else {
                return;
            };
            if mt != spa::param::format::MediaType::Video
                || sub != spa::param::format::MediaSubtype::Raw
            {
                return;
            }
            if st.format.parse(param).is_ok() {
                let s = st.format.size();
                println!("akış biçimi: {:?} {}x{}", st.format.format(), s.width, s.height);
                // KDE bazen sanal monitörü istenen boyutta açmıyor (açılışta 1920x1080, ekran
                // paylaşımında 320x240 görüldü); tablet o zaman yinelenmiş gibi görünür. Yeni oturum açar.
                if (s.width, s.height) != (want_w, want_h) {
                    eprintln!("sanal monitör {want_w}x{want_h} yerine {}x{} açıldı, yeniden başlatılıyor", s.width, s.height);
                    std::process::exit(2);
                }
            }
        })
        .process(|stream, st| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let Some(data) = buffer.datas_mut().first_mut() else {
                return;
            };
            let chunk = data.chunk();
            let (size, stride) = (chunk.size() as usize, chunk.stride());
            let bgr = match st.format.format() {
                VideoFormat::BGRx | VideoFormat::BGRA => true,
                VideoFormat::RGBx | VideoFormat::RGBA => false,
                _ => return,
            };
            let (w, h) = (
                st.format.size().width as usize,
                st.format.size().height as usize,
            );
            let pitch = if stride > 0 { stride as usize } else { w * 4 };
            let Some(pixels) = data.data() else { return };
            if w == 0 || h == 0 || size == 0 || pixels.len() < pitch * h {
                return;
            }
            let mut g = st.shared.raw.lock().unwrap();
            g.buf.clear();
            g.buf.extend_from_slice(&pixels[..pitch * h]);
            (g.w, g.h, g.pitch, g.bgr) = (w, h, pitch, bgr);
            g.seq += 1;
            drop(g);
            st.shared.cv.notify_one();
        })
        .register()?;

    let obj = spa::pod::object!(
        spa::utils::SpaTypes::ObjectParamFormat,
        spa::param::ParamType::EnumFormat,
        spa::pod::property!(
            spa::param::format::FormatProperties::MediaType,
            Id,
            spa::param::format::MediaType::Video
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::MediaSubtype,
            Id,
            spa::param::format::MediaSubtype::Raw
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::BGRx,
            VideoFormat::BGRx,
            VideoFormat::RGBx,
            VideoFormat::BGRA,
            VideoFormat::RGBA
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            spa::utils::Rectangle {
                width: cfg.width,
                height: cfg.height
            },
            spa::utils::Rectangle {
                width: 1,
                height: 1
            },
            spa::utils::Rectangle {
                width: 4096,
                height: 4096
            }
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            spa::utils::Fraction { num: 60, denom: 1 },
            spa::utils::Fraction { num: 0, denom: 1 },
            spa::utils::Fraction {
                num: 1000,
                denom: 1
            }
        ),
    );
    let values: Vec<u8> = spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &spa::pod::Value::Object(obj),
    )
    .unwrap()
    .0
    .into_inner();
    let mut params = [spa::pod::Pod::from_bytes(&values).unwrap()];

    stream.connect(
        spa::utils::Direction::Input,
        Some(node_id),
        pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
        &mut params,
    )?;

    mainloop.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nal_types(au: &[u8]) -> Vec<u8> {
        au.windows(4).filter(|w| w[..3] == [0, 0, 1]).map(|w| w[3] & 0x1f).collect()
    }

    #[test]
    fn h264_idr_then_p() {
        let (w, h) = (64, 32);
        let px: Vec<u8> = (0..w * h * 4).map(|i| (i * 7 % 251) as u8).collect();
        let mut a = Avc::new().expect("kodlayıcı");
        let (au, key) = a.encode(&px, w, h, w * 4, true, false).unwrap().unwrap();
        assert!(au.starts_with(&[0, 0, 0, 1]) || au.starts_with(&[0, 0, 1]));
        let t = nal_types(&au);
        assert!(key && t.contains(&7) && t.contains(&8) && t.contains(&5), "{t:?}");
        let (au2, key2) = a.encode(&px, w, h, w * 4, true, false).unwrap().unwrap();
        assert!(!key2 && !nal_types(&au2).contains(&5));
    }
}
