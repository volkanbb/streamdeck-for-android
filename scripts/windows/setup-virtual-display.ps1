<#
.SYNOPSIS
  Windows'ta gerçek bir "sanal ikinci monitör" için açık kaynak Virtual Display Driver'ı kurar
  ve tablet boyutunda bir mod tanımlar. YÖNETİCİ olarak çalıştır.

.DESCRIPTION
  Windows, sürücü olmadan yazılımla monitör oluşturmaya izin vermez (spacedesk gibi programlar
  da kendi sürücülerini kurar). Bu betik şunları yapar:
    1. GitHub'daki son sürümden "VirtualDisplayDriver-x64.Driver.Only.zip" dosyasını indirir
       (https://github.com/VirtualDrivers/Virtual-Display-Driver) ve NefCon aracını indirir
       (https://github.com/nefarius/nefcon); sürücüyü NefCon ile "Root\MttVDD" olarak kurar.
       Windows normalde bir "sürücü yazılımını yüklemek ister misiniz?" onayı sorar; onayla.
    2. C:\VirtualDisplayDriver\vdd_settings.xml dosyasını yazar (eskisi .bak olarak saklanır):
       1 monitör, tablet boyutu + birkaç yaygın çözünürlük.
    3. Sürücüyü devre dışı bırakıp yeniden etkinleştirerek ayarı uygular.
  Sonra sunucuyu şöyle başlat:  pc-server-windows.exe --monitor virtual --size 1024x480

  Kaldırmak için: Aygıt Yöneticisi -> Görüntü bağdaştırıcıları -> Virtual Display Driver ->
  Aygıtı kaldır (sürücü yazılımını da sil).

.PARAMETER Width
  Tabletin görüntü genişliği (varsayılan 1024).
.PARAMETER Height
  Tabletin görüntü yüksekliği, tuş şeridi hariç (varsayılan 480; --size ile aynı olmalı).
.PARAMETER TrustPublisher
  Sürücü imzacısının sertifikasını "Güvenilen Yayımcılar"a ekler; böylece Windows onay sormaz.
  Makine genelinde güven verdiği için yalnızca sürücü kaynağına güveniyorsan kullan.
.PARAMETER SkipInstall
  Sürücü zaten kuruluysa yalnızca ayarı yaz ve sürücüyü yeniden başlat.
#>
param(
    [int]$Width = 1024,
    [int]$Height = 480,
    [switch]$TrustPublisher,
    [switch]$SkipInstall
)

$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
    ).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    throw "Yönetici olarak çalıştır (PowerShell'e sağ tık -> Yönetici olarak çalıştır)."
}

function Get-VddDevice {
    Get-PnpDevice -ErrorAction SilentlyContinue |
        Where-Object { $_.HardwareID -contains 'Root\MttVDD' -or $_.FriendlyName -like '*Virtual Display Driver*' }
}

$dir = 'C:\VirtualDisplayDriver'

if (-not $SkipInstall -and -not (Get-VddDevice)) {
    $tmp = Join-Path $env:TEMP 'VDDInstall'
    Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Path $tmp -Force | Out-Null

    # --- sürücü paketi (son sürüm) ---
    Write-Host "Son Virtual Display Driver sürümü aranıyor..."
    $rel = Invoke-RestMethod -UseBasicParsing 'https://api.github.com/repos/VirtualDrivers/Virtual-Display-Driver/releases/latest'
    $asset = $rel.assets | Where-Object { $_.name -like '*x64*Driver*Only*.zip' } | Select-Object -First 1
    if (-not $asset) { throw "Sürüm $($rel.tag_name) içinde x64 'Driver Only' paketi bulunamadı." }
    Write-Host "İndiriliyor: $($asset.browser_download_url)"
    $drvZip = Join-Path $tmp 'driver.zip'
    Invoke-WebRequest -UseBasicParsing -Uri $asset.browser_download_url -OutFile $drvZip
    Expand-Archive -Path $drvZip -DestinationPath (Join-Path $tmp 'drv') -Force

    $inf = Get-ChildItem -Path (Join-Path $tmp 'drv') -Recurse -Filter 'MttVDD.inf' | Select-Object -First 1
    if (-not $inf) { throw "Pakette MttVDD.inf bulunamadı." }
    $cat = Get-ChildItem -Path $inf.DirectoryName -Filter '*.cat' | Select-Object -First 1

    # Sürücü klasörü C:\VirtualDisplayDriver altında olmalı (ayar dosyası da burada).
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
    Copy-Item -Path (Join-Path $inf.DirectoryName '*') -Destination $dir -Recurse -Force
    $infPath = Join-Path $dir 'MttVDD.inf'

    # --- isteğe bağlı: imzacıya güven ---
    if ($TrustPublisher -and $cat) {
        Write-Host "Sürücü imzacı sertifikaları 'Güvenilen Yayımcılar'a ekleniyor..."
        $certs = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2Collection
        $certs.Import([IO.File]::ReadAllBytes($cat.FullName))
        foreach ($c in $certs) {
            $f = Join-Path $tmp "$($c.Thumbprint).cer"
            [IO.File]::WriteAllBytes($f, $c.Export([Security.Cryptography.X509Certificates.X509ContentType]::Cert))
            Import-Certificate -FilePath $f -CertStoreLocation 'Cert:\LocalMachine\TrustedPublisher' | Out-Null
        }
    }

    # --- NefCon (aygıt düğümü oluşturup sürücüyü kurar) ---
    $nefUrl = 'https://github.com/nefarius/nefcon/releases/download/v1.14.0/nefcon_v1.14.0.zip'
    Write-Host "İndiriliyor: $nefUrl"
    $nefZip = Join-Path $tmp 'nefcon.zip'
    Invoke-WebRequest -UseBasicParsing -Uri $nefUrl -OutFile $nefZip
    Expand-Archive -Path $nefZip -DestinationPath (Join-Path $tmp 'nef') -Force
    $nef = Join-Path $tmp 'nef\x64\nefconw.exe'
    if (-not (Test-Path $nef)) { throw "nefconw.exe bulunamadı." }

    Write-Host "Sürücü kuruluyor (Windows onay penceresi çıkabilir)..."
    # nefconw.exe pencere uygulaması: çıkış kodu $LASTEXITCODE'ye düşmez; sonucu aygıttan doğrula.
    Start-Process -FilePath $nef -ArgumentList @('install', "`"$infPath`"", 'Root\MttVDD') -Wait -NoNewWindow
    Start-Sleep -Seconds 8
    if (-not (Get-VddDevice)) { throw "Sürücü kurulamadı (aygıt görünmüyor). Onay penceresini reddettiysen yeniden çalıştır." }
    Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}

# --- ayar dosyası ---
if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir | Out-Null }
$file = Join-Path $dir 'vdd_settings.xml'
if (Test-Path $file) {
    Copy-Item $file "$file.bak" -Force
    Write-Host "Eski ayar yedeklendi: $file.bak"
}

# Tablet boyutu + yaygın çözünürlükler (tekrarları ayıkla).
$modes = @(@($Width, $Height), @(1024, 552), @(1024, 600), @(1280, 720), @(1920, 1080)) |
    Sort-Object { "$($_[0])x$($_[1])" } -Unique
$res = ($modes | ForEach-Object {
        "        <resolution><width>$($_[0])</width><height>$($_[1])</height><refresh_rate>60</refresh_rate></resolution>"
    }) -join "`n"

$xml = @"
<?xml version='1.0' encoding='utf-8'?>
<vdd_settings>
    <monitors>
        <count>1</count>
    </monitors>
    <global>
        <g_refresh_rate>60</g_refresh_rate>
    </global>
    <resolutions>
$res
    </resolutions>
    <options>
        <HardwareCursor>true</HardwareCursor>
        <logging>false</logging>
    </options>
</vdd_settings>
"@
Set-Content -Path $file -Value $xml -Encoding UTF8
Write-Host "Ayar yazıldı: $file ($Width x $Height dahil)"

# --- ayarı uygula: sürücüyü kapat/aç ---
$dev = Get-VddDevice
if (-not $dev) {
    Write-Warning "Sürücü aygıtı bulunamadı. Bilgisayarı yeniden başlatıp 'pc-server-windows.exe --list-monitors' ile bağdaştırıcıları kontrol et."
    exit 1
}
$dev | Disable-PnpDevice -Confirm:$false
Start-Sleep -Seconds 2
$dev | Enable-PnpDevice -Confirm:$false
Start-Sleep -Seconds 4

Write-Host ""
Write-Host "Hazır. Sunucuyu başlat:"
Write-Host "  pc-server-windows.exe --monitor virtual --size ${Width}x${Height}"
Write-Host "Windows Görüntü Ayarları'nda yeni ekranı 'Bu ekranları genişlet' yapmayı unutma."
