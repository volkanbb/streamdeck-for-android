//! PC durumu (işlemci, bellek, sıcaklık, ağ, GPU) ve çalan medya (MPRIS, kapak, uygulama sesi); saniyede bir
//! `FrameHub::publish_status` ile tablete gider. Mini oynatıcı komutları da buradan.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value as Json};
use zbus::blocking::{fdo::DBusProxy, proxy::Builder, Connection, Proxy};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedValue, Value};

use crate::hub::FrameHub;

const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";

/// Son "Playing" görülen oynatıcı (oynatıcı duraklayınca da aynısı seçilsin).
static LAST_PLAYING: Mutex<Option<String>> = Mutex::new(None);
/// `media()` sonrası toplayıcıyı hemen yeniden yayınlatır.
static KICK: AtomicBool = AtomicBool::new(false);

/// Kapak dosyası sınırı (curl `--max-filesize` ile aynı).
const MAX_ART: usize = 3_000_000;

/// Uygulanmayı bekleyen ses yüzdesi (255 = yok): sürgü sürüklenirken yalnızca sonuncusu uygulanır.
static WANT_VOL: AtomicU8 = AtomicU8::new(u8::MAX);
static VOL_LOCK: Mutex<()> = Mutex::new(());

/// Durum toplayıcı iş parçacığını başlatır.
pub fn spawn(hub: Arc<FrameHub>) {
    let _ = std::thread::Builder::new().name("status".into()).spawn(move || {
        let mut c = Collector::new();
        loop {
            let status = c.collect().to_string();
            // Durum kapağın kimliğine atıf yapar: önce kapak.
            if let Some((id, image)) = c.new_art.take() {
                hub.publish_art(id, &image);
            }
            hub.publish_status(status);
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(50));
                if KICK.swap(false, Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(150)); // oynatıcı durumu güncellesin
                    break;
                }
            }
        }
    });
}

/// Mini oynatıcı komutunu MPRIS ile çalan oynatıcıya iletir (0 önceki, 1 oynat/duraklat,
/// 2 sonraki). Başaramazsa `false` döner (çağıran medya tuşuna düşer).
pub fn media(cmd: u8) -> bool {
    let method = match cmd {
        0 => "Previous",
        1 => "PlayPause",
        2 => "Next",
        _ => return false,
    };
    let ok = (|| -> Option<()> {
        let conn = Connection::session().ok()?;
        let name = pick_player(&conn)?;
        player_proxy(&conn, &name, "org.mpris.MediaPlayer2.Player")?
            .call_method(method, &())
            .ok()
            .map(|_| ())
    })()
    .is_some();
    if ok {
        KICK.store(true, Ordering::Relaxed);
    }
    ok
}

/// Seçili oynatıcının ses akışlarının hepsine `percent` uygular.
pub fn set_volume(percent: u8) {
    WANT_VOL.store(percent.min(100), Ordering::Relaxed);
    let Ok(_guard) = VOL_LOCK.lock() else { return };
    let percent = WANT_VOL.swap(u8::MAX, Ordering::Relaxed);
    if percent == u8::MAX {
        return; // daha yeni değeri başka iş parçacığı uyguladı
    }
    let Ok(conn) = Connection::session() else { return };
    let Some(name) = pick_player(&conn) else { return };
    for s in player_streams(&conn, &name) {
        let r = Command::new("pactl")
            .args(["set-sink-input-volume", &s.index.to_string(), &format!("{percent}%")])
            .status();
        if !r.is_ok_and(|r| r.success()) {
            eprintln!("uyarı: uygulama sesi ayarlanamadı (akış {})", s.index);
        }
    }
    KICK.store(true, Ordering::Relaxed);
}

// ---------------------------------------------------------------- toplayıcı

struct Collector {
    cpu_prev: Option<(u64, u64)>,
    net_prev: Option<(Instant, u64, u64)>,
    gpu: Option<(f64, f64)>,
    gpu_at: Option<Instant>,
    gpu_every: Duration,
    conn: Option<Connection>,
    /// Son işlenen `mpris:artUrl` ve ondan çıkan kapak kimliği.
    art_url: Option<String>,
    art_id: Option<u32>,
    /// Kapak değiştiyse yayınlanmayı bekleyen `(id, baytlar)`.
    new_art: Option<(u32, Vec<u8>)>,
}

impl Collector {
    fn new() -> Self {
        Self {
            cpu_prev: None,
            net_prev: None,
            gpu: None,
            gpu_at: None,
            gpu_every: Duration::from_secs(3),
            conn: None,
            art_url: None,
            art_id: None,
            new_art: None,
        }
    }

    fn collect(&mut self) -> Json {
        let cpu = self.cpu();
        let mem = std::fs::read_to_string("/proc/meminfo").ok().and_then(|s| parse_meminfo(&s));
        let (gpu, gpu_temp) = self.gpu();
        let (rx, tx) = self.net();
        json!({
            "cpu": cpu.map(r1),
            "ram": mem.map(|m| r1(m.0)),
            "ram_used": mem.map(|m| r1(m.1)),
            "ram_total": mem.map(|m| r1(m.2)),
            "temp": cpu_temp().map(r1),
            "gpu": gpu.map(r1),
            "gpu_temp": gpu_temp.map(r1),
            "net_rx": rx.map(r1),
            "net_tx": tx.map(r1),
            "media": self.media(),
        })
    }

    fn cpu(&mut self) -> Option<f64> {
        let cur = parse_cpu_line(&std::fs::read_to_string("/proc/stat").ok()?)?;
        let prev = self.cpu_prev.replace(cur)?;
        cpu_percent(prev, cur)
    }

    fn net(&mut self) -> (Option<f64>, Option<f64>) {
        let Some((rx, tx)) = net_bytes() else { return (None, None) };
        let now = Instant::now();
        let Some((t0, rx0, tx0)) = self.net_prev.replace((now, rx, tx)) else { return (None, None) };
        let dt = now.duration_since(t0).as_secs_f64().max(0.001);
        let kb = |a: u64, b: u64| b.saturating_sub(a) as f64 / 1024.0 / dt;
        (Some(kb(rx0, rx)), Some(kb(tx0, tx)))
    }

    fn gpu(&mut self) -> (Option<f64>, Option<f64>) {
        if self.gpu_at.is_none_or(|t| t.elapsed() >= self.gpu_every) {
            self.gpu_at = Some(Instant::now());
            self.gpu = nvidia_smi();
            // başarısızsa deneme sıklığını düşür (en çok dakikada bir)
            self.gpu_every = if self.gpu.is_some() {
                Duration::from_secs(3)
            } else {
                (self.gpu_every * 2).min(Duration::from_secs(60))
            };
        }
        match self.gpu {
            Some((u, t)) => (Some(u), Some(t)),
            None => (None, None),
        }
    }

    fn media(&mut self) -> Json {
        if self.conn.is_none() {
            self.conn = Connection::session().ok();
        }
        let (mut media, url) = match self.conn.as_ref().map(read_media) {
            Some(Ok(v)) => v,
            Some(Err(())) => {
                self.conn = None; // bağlantı kopmuş olabilir; sonraki turda yeniden kur
                (Json::Null, None)
            }
            None => (Json::Null, None),
        };
        self.update_art(url);
        if let Some(m) = media.as_object_mut() {
            m.insert("art".into(), json!(self.art_id));
        }
        media
    }

    fn update_art(&mut self, url: Option<String>) {
        if url == self.art_url {
            return;
        }
        // shortcut: http indirme durum döngüsünü en çok 5 sn bekletir ve başarısızlık yeniden
        // denenmez; sorun olursa indirmeyi ayrı iş parçacığına al.
        let image = url.as_deref().and_then(load_art);
        let id = url.as_deref().filter(|_| image.is_some()).map(art_id);
        self.art_url = url;
        if id != self.art_id {
            self.art_id = id;
            self.new_art = Some((id.unwrap_or(0), image.unwrap_or_default()));
        }
    }
}

fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

// ---------------------------------------------------------------- sistem

/// `/proc/stat` ilk satırı -> (toplam, boşta). guest zaten user içinde sayılır.
fn parse_cpu_line(stat: &str) -> Option<(u64, u64)> {
    let line = stat.lines().next()?;
    let mut it = line.split_whitespace();
    if it.next()? != "cpu" {
        return None;
    }
    let v: Vec<u64> = it.take(8).filter_map(|x| x.parse().ok()).collect();
    if v.len() < 4 {
        return None;
    }
    let idle = v[3] + v.get(4).copied().unwrap_or(0);
    Some((v.iter().sum(), idle))
}

fn cpu_percent(prev: (u64, u64), cur: (u64, u64)) -> Option<f64> {
    let dt = cur.0.checked_sub(prev.0).filter(|d| *d > 0)?;
    let di = cur.1.saturating_sub(prev.1).min(dt);
    Some((dt - di) as f64 * 100.0 / dt as f64)
}

/// -> (yüzde, kullanılan GiB, toplam GiB)
fn parse_meminfo(s: &str) -> Option<(f64, f64, f64)> {
    let get = |key: &str| -> Option<f64> {
        s.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse().ok())
    };
    let total = get("MemTotal:")?;
    let avail = get("MemAvailable:")?;
    if total <= 0.0 {
        return None;
    }
    let gib = 1024.0 * 1024.0;
    Some(((total - avail) * 100.0 / total, (total - avail) / gib, total / gib))
}

fn cpu_temp() -> Option<f64> {
    for e in std::fs::read_dir("/sys/class/hwmon").ok()?.flatten() {
        let dir = e.path();
        if std::fs::read_to_string(dir.join("name")).ok()?.trim() != "coretemp" {
            continue;
        }
        let rd = |p: std::path::PathBuf| -> Option<f64> {
            Some(std::fs::read_to_string(p).ok()?.trim().parse::<f64>().ok()? / 1000.0)
        };
        let mut max: Option<f64> = None;
        for f in std::fs::read_dir(&dir).ok()?.flatten() {
            let n = f.file_name().to_string_lossy().into_owned();
            let Some(idx) = n.strip_prefix("temp").and_then(|r| r.strip_suffix("_input")) else { continue };
            if let Ok(l) = std::fs::read_to_string(dir.join(format!("temp{idx}_label"))) {
                if l.trim() == "Package id 0" {
                    return rd(f.path());
                }
            }
            if let Some(t) = rd(f.path()) {
                max = Some(max.map_or(t, |m| m.max(t)));
            }
        }
        return max;
    }
    None
}

/// Varsayılan rota arayüzü (`Destination == 00000000`).
fn default_iface(route: &str) -> Option<String> {
    route.lines().skip(1).find_map(|l| {
        let mut c = l.split_whitespace();
        let iface = c.next()?;
        (c.next()? == "00000000").then(|| iface.to_string())
    })
}

/// `/proc/net/dev` -> (rx, tx) bayt; `iface` yoksa lo hariç toplam.
fn parse_net_dev(dev: &str, iface: Option<&str>) -> Option<(u64, u64)> {
    let (mut rx, mut tx, mut found) = (0u64, 0u64, false);
    for l in dev.lines().skip(2) {
        let (name, rest) = l.split_once(':')?;
        let name = name.trim();
        if iface.map_or(name == "lo", |i| i != name) {
            continue;
        }
        let f: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if f.len() >= 9 {
            rx += f[0];
            tx += f[8];
            found = true;
        }
    }
    found.then_some((rx, tx))
}

fn net_bytes() -> Option<(u64, u64)> {
    let dev = std::fs::read_to_string("/proc/net/dev").ok()?;
    let iface = std::fs::read_to_string("/proc/net/route").ok().and_then(|r| default_iface(&r));
    iface
        .as_deref()
        .and_then(|i| parse_net_dev(&dev, Some(i)))
        .or_else(|| parse_net_dev(&dev, None))
}

fn nvidia_smi() -> Option<(f64, f64)> {
    let out = std::process::Command::new("nvidia-smi")
        .args(["--query-gpu=utilization.gpu,temperature.gpu", "--format=csv,noheader,nounits"])
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    parse_smi(&String::from_utf8_lossy(&out.stdout))
}

fn parse_smi(s: &str) -> Option<(f64, f64)> {
    let mut it = s.lines().next()?.split(',');
    Some((it.next()?.trim().parse().ok()?, it.next()?.trim().parse().ok()?))
}

// ---------------------------------------------------------------- kapak

fn art_id(url: &str) -> u32 {
    let mut h = DefaultHasher::new();
    url.hash(&mut h);
    (h.finish() as u32 & 0x7fff_ffff).max(1) // 0 = kapak yok
}

/// `file://` URL -> yol (yüzde kodlaması çözülür; bayt düzeyinde, UTF-8 şart değil).
fn file_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest).as_bytes();
    if rest.first() != Some(&b'/') {
        return None;
    }
    let hex = |b: Option<&u8>| (*b? as char).to_digit(16);
    let (mut out, mut i) = (Vec::with_capacity(rest.len()), 0);
    while i < rest.len() {
        match (rest[i], hex(rest.get(i + 1)), hex(rest.get(i + 2))) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (b, ..) => {
                out.push(b);
                i += 1;
            }
        }
    }
    Some(std::ffi::OsString::from_vec(out).into())
}

/// Yalnızca sınır içindeki PNG/JPEG: URL oynatıcıdan gelir, başka dosya tablete gitmesin.
fn valid_art(data: Vec<u8>) -> Option<Vec<u8>> {
    let image = data.starts_with(b"\x89PNG") || data.starts_with(&[0xff, 0xd8, 0xff]);
    (image && data.len() <= MAX_ART).then_some(data)
}

fn load_art(url: &str) -> Option<Vec<u8>> {
    if url.starts_with("http://") || url.starts_with("https://") {
        let out = Command::new("curl")
            .args(["-sfL", "--max-time", "5", "--max-filesize", &MAX_ART.to_string(), url])
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        return valid_art(out.stdout);
    }
    let path = file_path(url)?;
    // FIFO/aygıt dosyası okumayı kilitlemesin.
    if !std::fs::metadata(&path).ok()?.is_file() {
        return None;
    }
    let mut data = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX_ART as u64 + 1).read_to_end(&mut data).ok()?;
    valid_art(data)
}

// ---------------------------------------------------------------- uygulama sesi (PipeWire)

#[derive(Debug, PartialEq)]
struct SinkInput {
    index: u64,
    pid: Option<u32>,
    binary: Option<String>,
    volume: Option<u8>,
}

/// `pactl -f json list sink-inputs` çıktısı.
fn parse_sink_inputs(json: &[u8]) -> Vec<SinkInput> {
    let list: Vec<Json> = serde_json::from_slice(json).unwrap_or_default();
    list.iter()
        .filter_map(|s| {
            let prop = |k: &str| s["properties"][k].as_str();
            let percent = s["volume"].as_object().and_then(|v| v.values().next()).and_then(|c| {
                c["value_percent"].as_str()?.trim().strip_suffix('%')?.parse::<u32>().ok()
            });
            Some(SinkInput {
                index: s["index"].as_u64()?,
                pid: prop("application.process.id").and_then(|p| p.parse().ok()),
                binary: prop("application.process.binary").map(String::from),
                volume: percent.map(|p| p.min(100) as u8),
            })
        })
        .collect()
}

/// `pid`, `ancestor`'ın kendisi ya da alt süreci mi (`ppid` zinciri).
fn descends(mut pid: u32, ancestor: u32, ppid: impl Fn(u32) -> Option<u32>) -> bool {
    for _ in 0..32 {
        if pid == ancestor {
            return true;
        }
        match ppid(pid) {
            Some(p) if p > 1 => pid = p,
            _ => break,
        }
    }
    false
}

/// Oynatıcı sürecine ait akışlar; PID ile hiç eşleşme yoksa süreç adıyla.
fn match_streams(
    streams: Vec<SinkInput>,
    player: u32,
    comm: Option<&str>,
    ppid: impl Fn(u32) -> Option<u32>,
) -> Vec<SinkInput> {
    let (mut by_pid, rest): (Vec<_>, Vec<_>) =
        streams.into_iter().partition(|s| s.pid.is_some_and(|p| descends(p, player, &ppid)));
    if by_pid.is_empty() {
        by_pid = rest.into_iter().filter(|s| comm.is_some() && s.binary.as_deref() == comm).collect();
    }
    by_pid
}

/// `/proc/<pid>/stat`: `pid (ad) durum ppid ...`; ad boşluk ve parantez içerebilir.
fn proc_ppid(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

fn player_streams(conn: &Connection, name: &str) -> Vec<SinkInput> {
    let pid = (|| DBusProxy::new(conn).ok()?.get_connection_unix_process_id(name.try_into().ok()?).ok())();
    let Some(pid) = pid else { return Vec::new() };
    let out = Command::new("pactl")
        .args(["-f", "json", "list", "sink-inputs"])
        // Türkçe yerelde ondalık virgül JSON'u bozar.
        .env_remove("LC_ALL")
        .env("LC_NUMERIC", "C")
        .output();
    let Ok(out) = out else { return Vec::new() };
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok();
    match_streams(parse_sink_inputs(&out.stdout), pid, comm.as_deref().map(str::trim_end), proc_ppid)
}

// ---------------------------------------------------------------- MPRIS

fn player_proxy<'a>(conn: &Connection, name: &'a str, iface: &'a str) -> Option<Proxy<'a>> {
    Builder::new(conn)
        .destination(name)
        .ok()?
        .path(MPRIS_PATH)
        .ok()?
        .interface(iface)
        .ok()?
        .cache_properties(CacheProperties::No) // Position değişim sinyali yollamaz
        .build()
        .ok()
}

fn artists_join(a: &[String]) -> String {
    a.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

/// Aday oynatıcılar `(ad, durum)` -> seçilen ad. Sıra: Playing, son Playing, Paused.
fn choose(cands: &[(String, String)], last: &mut Option<String>) -> Option<String> {
    if let Some((n, _)) = cands.iter().find(|(_, s)| s == "Playing") {
        *last = Some(n.clone());
        return Some(n.clone());
    }
    if let Some(l) = last.as_ref().filter(|l| cands.iter().any(|(n, _)| n == *l)) {
        return Some(l.clone());
    }
    cands.iter().find(|(_, s)| s == "Paused").map(|(n, _)| n.clone())
}

fn candidates(conn: &Connection) -> Result<Vec<(String, String)>, ()> {
    let names = DBusProxy::new(conn).map_err(|_| ())?.list_names().map_err(|_| ())?;
    Ok(names
        .iter()
        .map(|n| n.as_str())
        .filter(|n| n.starts_with(MPRIS_PREFIX))
        .filter(|n| !n.contains("plasma-browser-integration") && !n.contains("claude"))
        .filter_map(|n| {
            let st: String = player_proxy(conn, n, "org.mpris.MediaPlayer2.Player")?
                .get_property("PlaybackStatus")
                .ok()?;
            Some((n.to_string(), st))
        })
        .collect())
}

fn pick_player(conn: &Connection) -> Option<String> {
    let c = candidates(conn).ok()?;
    let mut last = LAST_PLAYING.lock().ok()?;
    choose(&c, &mut last)
}

fn val_str(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) => Some(s.to_string()),
        Value::Array(a) => {
            let v: Vec<String> = a
                .iter()
                .filter_map(|x| if let Value::Str(s) = x { Some(s.to_string()) } else { None })
                .collect();
            Some(artists_join(&v))
        }
        Value::Value(inner) => val_str(inner),
        _ => None,
    }
}

fn val_num(v: &Value) -> Option<f64> {
    match v {
        Value::I64(n) => Some(*n as f64),
        Value::U64(n) => Some(*n as f64),
        Value::I32(n) => Some(*n as f64),
        Value::U32(n) => Some(*n as f64),
        Value::F64(n) => Some(*n),
        Value::Value(inner) => val_num(inner),
        _ => None,
    }
}

/// -> (medya, artUrl). Err: D-Bus listesi alınamadı (bağlantı sorunu); Ok(null): oynatıcı yok.
fn read_media(conn: &Connection) -> Result<(Json, Option<String>), ()> {
    let cands = candidates(conn)?;
    let Some(name) = LAST_PLAYING.lock().ok().and_then(|mut l| choose(&cands, &mut l)) else {
        return Ok((Json::Null, None));
    };
    let Some(p) = player_proxy(conn, &name, "org.mpris.MediaPlayer2.Player") else { return Ok((Json::Null, None)) };
    let status: Option<String> = p.get_property("PlaybackStatus").ok();
    let meta: HashMap<String, OwnedValue> = p.get_property("Metadata").unwrap_or_default();
    let s = |k: &str| meta.get(k).and_then(|v| val_str(v)).filter(|x| !x.is_empty());
    let pos = p.get_property::<i64>("Position").ok().map(|us| r1(us as f64 / 1e6));
    let len = meta.get("mpris:length").and_then(|v| val_num(v)).filter(|l| *l > 0.0).map(|us| r1(us / 1e6));
    let ident: Option<String> = player_proxy(conn, &name, "org.mpris.MediaPlayer2")
        .and_then(|i| i.get_property::<String>("Identity").ok())
        // YouTube Music (pear-desktop) kimliği paket adı geliyor: okunur ada çevir.
        .map(|n| if n.contains("youtube-music") { "YouTube Music".into() } else { n });
    let vol = player_streams(conn, &name).first().and_then(|s| s.volume);
    let media = json!({
        "title": s("xesam:title"),
        "artist": s("xesam:artist"),
        "album": s("xesam:album"),
        "status": status,
        "pos": pos,
        "len": len,
        "player": ident,
        "vol": vol,
    });
    Ok((media, s("mpris:artUrl")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu() {
        let a = parse_cpu_line("cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 2 3").unwrap();
        assert_eq!(a, (1000, 800));
        let b = parse_cpu_line("cpu  150 0 150 750 150 0 0 0 0 0").unwrap();
        assert_eq!(cpu_percent(a, b), Some(50.0));
        assert_eq!(cpu_percent(a, a), None);
    }

    #[test]
    fn mem() {
        let s = "MemTotal:       16777216 kB\nMemFree: 1 kB\nMemAvailable:    8388608 kB\n";
        let (p, used, total) = parse_meminfo(s).unwrap();
        assert_eq!((p, used, total), (50.0, 8.0, 16.0));
    }

    #[test]
    fn artists() {
        assert_eq!(artists_join(&["A".into(), " ".into(), "B".into()]), "A, B");
        assert_eq!(artists_join(&[]), "");
    }

    #[test]
    fn net() {
        let route = "Iface\tDestination\tGateway\nwlan0\t00000000\t0102A8C0\nwlan0\t0002A8C0\t00000000\n";
        assert_eq!(default_iface(route).as_deref(), Some("wlan0"));
        let dev = "h1\nh2\n    lo: 5 0 0 0 0 0 0 0 7 0\n wlan0: 100 0 0 0 0 0 0 0 40 0\n eth0: 1 0 0 0 0 0 0 0 2 0\n";
        assert_eq!(parse_net_dev(dev, Some("wlan0")), Some((100, 40)));
        assert_eq!(parse_net_dev(dev, None), Some((101, 42)));
    }

    #[test]
    fn smi_and_choose() {
        assert_eq!(parse_smi("7, 45\n"), Some((7.0, 45.0)));
        assert_eq!(parse_smi("err"), None);
        let c = |v: &[(&str, &str)]| -> Vec<(String, String)> {
            v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
        };
        let mut last = None;
        assert_eq!(choose(&c(&[("a", "Paused"), ("b", "Playing")]), &mut last).as_deref(), Some("b"));
        assert_eq!(choose(&c(&[("a", "Paused"), ("b", "Paused")]), &mut last).as_deref(), Some("b"));
        assert_eq!(choose(&c(&[("a", "Paused")]), &mut last).as_deref(), Some("a"));
        assert_eq!(choose(&c(&[("a", "Stopped")]), &mut None), None);
    }

    #[test]
    fn sink_inputs_and_matching() {
        let json = br#"[
          {"index":112,"volume":{"front-left":{"value_percent":"65%"},"front-right":{"value_percent":"70%"}},
           "properties":{"application.process.id":"300","application.process.binary":"Discord"}},
          {"index":113,"volume":{"mono":{"value_percent":"130%"}},
           "properties":{"application.process.binary":"mpv"}}
        ]"#;
        let all = || parse_sink_inputs(json);
        assert_eq!(all()[0], SinkInput { index: 112, pid: Some(300), binary: Some("Discord".into()), volume: Some(65) });
        assert_eq!((all()[1].pid, all()[1].volume), (None, Some(100)));
        assert!(parse_sink_inputs(b"bozuk").is_empty());

        let ppid = |p| HashMap::from([(300, 200), (200, 100), (100, 1)]).get(&p).copied();
        let ids = |player, comm| {
            match_streams(all(), player, comm, ppid).iter().map(|s| s.index).collect::<Vec<_>>()
        };
        assert_eq!(ids(300, None), [112]); // kendisi
        assert_eq!(ids(100, Some("mpv")), [112]); // torun; PID eşleşince ada bakılmaz
        assert_eq!(ids(999, Some("mpv")), [113]); // yedek: süreç adı
        assert!(ids(999, None).is_empty());
        assert!(!descends(300, 1, ppid));
    }

    #[test]
    fn art_urls() {
        assert_eq!(file_path("file:///tmp/a%20b%C3%BC%zz%2"), Some("/tmp/a bü%zz%2".into()));
        assert_eq!(file_path("file://localhost/x"), Some("/x".into()));
        assert_eq!(file_path("https://x/y"), None);
        assert!(valid_art(b"\x89PNG..".to_vec()).is_some());
        assert!(valid_art(b"gizli".to_vec()).is_none());
    }

    #[test]
    #[ignore]
    fn live() {
        let mut c = Collector::new();
        c.collect();
        std::thread::sleep(Duration::from_secs(1));
        println!("{}", c.collect());
    }
}
