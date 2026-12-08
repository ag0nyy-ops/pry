# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
#
# Downloads the third-party runtime binaries pry needs into windows/vendor/.
# They are never committed to git; see windows/THIRD_PARTY.md for licenses.
#
#   libmpv-2.dll            LGPL libmpv (mpv -Dgpl=false)     } built by windows/deps/build.sh,
#   ffmpeg.exe, ffprobe.exe  LGPL ffmpeg without OpenH264      } published as a deps-* prerelease
#
# Both come pinned by SHA-256, so a release build gets exactly the binaries
# scripts/check-licenses.ps1 was run against. -MpvUrl / -FfmpegUrl (with their
# -*Sha256 pins) still override them, e.g. to try a newer deps build.

param(
    # windows/deps/TAG at the time the pins below were taken.
    [string]$DepsTag = "deps-win64-2026.12.07",
    # Full URLs override the defaults (an archive holding libmpv-2.dll, or
    # holding ffmpeg.exe and ffprobe.exe). Clear the matching hash when you do.
    [string]$MpvUrl = "",
    [string]$FfmpegUrl = "",
    [string]$MpvSha256 = "1f38db96fb3dbb5fe1dc43a80b6e7890ba2488c57a259c6b38f333e9e798cc1e",
    [string]$FfmpegSha256 = "6569f4e044939d58d0480ce9c4936940b000a99f5d462f9dfabc7f8233bc0054"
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

$deps = "https://github.com/ag0nyy-ops/pry/releases/download/$DepsTag"
if (-not $MpvUrl) { $MpvUrl = "$deps/libmpv-lgpl-win64.zip" }
if (-not $FfmpegUrl) { $FfmpegUrl = "$deps/ffmpeg-lgpl-win64.zip" }

function Expand-Any($archive, $dest) {
    New-Item -ItemType Directory -Force $dest | Out-Null
    if ($archive -like "*.zip") { Expand-Archive -Force $archive $dest }
    else { & (Join-Path $env:WINDIR "System32\tar.exe") -xf $archive -C $dest }  # bsdtar reads 7z
}

# libmpv, loaded at runtime (LGPL, so a user can swap in their own build).
if (-not (Test-Path (Join-Path $vendor "libmpv-2.dll"))) {
    $arc = Join-Path $dl ("mpv-" + [IO.Path]::GetFileName(([Uri]$MpvUrl).AbsolutePath))
    Get-File $MpvUrl $arc $MpvSha256
    $x = Join-Path $dl "mpv"
    Expand-Any $arc $x
    Copy-Item (Get-ChildItem $x -Recurse -Filter "libmpv-2.dll" | Select-Object -First 1).FullName $vendor
    foreach ($pair in @(@("LICENSE.LGPL.txt", "MPV-LICENSE.txt"), @("Copyright.txt", "MPV-COPYRIGHT.txt"), @("BUILDINFO.txt", "DEPS-BUILDINFO.txt"))) {
        $f = Get-ChildItem $x -Recurse -Filter $pair[0] | Select-Object -First 1
        if ($f) { Copy-Item $f.FullName (Join-Path $vendor $pair[1]) }
    }
}

# ffmpeg + ffprobe, LGPL build, run as separate processes.
if (-not (Test-Path (Join-Path $vendor "ffmpeg.exe"))) {
    $zip = Join-Path $dl ("ffmpeg-" + [IO.Path]::GetFileName(([Uri]$FfmpegUrl).AbsolutePath))
    Get-File $FfmpegUrl $zip $FfmpegSha256
    $x = Join-Path $dl "ffmpeg"
    Expand-Any $zip $x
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
