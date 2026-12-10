<#
.SYNOPSIS
  Windows'ta gerçek bir "sanal ikinci monitör" için açık kaynak Virtual Display Driver'ı kurar
  ve tablet boyutunda bir mod tanımlar. YÖNETİCİ olarak çalıştır.

.DESCRIPTION
  Windows, sürücü olmadan yazılımla monitör oluşturmaya izin vermez (spacedesk gibi programlar
  da kendi sürücülerini kurar). Bu betik şunları yapar:
    1. winget ile "VirtualDrivers.Virtual-Display-Driver" paketini kurar (imzalı sürücü;
       Windows bir sürücü onayı sorabilir).
    2. C:\VirtualDisplayDriver\vdd_settings.xml dosyasını yazar (eskisi .bak olarak saklanır):
       1 monitör, tablet boyutu + birkaç yaygın çözünürlük.
    3. Sürücüyü devre dışı bırakıp yeniden etkinleştirerek ayarı uygular.
  Sonra sunucuyu şöyle başlat:  pc-server-windows.exe --monitor virtual --size 1024x480

  Kaldırmak için: winget uninstall VirtualDrivers.Virtual-Display-Driver

.PARAMETER Width
  Tabletin görüntü genişliği (varsayılan 1024).
.PARAMETER Height
  Tabletin görüntü yüksekliği, tuş şeridi hariç (varsayılan 480; --size ile aynı olmalı).
#>
param(
    [int]$Width = 1024,
    [int]$Height = 480,
    [switch]$SkipInstall
)

$ErrorActionPreference = 'Stop'

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
    ).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    throw "Yönetici olarak çalıştır (PowerShell'e sağ tık -> Yönetici olarak çalıştır)."
}

if (-not $SkipInstall) {
    if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
        throw "winget bulunamadı. Sürücüyü elle kur: https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/latest ve betiği -SkipInstall ile yeniden çalıştır."
    }
    Write-Host "Virtual Display Driver kuruluyor (winget)..."
    winget install --id VirtualDrivers.Virtual-Display-Driver -e --accept-package-agreements --accept-source-agreements
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "winget çıkış kodu $LASTEXITCODE (zaten kurulu olabilir); devam ediliyor."
    }
}

$dir = 'C:\VirtualDisplayDriver'
$file = Join-Path $dir 'vdd_settings.xml'
if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir | Out-Null }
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

# Ayarı uygulamak için sürücüyü kapat/aç.
$dev = Get-PnpDevice -Class Display -ErrorAction SilentlyContinue |
    Where-Object { $_.FriendlyName -like '*Virtual Display*' }
if (-not $dev) {
    Write-Warning "Sürücü aygıtı bulunamadı. Bilgisayarı yeniden başlatıp 'pc-server-windows.exe --list-monitors' ile bağdaştırıcıları kontrol et."
    exit 1
}
$dev | Disable-PnpDevice -Confirm:$false
Start-Sleep -Seconds 2
$dev | Enable-PnpDevice -Confirm:$false
Start-Sleep -Seconds 3

Write-Host ""
Write-Host "Hazır. Sunucuyu başlat:"
Write-Host "  pc-server-windows.exe --monitor virtual --size ${Width}x${Height}"
Write-Host "Windows Görüntü Ayarları'nda yeni ekranı 'Bu ekranları genişlet' yapmayı unutma."
