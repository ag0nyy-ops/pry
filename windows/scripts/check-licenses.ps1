# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
#
# Release gate for the third-party binaries in windows/vendor/.
# Fails (exit 1) when a binary would make a release zip something pry can't
# ship as-is. With -WarnOnly it prints the same findings as CI warnings and
# exits 0, so the everyday build keeps working while the dev binaries are
# still the GPL / OpenH264 ones. See THIRD_PARTY.md, "License notes".
#
#   libmpv-2.dll   must be an LGPL build (mpv configured with -Dgpl=false)
#   ffmpeg.exe     must not be --enable-gpl, --enable-nonfree, or carry
#                  --enable-libopenh264 (pry encodes H.264 with h264_mf)
#   ffprobe.exe    same build as ffmpeg.exe
#   license files  the texts a release zip has to carry must be present

param([switch]$WarnOnly)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$vendor = Join-Path $root "vendor"
$problems = New-Object System.Collections.Generic.List[string]

function Problem($msg) {
    $problems.Add($msg)
    if ($WarnOnly) { Write-Host "::warning::license: $msg" } else { Write-Host "::error::license: $msg" }
}

# libmpv: mpv embeds its own configure options as a plain string (the
# "mpv-configuration" property). An LGPL build has gpl=false in it.
$mpv = Join-Path $vendor "libmpv-2.dll"
if (Test-Path $mpv) {
    $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($mpv))
    if ($text -notmatch 'gpl=false') {
        Problem "libmpv-2.dll is a GPL build (no gpl=false in its configuration). Use an LGPL libmpv for a release."
    } else {
        Write-Host "ok libmpv-2.dll is an LGPL build"
    }
} else {
    Problem "libmpv-2.dll is missing; run fetch-deps.ps1"
}

foreach ($exe in "ffmpeg.exe", "ffprobe.exe") {
    $path = Join-Path $vendor $exe
    if (-not (Test-Path $path)) { Problem "$exe is missing; run fetch-deps.ps1"; continue }
    $ErrorActionPreference = "Continue"
    $conf = (& $path -hide_banner -buildconf 2>&1) -join " "
    $ErrorActionPreference = "Stop"
    $bad = @()
    foreach ($flag in "--enable-gpl", "--enable-nonfree", "--enable-libopenh264") {
        if ($conf -match [regex]::Escape($flag)) { $bad += $flag }
    }
    if ($bad) { Problem "$exe is built with $($bad -join ', ')" } else { Write-Host "ok $exe has no gpl, nonfree or openh264" }
}

# Texts the release zip must carry next to the binaries.
foreach ($f in "FFMPEG-LICENSE.txt", "LOTTIE-LICENSE.txt", "SOURCES.txt") {
    if (-not (Test-Path (Join-Path $vendor $f))) { Problem "vendor\$f is missing; run fetch-deps.ps1" }
}

if ($problems.Count -eq 0) { Write-Host "license check passed"; exit 0 }
Write-Host "$($problems.Count) license problem(s)"
if ($WarnOnly) { exit 0 } else { exit 1 }
