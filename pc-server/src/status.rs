//! PC durumu (işlemci, bellek, sıcaklık, ağ, GPU) ve çalan medya (MPRIS); saniyede bir
//! `FrameHub::publish_status` ile tablete gider. Mini oynatıcı komutları da buradan.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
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

/// Durum toplayıcı iş parçacığını başlatır.
pub fn spawn(hub: Arc<FrameHub>) {
    let _ = std::thread::Builder::new().name("status".into()).spawn(move || {
        let mut c = Collector::new();
        loop {
            hub.publish_status(c.collect().to_string());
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

// ---------------------------------------------------------------- toplayıcı

struct Collector {
    cpu_prev: Option<(u64, u64)>,
    net_prev: Option<(Instant, u64, u64)>,
    gpu: Option<(f64, f64)>,
    gpu_at: Option<Instant>,
    gpu_every: Duration,
    conn: Option<Connection>,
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
        let Some(conn) = &self.conn else { return Json::Null };
        match read_media(conn) {
            Ok(v) => v,
            Err(()) => {
                self.conn = None; // bağlantı kopmuş olabilir; sonraki turda yeniden kur
                Json::Null
            }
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

/// Err: D-Bus listesi alınamadı (bağlantı sorunu); Ok(null): oynatıcı yok.
fn read_media(conn: &Connection) -> Result<Json, ()> {
    let cands = candidates(conn)?;
    let Some(name) = LAST_PLAYING.lock().ok().and_then(|mut l| choose(&cands, &mut l)) else {
        return Ok(Json::Null);
    };
    let Some(p) = player_proxy(conn, &name, "org.mpris.MediaPlayer2.Player") else { return Ok(Json::Null) };
    let status: Option<String> = p.get_property("PlaybackStatus").ok();
    let meta: HashMap<String, OwnedValue> = p.get_property("Metadata").unwrap_or_default();
    let s = |k: &str| meta.get(k).and_then(|v| val_str(v)).filter(|x| !x.is_empty());
    let pos = p.get_property::<i64>("Position").ok().map(|us| r1(us as f64 / 1e6));
    let len = meta.get("mpris:length").and_then(|v| val_num(v)).filter(|l| *l > 0.0).map(|us| r1(us / 1e6));
    let ident: Option<String> = player_proxy(conn, &name, "org.mpris.MediaPlayer2")
        .and_then(|i| i.get_property::<String>("Identity").ok())
        // YouTube Music (pear-desktop) kimliği paket adı geliyor: okunur ada çevir.
        .map(|n| if n.contains("youtube-music") { "YouTube Music".into() } else { n });
    Ok(json!({
        "title": s("xesam:title"),
        "artist": s("xesam:artist"),
        "album": s("xesam:album"),
        "status": status,
        "pos": pos,
        "len": len,
        "player": ident,
    }))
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
    #[ignore]
    fn live() {
        let mut c = Collector::new();
        c.collect();
        std::thread::sleep(Duration::from_secs(1));
        println!("{}", c.collect());
    }
}
