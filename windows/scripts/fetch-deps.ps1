# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
#
# Downloads the third-party runtime binaries pry needs into windows/vendor/.
# They are never committed to git; see windows/THIRD_PARTY.md for licenses.
#
#   libmpv-2.dll  from shinchiro/mpv-winbuild-cmake (mpv-dev 7z)
#   ffmpeg.exe, ffprobe.exe  from BtbN/FFmpeg-Builds (LGPL static build)

param(
    [string]$MpvTag = "20261111",
    [string]$MpvAsset = "mpv-dev-x86_64-20261111-git-bcde6b93cc.7z",
    # BtbN's "latest" release only keeps the current branch builds (n9.0 was
    # dropped for n9.1), so this name moves on with ffmpeg releases.
    [string]$FfmpegAsset = "ffmpeg-n9.1-latest-win64-lgpl-9.1.zip"
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$root = Split-Path -Parent $PSScriptRoot
$vendor = Join-Path $root "vendor"
$dl = Join-Path $vendor "_download"
New-Item -ItemType Directory -Force $vendor, $dl | Out-Null

function Get-File($url, $out) {
    if (-not (Test-Path $out)) {
        Write-Host "fetch $url"
        Invoke-WebRequest -Uri $url -OutFile $out -UseBasicParsing
    }
    $hash = (Get-FileHash $out -Algorithm SHA256).Hash.ToLower()
    Write-Host "sha256 $hash  $(Split-Path -Leaf $out)"
}

# libmpv. Windows 11's tar.exe is bsdtar/libarchive and reads 7z.
if (-not (Test-Path (Join-Path $vendor "libmpv-2.dll"))) {
    $mpv7z = Join-Path $dl $MpvAsset
    Get-File "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/$MpvTag/$MpvAsset" $mpv7z
    $x = Join-Path $dl "mpv"
    New-Item -ItemType Directory -Force $x | Out-Null
    & (Join-Path $env:WINDIR "System32\tar.exe") -xf $mpv7z -C $x
    Copy-Item (Get-ChildItem $x -Recurse -Filter "libmpv-2.dll" | Select-Object -First 1).FullName $vendor
}

# ffmpeg + ffprobe, LGPL build, run as separate processes.
if (-not (Test-Path (Join-Path $vendor "ffmpeg.exe"))) {
    $zip = Join-Path $dl $FfmpegAsset
    Get-File "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/$FfmpegAsset" $zip
    $x = Join-Path $dl "ffmpeg"
    Expand-Archive -Force $zip $x
    foreach ($exe in "ffmpeg.exe", "ffprobe.exe") {
        Copy-Item (Get-ChildItem $x -Recurse -Filter $exe | Select-Object -First 1).FullName $vendor
    }
    $lic = Get-ChildItem $x -Recurse -Filter "LICENSE.txt" | Select-Object -First 1
    if ($lic) { Copy-Item $lic.FullName (Join-Path $vendor "FFMPEG-LICENSE.txt") }
}

# lottie-web "light" player for Lottie animations (v0.6). The light build has
# no expression support (no eval, no new Function), so an animation file is
# only ever data. Pinned version and SHA-256: a different file fails here.
$lottie = Join-Path $vendor "lottie_light.min.js"
if (-not (Test-Path $lottie)) {
    Invoke-WebRequest -UseBasicParsing "https://cdnjs.cloudflare.com/ajax/libs/lottie-web/5.12.2/lottie_light.min.js" -OutFile $lottie
    Invoke-WebRequest -UseBasicParsing "https://raw.githubusercontent.com/airbnb/lottie-web/v5.12.2/LICENSE.md" -OutFile (Join-Path $vendor "LOTTIE-LICENSE.txt")
}
$want = "23cd2c01be3d4da8bb664645d03afaff40879c62dc5f8dfe075ab3aa35c108f3"
$got = (Get-FileHash $lottie -Algorithm SHA256).Hash.ToLower()
if ($got -ne $want) { Remove-Item $lottie; throw "lottie_light.min.js hash $got isn't the pinned $want" }
Write-Host "sha256 $got  lottie_light.min.js (pinned)"

Get-ChildItem $vendor -File | ForEach-Object { Write-Host "ok $($_.Name) $([math]::Round($_.Length / 1MB, 1)) MB" }
