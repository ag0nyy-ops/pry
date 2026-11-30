# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
#
# Opens every sample from make-samples.ps1 with `pry --bench` and records
# what pry actually did with it. Writes samples/formats.json and, with
# -UpdateReadme, rewrites the status table in windows/README.md.
#
# A format is "works" only when pry really played or displayed the sample.

param(
    [string]$Exe = "",
    [switch]$UpdateReadme
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
if (-not $Exe) { $Exe = Join-Path $root "target\release\pry.exe" }
$dir = Join-Path $root "samples\formats"

# Every extension from the spec, grouped, and the view that counts as working
# in this version. Anything else gets the fallback text or hex view.
$groups = [ordered]@{
    "Audio"            = @{ want = "audio"; ext = "ogg oga opus spx mka weba wma ape wv tta tak mpc ac3 eac3 dts dtshd amr ra dsf dff shn voc mod xm s3m it mp3 wav flac aac m4a m4b aif aiff caf au mid midi" }
    "Video"            = @{ want = "video"; ext = "mkv mk3d webm avi flv f4v wmv asf ogv ogm vob mpg mpeg m2v m2ts mts ts rm rmvb divx mxf nut ivf y4m dv wtv nsv amv mp4 m4v mov 3gp 3g2" }
    "Subtitles"        = @{ want = "text"; ext = "srt ass ssa vtt sub idx" }
    "Web"              = @{ want = "html"; ext = "html htm xhtml svg mhtml mht" }
    "Images"           = @{ want = "image"; ext = "png apng jpg jpeg jfif gif bmp dib tif tiff webp ico cur tga dds hdr exr qoi pbm pgm ppm pnm ff" }
    "Images (extra libraries)" = @{ want = "image"; ext = "avif heic heif jxl psd dng cr2 cr3 nef arw raf orf rw2" }
    "Archives"         = @{ want = "archive"; ext = "zip tar gz tgz bz2 tbz2 xz txz zst tzst 7z rar cab iso jar apk ipa cbz cbr cb7" }
    "Documents"        = @{ want = "document"; ext = "pdf doc docx xls xlsx ppt pptx odt ods odp rtf epub" }
    "Text and code"    = @{ want = "text"; ext = "txt md markdown log csv tsv json jsonl xml yaml yml toml ini cfg conf env plist rs swift py js mjs cjs ts tsx jsx css scss java kt c h cpp hpp cc cs go rb php pl lua r dart zig sh bash zsh ps1 bat cmd sql diff patch lock gitignore Dockerfile Makefile" }
    "3D"               = @{ want = "3d"; ext = "blend fbx gltf glb dae 3mf 3ds x3d wrl bvh abc usd usda usdc ply off obj stl usdz" }
    "2D art and renders" = @{ want = "art"; ext = "xcf kra ora aseprite ase clip procreate sketch psb ai svgz dpx cin sgi" }
    "Animation"        = @{ want = "animation"; ext = "lottie" }
    "Fallback"         = @{ want = "hex"; ext = "unknownbin" }
}
$later = @{}

function Find-Sample($ext, $group) {
    $names = @("sample.$ext", $ext, ".$ext")
    if ($group -eq "Video") { $names = @("video.$ext") + $names }
    foreach ($n in $names) {
        $p = Join-Path $dir $n
        if (Test-Path $p) { return $p }
    }
    return $null
}

$results = @()
foreach ($g in $groups.Keys) {
    $want = $groups[$g].want
    foreach ($ext in ($groups[$g].ext -split " ")) {
        $file = Find-Sample $ext $g
        $row = [ordered]@{ group = $g; ext = $ext; status = ""; reason = ""; window_ms = $null; first_audio_ms = $null; first_video_ms = $null }
        if (-not $file) {
            $row.status = "not supported"
            $row.reason = if ($later[$want]) { "no sample yet; viewer planned for $($later[$want])" } elseif ($want -in "audio", "video") { "no sample: the bundled ffmpeg can't write one" } else { "no sample here (making one needs the app that writes it)" }
            $results += $row; continue
        }
        $json = & $Exe --bench $file | Out-String
        try { $r = $json | ConvertFrom-Json } catch { $row.status = "not supported"; $row.reason = "pry gave no result"; $results += $row; continue }
        $row.window_ms = $r.window_ms; $row.first_audio_ms = $r.first_audio_ms; $row.first_video_ms = $r.first_video_ms
        $ok = switch ($want) {
            "audio" { $r.view -eq "audio" -and $r.first_audio_ms }
            "video" { $r.view -eq "video" -and $r.first_video_ms }
            "text"  { $r.view -eq "text" }
            "hex"   { $r.view -eq "hex" }
            "html"  { $r.view -eq "html" -and $r.marks.page_loaded }
            "image" { $r.view -eq "image" }
            "archive" { $r.view -eq "archive" }
            "3d" { $r.view -eq "3d" }
            "art" { $r.view -eq "image" -or ($r.view -eq "document" -and $r.marks.page_loaded) }
            "animation" { $r.view -eq "animation" -and $r.marks.page_loaded }
            "document" { $r.view -eq "pdf" -or ($r.view -eq "document" -and $r.marks.page_loaded) }
            default { $false }
        }
        if ($ok) {
            $row.status = "works"
            $row.reason = switch ($want) {
                "audio" { "plays, waveform; audio in $([math]::Round($r.first_audio_ms)) ms" }
                "video" { "plays; first frame in $([math]::Round($r.first_video_ms)) ms" }
                "text"  { "text view" }
                "hex"   { "hex view" }
                "html"  { "page view, scripts off; page ready at $([math]::Round($r.marks.page_loaded)) ms" }
                "image" { "image view ($($r.detail -replace '^\d+ x \d+ ',''))" }
                "archive" { "archive view ($($r.detail))" }
                "3d" { "3d view ($($r.detail))" }
                "art" { "image view ($($r.detail -replace '^\d+ x \d+ ',''))" }
                "animation" { "lottie, light player (no expressions)" }
                "document" { if ($r.view -eq "pdf") { "pdf, drawn by Windows ($($r.detail))" } else { "$($r.detail) as a page, scripts off" } }
            }
        } elseif ($r.view -eq "text" -or $r.view -eq "hex") {
            $row.status = "fallback only"
            $why = if ($r.detail) { $r.detail } elseif ($later[$want]) { "viewer planned for $($later[$want])" } else { "opened as $($r.view)" }
            $row.reason = "$($r.view) view: $why"
        } else {
            $row.status = "not supported"
            $row.reason = "opened as '$($r.view)', expected '$want'"
        }
        $results += $row
        Write-Host ("{0,-10} {1,-14} {2}" -f $ext, $row.status, $row.reason)
    }
}

$results | ConvertTo-Json -Depth 3 | Set-Content (Join-Path $root "samples\formats.json") -Encoding utf8

if ($UpdateReadme) {
    $lines = @()
    foreach ($g in $groups.Keys) {
        $lines += ""
        $lines += "**$g**"
        $lines += ""
        $lines += "| ext | status | why |"
        $lines += "| --- | --- | --- |"
        foreach ($r in $results | Where-Object { $_.group -eq $g }) {
            $lines += "| ``$($r.ext)`` | $($r.status) | $($r.reason -replace '\|', '/') |"
        }
    }
    $readme = Join-Path $root "README.md"
    $text = [IO.File]::ReadAllText($readme, [Text.Encoding]::UTF8)
    $start = "<!-- formats:start -->"; $end = "<!-- formats:end -->"
    $i = $text.IndexOf($start); $j = $text.IndexOf($end)
    if ($i -lt 0 -or $j -lt 0) { throw "README.md is missing the format markers" }
    $new = $text.Substring(0, $i + $start.Length) + "`n" + ($lines -join "`n") + "`n" + $text.Substring($j)
    [IO.File]::WriteAllText($readme, $new.Replace("`r`n", "`n"), (New-Object Text.UTF8Encoding $false))
}

$works = ($results | Where-Object status -eq "works").Count
Write-Host "$works works, $(($results | Where-Object status -eq 'fallback only').Count) fallback only, $(($results | Where-Object status -eq 'not supported').Count) not supported"
