# Tablet Ekran + Stream Deck (Linux / KDE Plasma)

Eski Android tableti WiFi üzerinden bilgisayarın **ikinci monitörü** ve **Stream Deck** tuş paneli yapar.

> **Yalnızca Linux (KDE Plasma + Wayland) için.** PC tarafı xdg-desktop-portal sanal monitörü,
> PipeWire, `/dev/uinput` ve KDE araçlarına (`kscreen-doctor`, Klipper) dayanır; **Windows ve
> macOS'ta çalışmaz**. Android uygulaması ise genel amaçlıdır; başka bir işletim sistemi için
> yalnızca PC sunucusunun yeniden yazılması gerekir (protokol aşağıda).

```
pc-server/    Rust: KDE sanal monitör (portal) + PipeWire + JPEG + TCP sunucu + uinput (dokunma, klavye)
android-app/  Java, minSdk 16 (Android 4.1+), bağımlılıksız
```

Tablette: üstte PC'nin sanal monitörü (dokununca fare gibi çalışır), altta tuş şeridi.
Tuşlar sığmazsa iki yandaki oklarla sayfa sayfa kaydırılır; sayı sınırı yoktur.

## Çalıştırma

1. PC'de sunucuyu başlat (ilk seferde Plasma onay penceresi çıkar, onayla):

   ```bash
   cd pc-server && cargo run --release
   # seçenekler: --size 1024x480  --quality 60  --port 5555
   ```

   `--size`: tabletin genişliği × (tablet yüksekliği − tuş şeridi ≈ 120 px). Sunucu çalıştığı
   sürece masaüstünde yeni bir ekran görünür; pencereleri ona sürükleyebilirsin.

   **Otomatik başlatma:** sunucu `~/.config/systemd/user/streamdeck-pc-server.service`
   servisiyle masaüstü oturumu açılınca kendiliğinden başlar.

   ```bash
   systemctl --user status streamdeck-pc-server     # durum
   journalctl --user -u streamdeck-pc-server -f     # günlük (kare hızı, tuş basışları)
   systemctl --user restart streamdeck-pc-server    # yeniden derledikten sonra
   systemctl --user disable --now streamdeck-pc-server   # otomatik başlatmayı kapat
   ```

2. Tablete APK'yı kur:

   ```bash
   cd android-app && ./gradlew assembleRelease
   adb install -r app/build/outputs/apk/release/app-release.apk
   ```

3. Uygulamada PC'nin IP adresini yaz (`ip -4 addr show wlan0`), **Bağlan**'a bas.
   Geri tuşu bağlantıyı kapatıp adres ekranına döner.

## Tuşlar

- **Bas:** tuşun eylemini PC'de çalıştırır.
- **Uzun bas:** düzenle / sil. **"+"** hücresi: yeni tuş.
- Eylem türleri: klavye kısayolu (`ctrl+shift+m`, `alt+tab`, `super+d`, `f5` ...), medya tuşu,
  komut/program (`konsole`, `firefox https://...`), metin yaz (panoya koyup yapıştırır; Türkçe
  karakterler dahil, eski pano içeriği geri konur).
- Ayar PC'de saklanır: `~/.config/streamdeck-android/buttons.json` (elle de düzenlenebilir;
  tablet bağlanınca okunur).

## Gereksinimler (PC)

- KDE Plasma Wayland (sanal monitör için `xdg-desktop-portal-kde`), PipeWire, `libturbojpeg`.
- `/dev/uinput` yazma izni (dokunma ve klavye için). Yoksa yalnızca ekran çalışır.
- `kscreen-doctor` (dokunma eşlemesi), Klipper ve `busctl` (metin yazma).

## Bağlanamazsa

Güvenlik duvarı (`ufw`) 5555 portunu engelliyor olabilir:

```bash
sudo ufw allow 5555/tcp
```

PC ve tablet aynı WiFi ağında olmalı.

## Protokol

TCP, tek bağlantı. PC → tablet: `[tür: u8][uzunluk: u32 BE][veri]`
`1` JPEG kare, `2` canlı tut (her sn), `4` tuş ayarı (JSON).
Tablet → PC: `3` kare işlendi (akış kontrolü: en fazla 4 işlenmemiş kare yolda),
`4` dokunma (`eylem u8, x u16, y u16`, 0..65535), `5` tuşa basıldı (`id u32`),
`6` ayarı kaydet (`uzunluk u32` + JSON).
