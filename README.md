# Tablet Ekran + Stream Deck (Linux ve Windows)

Eski Android tableti WiFi üzerinden bilgisayarın **ikinci monitörü** ve **Stream Deck** tuş paneli yapar.

```
pc-server/          Linux (KDE Plasma + Wayland) sunucusu — Rust: sanal monitör (portal) + PipeWire + JPEG + uinput
pc-server-windows/  Windows sunucusu — Rust: GDI ekran yakalama + JPEG + SendInput  (deneysel, aşağıya bak)
android-app/        Android istemci — Java, minSdk 16 (Android 4.1+), bağımlılıksız
```

Tablette: üstte PC ekranı (dokununca fare gibi çalışır), altta tuş şeridi.
Tuşlar sığmazsa iki yandaki oklarla sayfa sayfa kaydırılır; sayı sınırı yoktur.
İki sunucu da **aynı protokolü** konuşur; tablet uygulaması hangisine bağlandığını bilmez.

| | Linux sunucusu | Windows sunucusu |
|---|---|---|
| Gerçek ikinci monitör | Evet, kendiliğinden sanal monitör açar | Sanal ekran sürücüsü kurulursa evet (betik var), yoksa mevcut monitörü yansıtır |
| Ekran yakalama | PipeWire (portal) | GDI `BitBlt` + imleç çizimi |
| Dokunma / klavye | `/dev/uinput` | `SendInput` |
| Metin yazma | Pano (Klipper) + Ctrl+V | Doğrudan Unicode tuş vuruşu |
| Durum | Gerçek tablette test edildi | Gerçek Windows'ta (CI) kare/dokunma/komut doğrulandı; **gerçek tablette ve klavye/metin/medya tuşları denenmedi** |

---

## Linux (KDE Plasma + Wayland)

1. Sunucuyu başlat (ilk seferde Plasma onay penceresi çıkar, onayla):

   ```bash
   cd pc-server && cargo run --release
   # seçenekler: --size 1024x480  --quality 60  --port 5555
   ```

   `--size`: tabletin genişliği × (tablet yüksekliği − tuş şeridi ≈ 120 px). Sunucu çalıştığı
   sürece masaüstünde yeni bir ekran görünür; pencereleri ona sürükleyebilirsin.

   **Otomatik başlatma:** `~/.config/systemd/user/streamdeck-pc-server.service` dosyasını oluşturup
   (`ExecStart=` satırı derlenmiş `pc-server` yolunu göstersin; `After=`/`PartOf=`/`WantedBy=`
   `graphical-session.target` olsun) etkinleştir:

   ```bash
   systemctl --user enable --now streamdeck-pc-server
   systemctl --user status streamdeck-pc-server
   journalctl --user -u streamdeck-pc-server -f     # günlük (kare hızı, tuş basışları)
   systemctl --user restart streamdeck-pc-server    # yeniden derledikten sonra
   systemctl --user disable --now streamdeck-pc-server
   ```

2. Gereksinimler: KDE Plasma Wayland (`xdg-desktop-portal-kde`), PipeWire, `libturbojpeg`;
   `/dev/uinput` yazma izni (yoksa yalnızca ekran çalışır); `kscreen-doctor` (dokunma eşlemesi),
   Klipper ve `busctl` (metin yazma);
   `pactl` (uygulama sesi), `curl` (internetten gelen albüm kapağı).

3. Güvenlik duvarı (`ufw`) engelliyorsa: `sudo ufw allow 5555/tcp`

Tuş ayarı: `~/.config/streamdeck-android/buttons.json`

---

## Windows (deneysel)

> Bu sunucu Linux sürümünden sonra eklendi. GitHub Actions'ta gerçek bir Windows makinesinde
> (`windows-latest`) derlenir, birim testleri ve bir duman testi çalışır: ekran yakalama, JPEG,
> protokol, **dokunmanın doğru piksele düşmesi** (`SendInput`) ve komut tuşu doğrulanır.
> **Henüz denenmedi:** gerçek tabletle kullanım, klavye kısayolu / medya tuşu / metin yazma
> ve yüksek DPI düzenleri. Sorun bulursan issue aç.

**Sanal (gerçek ikinci) monitör:** Windows, bir sürücü olmadan yazılımla monitör oluşturmaya izin
vermez; spacedesk gibi programlar da bu yüzden kendi sürücülerini kurar. Burada açık kaynak,
imzalı [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver)
kullanılır. Yönetici PowerShell'de tek betik kurar ve tablet boyutunda bir mod tanımlar:

```powershell
.\scripts\windows\setup-virtual-display.ps1 -Width 1024 -Height 480
.\pc-server-windows.exe --monitor virtual --size 1024x480
```

Sunucu sanal monitörü kendisi bulur (Aygıt Yöneticisi'ndeki bağdaştırıcı adı "Virtual Display
Driver"), çözünürlüğünü tablet boyutuna ayarlar ve onu yakalar; pencereleri o ekrana
sürükleyebilirsin (Windows Görüntü Ayarları'nda "Bu ekranları genişlet"). Başka bir sanal ekran
sürücüsü kullanıyorsan `--monitor name:<bağdaştırıcı adından bir parça>` ver
(`--list-monitors` bağdaştırıcıları gösterir).
Sürücü kurmak istemezsen sunucu mevcut bir monitörü **yansıtır** (`--monitor N`; en büyük boyut
`--size` içine oran korunarak sığdırılır) ya da monitör girişine HDMI/DisplayPort "dummy plug" takabilirsin.

> GitHub Actions'ta gerçek bir Windows makinesinde şu zincir her değişiklikte denenir: betik
> sürücüyü kurar, sunucu sanal monitörü bulup 1024x480 yapar, kare yakalar, ana ekranın yanındaki
> bu monitörde dokunmayı doğru piksele eşler ve komut tuşunu çalıştırır. Betik iki dosya indirir
> (sürücü paketi: VirtualDrivers/Virtual-Display-Driver son sürüm; NefCon v1.14.0) ve Windows'un
> sürücü onayını sorar; sorulmasın istersen `-TrustPublisher` ver (imzacıyı makine genelinde güvenilir yapar).
> Eski ayar `C:\VirtualDisplayDriver\vdd_settings.xml.bak` olarak yedeklenir. Kaldırmak için:
> Aygıt Yöneticisi → Görüntü bağdaştırıcıları → Virtual Display Driver → Aygıtı kaldır.

### Kurulum

1. Derle (Rust gerekir: <https://rustup.rs>), veya GitHub Actions çıktısındaki `pc-server-windows.exe`'yi indir:

   ```powershell
   cd pc-server-windows
   cargo build --release
   # çıktı: target\release\pc-server-windows.exe
   ```

2. Monitörleri listele ve çalıştır:

   ```powershell
   .\pc-server-windows.exe --list-monitors
   .\pc-server-windows.exe --monitor 0 --size 1024x480
   ```

   Seçenekler: `--monitor N` (0 = birincil), `--size GENxYÜK` (varsayılan 1024x480),
   `--quality 60`, `--fps 30`, `--port 5555`, `--no-console`; `--monitor` ayrıca `virtual` veya `name:...` alır.
   Bağlı tablet yokken yakalama durur; ekran değişmiyorsa kare yeniden kodlanıp gönderilmez.

3. İlk çalıştırmada Windows Güvenlik Duvarı sorarsa **Özel ağlar**'a izin ver; ya da yönetici
   PowerShell'de:

   ```powershell
   netsh advfirewall firewall add rule name="Tablet Ekran" dir=in action=allow protocol=TCP localport=5555
   ```

4. **Otomatik başlatma** (oturum açınca, konsol penceresi olmadan):

   ```powershell
   schtasks /Create /TN "TabletEkran" /SC ONLOGON /RL LIMITED /TR "\"C:\yol\pc-server-windows.exe\" --no-console"
   # kaldırmak için: schtasks /Delete /TN "TabletEkran" /F
   ```

### Windows notları

- **Yönetici pencereler:** Windows (UIPI) normal bir programın yönetici olarak çalışan pencerelere
  tuş/fare göndermesini engeller. Oralarda çalışması için sunucuyu da yönetici olarak başlat.
- **Siyah görüntü:** GDI yakalama, tam ekran özel (exclusive) oyunları ve DRM korumalı videoyu
  siyah gösterebilir; kilit ekranında ve UAC penceresinde de kare alınamaz.
- **Parlaklık tuşları** Windows'ta sanal tuş olarak yoktur; çalışmaz.
- Komut tuşları `cmd /C` ile çalışır: `notepad`, `start https://kick.com`,
  `"C:\Program Files\App\app.exe" arg` gibi.
- `Win` tuşu `super` adıyla yazılır: `super+d`, `super+shift+s`.
- Tuş ayarı: `%APPDATA%\streamdeck-android\buttons.json`

---

## Android uygulaması (ortak)

```bash
cd android-app && ./gradlew assembleRelease
adb install -r app/build/outputs/apk/release/app-release.apk
```

Uygulamada PC'nin IP adresini yaz (Linux: `ip -4 addr show`, Windows: `ipconfig`), **Bağlan**'a bas.
Geri tuşu bağlantıyı kapatıp adres ekranına döner. PC ve tablet aynı WiFi ağında olmalı.

## Tuşlar

- **Bas:** tuşun eylemini PC'de çalıştırır.
- **Uzun bas:** düzenle / sil. **"+"** hücresi: yeni tuş.
- Eylem türleri: klavye kısayolu (`ctrl+shift+m`, `alt+tab`, `super+d`, `f5` ...), medya tuşu,
  komut/program (Linux: `konsole`, `firefox https://...`; Windows: `notepad`, `start https://...`),
  metin yaz (Türkçe karakterler dahil).
- Ayar PC'de saklanır (yukarıdaki yollar), elle de düzenlenebilir; tablet bağlanınca okunur.
  Aynı dosya biçimi iki sistemde de geçerlidir.

## Protokol

TCP, tek bağlantı. PC → tablet: `[tür: u8][uzunluk: u32 BE][veri]`
`1` JPEG kare, `2` canlı tut (her sn), `4` tuş ayarı (JSON),
`7` albüm kapağı (`id u32` + PNG/JPEG baytları; kapak yoksa `id = 0`, bayt yok; yalnızca Linux).
Tablet → PC: `3` kare işlendi (akış kontrolü: en fazla 4 işlenmemiş kare yolda),
`4` dokunma (`eylem u8, x u16, y u16`, 0..65535 — görüntünün sol-üstünden oransal),
`5` tuşa basıldı (`id u32`), `6` ayarı kaydet (`uzunluk u32` + JSON),
`7` kaydırma (`dx i16, dy i16`; 120 = bir tekerlek tıkı, `dy > 0` yukarı, `dx > 0` sağa).

`8` merhaba (`yetenek u8`, bit0 = H.264 çözebilir), `9` görüntü aç/kapat (`u8`),
`10` medya (`u8`: 0 önceki, 1 oynat/duraklat, 2 sonraki), `11` günlük (`u16` + metin),
`12` çalan uygulamanın sesi (`u8` yüzde, 0..100; yalnızca Linux, `pactl`).
PC → tablet ek türler: `5` H.264 kare (`bayrak u8` bit0 = anahtar kare + Annex B), `6` PC durumu (JSON).
Durumdaki `media` nesnesinde `art` (kapak kimliği ya da `null`) ve `vol` (uygulama sesi 0..100 ya da
`null`) alanları da vardır. Tuş ayarında isteğe bağlı `icon` (yerleşik simge adı) ve `image`
(base64 PNG/JPEG) alanları bulunabilir; ayarın tamamı en çok 2 MB.

Görüntü: tablet H.264 çözebiliyorsa (MediaCodec, donanım) Linux sunucusu H.264 gönderir
(openh264, ekran içeriği ayarı); yoksa JPEG. Windows sunucusu yalnızca JPEG gönderir.

Dokunma: tek parmak fare gibi çalışır (tıklama, sürükleme); **iki parmakla sürükleyince sayfa kayar**.

**Stream Deck modu:** tuş şeridinin solundaki «« düğmesi tam ekran tuş moduna geçer: büyük tuş
ızgarası, PC durumu (işlemci, sıcaklık, bellek, GPU, ağ; yalnızca Linux sunucusu) ve dokunmatik
mini oynatıcı (MPRIS ile çalan medya). Bu modda görüntü akışı durur. "Ekrana dön" ile geri dönülür.

Başka bir işletim sistemi (macOS vb.) için sunucu yazmak, bu protokolü konuşan bir program
yazmaktan ibarettir. `pc-server-windows` ağ ve ayar kodunu (`server.rs`, `hub.rs`, `config.rs`)
`pc-server/src` altından paylaşır; yalnızca yakalama, giriş ve eylemler platforma özeldir.
