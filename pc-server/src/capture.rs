//! KDE sanal monitörü (portal) + PipeWire yakalama + JPEG sıkıştırma.

use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ashpd::desktop::{
    PersistMode,
    screencast::{CursorMode, Screencast, SourceType, Stream as CastStream},
};
use pipewire as pw;
use pw::{properties::properties, spa};
use spa::param::video::VideoFormat;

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

struct State {
    format: spa::param::video::VideoInfoRaw,
    compressor: turbojpeg::Compressor,
    hub: Arc<FrameHub>,
    // 5 saniyelik istatistik penceresi
    window: Instant,
    frames: u64,
    bytes: u64,
    encode_time: Duration,
}

fn tj_format(f: VideoFormat) -> Option<turbojpeg::PixelFormat> {
    match f {
        VideoFormat::BGRx => Some(turbojpeg::PixelFormat::BGRX),
        VideoFormat::RGBx => Some(turbojpeg::PixelFormat::RGBX),
        VideoFormat::BGRA => Some(turbojpeg::PixelFormat::BGRA),
        VideoFormat::RGBA => Some(turbojpeg::PixelFormat::RGBA),
        _ => None,
    }
}

pub fn run(node_id: u32, fd: OwnedFd, cfg: Config, hub: Arc<FrameHub>) -> Result<(), pw::Error> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&mainloop, None)?;
    let core = context.connect_fd(fd, None)?;

    let mut compressor = turbojpeg::Compressor::new().expect("turbojpeg başlatılamadı");
    compressor.set_quality(cfg.quality).expect("kalite");
    compressor
        .set_subsamp(turbojpeg::Subsamp::Sub2x2)
        .expect("subsamp");

    let state = State {
        format: Default::default(),
        compressor,
        hub,
        window: Instant::now(),
        frames: 0,
        bytes: 0,
        encode_time: Duration::ZERO,
    };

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
        .state_changed(|_, _, old, new| println!("pipewire: {old:?} -> {new:?}"))
        .param_changed(|_, st, id, param| {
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
            let Some(fmt) = tj_format(st.format.format()) else {
                return;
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
            let img = turbojpeg::Image {
                pixels: &pixels[..pitch * h],
                width: w,
                pitch,
                height: h,
                format: fmt,
            };
            let t0 = Instant::now();
            match st.compressor.compress_to_vec(img) {
                Ok(jpeg) => {
                    st.bytes += jpeg.len() as u64;
                    st.hub.publish(jpeg);
                }
                Err(e) => eprintln!("JPEG hatası: {e}"),
            }
            st.encode_time += t0.elapsed();
            st.frames += 1;
            if st.window.elapsed() >= Duration::from_secs(5) {
                let secs = st.window.elapsed().as_secs_f64();
                if st.frames > 1 {
                    println!(
                        "istatistik: {:.1} kare/sn, sıkıştırma {:.1} ms/kare, {:.1} KB/kare",
                        st.frames as f64 / secs,
                        st.encode_time.as_secs_f64() * 1000.0 / st.frames as f64,
                        st.bytes as f64 / st.frames as f64 / 1024.0
                    );
                }
                st.frames = 0;
                st.bytes = 0;
                st.encode_time = Duration::ZERO;
                st.window = Instant::now();
            }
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
