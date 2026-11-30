# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
#
# Downloads the third-party runtime binaries pry needs into windows/vendor/.
# They are never committed to git; see windows/THIRD_PARTY.md for licenses.
#
#   libmpv-2.dll  from shinchiro/mpv-winbuild-cmake (mpv-dev 7z)
#   ffmpeg.exe, ffprobe.exe  from BtbN/FFmpeg-Builds (LGPL static build)
#
# The defaults are fine for development but NOT for a release: that libmpv is
# a GPL build and that ffmpeg has OpenH264 compiled in. A release build passes
# -MpvUrl / -FfmpegUrl pointing at an LGPL libmpv and an ffmpeg built without
# OpenH264, with -MpvSha256 / -FfmpegSha256 pins, and then must pass
# scripts/check-licenses.ps1. See THIRD_PARTY.md, "License notes".

param(
    [string]$MpvTag = "20261111",
    [string]$MpvAsset = "mpv-dev-x86_64-20261111-git-bcde6b93cc.7z",
    [string]$FfmpegTag = "latest",
    # BtbN's "latest" release only keeps the current branch builds (n9.0 was
    # dropped for n9.1), so this name moves on with ffmpeg releases.
    [string]$FfmpegAsset = "ffmpeg-n9.1-latest-win64-lgpl-9.1.zip",
    # Full URLs override the tag/asset pairs above (an .7z/.zip holding
    # libmpv-2.dll, or holding ffmpeg.exe and ffprobe.exe).
    [string]$MpvUrl = "",
    [string]$FfmpegUrl = "",
    # Optional SHA-256 pins. When set, a download with another hash fails.
    [string]$MpvSha256 = "",
    [string]$FfmpegSha256 = ""
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$root = Split-Path -Parent $PSScriptRoot
$vendor = Join-Path $root "vendor"
$dl = Join-Path $vendor "_download"
New-Item -ItemType Directory -Force $vendor, $dl | Out-Null

function Get-File($url, $out, $want = "") {
    if (-not (Test-Path $out)) {
        Write-Host "fetch $url"
        Invoke-WebRequest -Uri $url -OutFile $out -UseBasicParsing
    }
    $hash = (Get-FileHash $out -Algorithm SHA256).Hash.ToLower()
    Write-Host "sha256 $hash  $(Split-Path -Leaf $out)"
    if ($want -and $hash -ne $want.ToLower()) { Remove-Item $out; throw "$(Split-Path -Leaf $out) hash $hash isn't the pinned $want" }
}

if (-not $MpvUrl) { $MpvUrl = "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/$MpvTag/$MpvAsset" }
if (-not $FfmpegUrl) { $FfmpegUrl = "https://github.com/BtbN/FFmpeg-Builds/releases/download/$FfmpegTag/$FfmpegAsset" }

# libmpv. Windows 11's tar.exe is bsdtar/libarchive and reads 7z.
if (-not (Test-Path (Join-Path $vendor "libmpv-2.dll"))) {
    $mpv7z = Join-Path $dl ([IO.Path]::GetFileName(([Uri]$MpvUrl).AbsolutePath))
    Get-File $MpvUrl $mpv7z $MpvSha256
    $x = Join-Path $dl "mpv"
    New-Item -ItemType Directory -Force $x | Out-Null
    & (Join-Path $env:WINDIR "System32\tar.exe") -xf $mpv7z -C $x
    Copy-Item (Get-ChildItem $x -Recurse -Filter "libmpv-2.dll" | Select-Object -First 1).FullName $vendor
}

# ffmpeg + ffprobe, LGPL build, run as separate processes.
if (-not (Test-Path (Join-Path $vendor "ffmpeg.exe"))) {
    $zip = Join-Path $dl ([IO.Path]::GetFileName(([Uri]$FfmpegUrl).AbsolutePath))
    Get-File $FfmpegUrl $zip $FfmpegSha256
    $x = Join-Path $dl "ffmpeg"
    New-Item -ItemType Directory -Force $x | Out-Null
    if ($zip -like "*.zip") { Expand-Archive -Force $zip $x } else { & (Join-Path $env:WINDIR "System32\tar.exe") -xf $zip -C $x }
    foreach ($exe in "ffmpeg.exe", "ffprobe.exe") {
        Copy-Item (Get-ChildItem $x -Recurse -Filter $exe | Select-Object -First 1).FullName $vendor
    }
    $lic = Get-ChildItem $x -Recurse -Filter "LICENSE.txt" | Select-Object -First 1
    if ($lic) { Copy-Item $lic.FullName (Join-Path $vendor "FFMPEG-LICENSE.txt") }
    # Record where these came from, for the release notices.
    Set-Content (Join-Path $vendor "SOURCES.txt") "libmpv: $MpvUrl`nffmpeg: $FfmpegUrl" -Encoding utf8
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
