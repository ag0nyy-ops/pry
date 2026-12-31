# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
#
# Generates one small sample per format into windows/samples/ (git-ignored),
# using the ffmpeg from windows/vendor/ (run fetch-deps.ps1 first).
# Formats the bundled LGPL ffmpeg can't write are simply skipped; the format
# checker reports them as "no sample".

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$ff = Join-Path $root "vendor\ffmpeg.exe"
$out = Join-Path $root "samples\formats"
New-Item -ItemType Directory -Force $out | Out-Null

$a = @("-f", "lavfi", "-i", "sine=frequency=440:duration=4")
$v = @("-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25:duration=4")
$av = $v + @("-f", "lavfi", "-i", "sine=frequency=440:duration=4")
$pal = @("-f", "lavfi", "-i", "testsrc2=size=720x576:rate=25:duration=2", "-f", "lavfi", "-i", "sine=frequency=440:duration=2")
$qcif = @("-f", "lavfi", "-i", "testsrc2=size=176x144:rate=15:duration=4", "-f", "lavfi", "-i", "sine=frequency=440:duration=4")
$img = @("-f", "lavfi", "-i", "testsrc2=size=320x240:rate=1", "-frames:v", "1")

# H.264 samples use Windows' own Media Foundation encoder (h264_mf), the same
# one the converter uses. pry's ffmpeg must not need OpenH264 (see
# THIRD_PARTY.md), so when h264_mf isn't there (e.g. a runner without Media
# Foundation) the h264 containers get MPEG-4 Part 2 video instead.
$ErrorActionPreference = "Continue"
$encoders = (& $ff -hide_banner -encoders 2>$null) -join "`n"
$ErrorActionPreference = "Stop"
$h264 = if ($encoders -match '\bh264_mf\b') { @("-c:v", "h264_mf", "-pix_fmt", "nv12") } else { @("-c:v", "mpeg4") }

# extension -> ffmpeg arguments (inputs, codecs, format)
$media = [ordered]@{
    "ogg"  = $a + @("-c:a", "libvorbis")
    "oga"  = $a + @("-c:a", "flac", "-f", "oga")
    "opus" = $a + @("-c:a", "libopus")
    "mka"  = $a + @("-c:a", "libopus", "-f", "matroska")
    "weba" = $a + @("-c:a", "libopus", "-f", "webm")
    "wma"  = $a + @("-c:a", "wmav2", "-f", "asf")
    "wv"   = $a + @("-c:a", "wavpack")
    "tta"  = $a + @("-c:a", "tta")
    "ac3"  = $a + @("-c:a", "ac3")
    "eac3" = $a + @("-c:a", "eac3")
    "dts"  = $a + @("-ar", "48000", "-c:a", "dca", "-strict", "-2", "-f", "dts")
    "amr"  = $a + @("-ar", "8000", "-ac", "1", "-c:a", "libopencore_amrnb", "-b:a", "12.2k")
    "ra"   = $a + @("-ar", "8000", "-ac", "1", "-c:a", "real_144", "-f", "rm")
    "voc"  = $a + @("-c:a", "pcm_u8")
    "mp3"  = $a + @("-c:a", "libmp3lame")
    "wav"  = $a + @("-c:a", "pcm_s16le")
    "flac" = $a + @("-c:a", "flac")
    "aac"  = $a + @("-c:a", "aac", "-f", "adts")
    "m4a"  = $a + @("-c:a", "aac")
    "m4b"  = $a + @("-c:a", "aac", "-f", "ipod")
    "aif"  = $a + @("-c:a", "pcm_s16be", "-f", "aiff")
    "aiff" = $a + @("-c:a", "pcm_s16be")
    "caf"  = $a + @("-c:a", "alac")
    "au"   = $a + @("-c:a", "pcm_s16be")
    "mkv"  = $av + @("-c:v", "mpeg4", "-c:a", "libvorbis")
    "mk3d" = $av + @("-c:v", "mpeg4", "-c:a", "libvorbis", "-f", "matroska")
    "webm" = $av + @("-c:v", "libvpx-vp9", "-deadline", "realtime", "-c:a", "libopus")
    "avi"  = $av + @("-c:v", "mpeg4", "-c:a", "libmp3lame")
    "divx" = $av + @("-c:v", "mpeg4", "-vtag", "DIVX", "-c:a", "libmp3lame", "-f", "avi")
    "flv"  = $av + @("-c:v", "flv", "-c:a", "libmp3lame", "-ar", "44100")
    "f4v"  = $av + $h264 + @("-c:a", "aac", "-f", "f4v")
    "wmv"  = $av + @("-c:v", "wmv2", "-c:a", "wmav2", "-f", "asf")
    "asf"  = $av + @("-c:v", "wmv2", "-c:a", "wmav2")
    "ogv"  = $av + @("-c:v", "libtheora", "-c:a", "libvorbis")
    "vob"  = $pal + @("-c:v", "mpeg2video", "-c:a", "ac3", "-f", "vob")
    "mpg"  = $av + @("-c:v", "mpeg1video", "-c:a", "mp2", "-f", "mpeg")
    "mpeg" = $av + @("-c:v", "mpeg2video", "-c:a", "mp2", "-f", "vob")
    "m2v"  = $v + @("-c:v", "mpeg2video", "-f", "mpeg2video")
    "ts"   = $av + @("-c:v", "mpeg2video", "-c:a", "mp2", "-f", "mpegts")
    "m2ts" = $av + $h264 + @("-c:a", "ac3", "-f", "mpegts", "-mpegts_m2ts_mode", "1")
    "mts"  = $av + $h264 + @("-c:a", "ac3", "-f", "mpegts", "-mpegts_m2ts_mode", "1")
    "rm"   = $av + @("-c:v", "rv10", "-c:a", "real_144", "-ar", "8000", "-ac", "1")
    "rmvb" = $av + @("-c:v", "rv20", "-c:a", "real_144", "-ar", "8000", "-ac", "1", "-f", "rm")
    "mxf"  = $pal + @("-c:v", "mpeg2video", "-c:a", "pcm_s16le", "-ar", "48000")
    "nut"  = $av + @("-c:v", "ffv1", "-c:a", "flac")
    "ivf"  = $v + @("-c:v", "libvpx")
    "y4m"  = $v + @("-pix_fmt", "yuv420p")
    "dv"   = $pal + @("-c:v", "dvvideo", "-pix_fmt", "yuv420p", "-c:a", "pcm_s16le", "-ar", "48000", "-ac", "2")
    "wtv"  = $av + @("-c:v", "mpeg2video", "-c:a", "mp2")
    "amv"  = @("-f", "lavfi", "-i", "testsrc2=size=160x120:rate=16:duration=4", "-f", "lavfi", "-i", "sine=frequency=440:duration=4:sample_rate=22050", "-c:v", "amv", "-pix_fmt", "yuvj420p", "-c:a", "adpcm_ima_amv", "-ac", "1", "-block_size", "1378", "-strict", "-1")
    "mp4"  = $av + $h264 + @("-c:a", "aac")
    "m4v"  = $av + $h264 + @("-c:a", "aac", "-f", "mp4")
    "mov"  = $av + @("-c:v", "mpeg4", "-c:a", "aac")
    "3gp"  = $qcif + @("-c:v", "h263", "-c:a", "libopencore_amrnb", "-ar", "8000", "-ac", "1", "-b:a", "12.2k")
    "3g2"  = $qcif + @("-c:v", "h263", "-c:a", "aac", "-ar", "8000", "-ac", "1")
    # Images and 2D formats (v0.1 shows these as hex; previews land in v0.4).
    "png"  = $img
    "apng" = @("-f", "lavfi", "-i", "testsrc2=size=160x120:rate=5:duration=1", "-plays", "0", "-f", "apng")
    "jpg"  = $img
    "gif"  = @("-f", "lavfi", "-i", "testsrc2=size=160x120:rate=5:duration=1")
    "bmp"  = $img
    "tiff" = $img
    "webp" = $img + @("-c:v", "libwebp")
    "tga"  = $img
    "qoi"  = $img
    "pbm"  = $img
    "pgm"  = $img
    "ppm"  = $img
    "exr"  = $img + @("-pix_fmt", "gbrpf32le")
    "hdr"  = $img
    "sgi"  = $img
    "dpx"  = $img
    "jxl"  = $img + @("-c:v", "libjxl")
    "avif" = $img + @("-c:v", "libaom-av1", "-still-picture", "1")
}

foreach ($ext in $media.Keys) {
    # "ts" is both video and TypeScript; the video one gets its own name.
    $name = if ($ext -eq "ts") { "video.ts" } else { "sample.$ext" }
    $file = Join-Path $out $name
    if ((Test-Path $file) -and (Get-Item $file).Length -gt 0) { continue }
    $args2 = @("-v", "quiet", "-y") + $media[$ext] + @($file)
    # Windows PowerShell turns native stderr into errors; ffmpeg is quiet anyway.
    $ErrorActionPreference = "Continue"
    & $ff @args2 2>$null
    $ErrorActionPreference = "Stop"
    if ($LASTEXITCODE -ne 0) {
        Remove-Item $file -ErrorAction SilentlyContinue
        Write-Host "skip $ext (ffmpeg can't write it)"
    }
}

# A one-note MIDI file, written byte by byte.
$mid = [byte[]](0x4D,0x54,0x68,0x64,0,0,0,6,0,0,0,1,0,96, 0x4D,0x54,0x72,0x6B,0,0,0,12, 0,0x90,60,100, 0x60,0x80,60,0, 0,0xFF,0x2F,0)
[IO.File]::WriteAllBytes((Join-Path $out "sample.mid"), $mid)
[IO.File]::WriteAllBytes((Join-Path $out "sample.midi"), $mid)

# Archives: zip and tar exist on every Windows 11 box.
$tmp = Join-Path $out "_payload.txt"
Set-Content $tmp "hello from a sample archive" -Encoding ascii
foreach ($ext in "zip", "jar", "apk", "ipa", "cbz") {
    $z = Join-Path $out "sample.$ext"
    if (-not (Test-Path $z)) { Compress-Archive -Path $tmp -DestinationPath "$z.zip" -Force; Move-Item "$z.zip" $z -Force }
}
$tar = Join-Path $env:WINDIR "System32\tar.exe"  # bsdtar; Git's GNU tar can't do zstd or 7z
Push-Location $out
& $tar -cf sample.tar _payload.txt
& $tar -czf sample.tgz _payload.txt; Copy-Item sample.tgz sample.gz -Force
& $tar -cjf sample.tbz2 _payload.txt; Copy-Item sample.tbz2 sample.bz2 -Force
& $tar -cJf sample.txz _payload.txt; Copy-Item sample.txz sample.xz -Force
& $tar --zstd -cf sample.tzst _payload.txt; Copy-Item sample.tzst sample.zst -Force
& $tar --format 7zip -cf sample.7z _payload.txt
Pop-Location
Remove-Item $tmp

# Text and code: real content per extension, plus files with no extension.
$text = [ordered]@{
    "txt" = "plain text"; "md" = "# heading`n`nsome *markdown*"; "markdown" = "# heading"; "log" = "2026-01-01 12:00:00 INFO started"
    "csv" = "a,b,c`n1,2,3"; "tsv" = "a`tb`n1`t2"; "json" = '{"a": [1, 2, 3]}'; "jsonl" = "{""a"":1}`n{""a"":2}"
    "xml" = '<?xml version="1.0"?><root><a>1</a></root>'; "yaml" = "a: 1`nb: [2, 3]"; "yml" = "a: 1"; "toml" = "[a]`nb = 1"
    "ini" = "[a]`nb=1"; "cfg" = "a=1"; "conf" = "server { listen 80; }"; "env" = "KEY=value"
    "plist" = '<?xml version="1.0"?><plist version="1.0"><dict/></plist>'; "rs" = "fn main() {}"; "swift" = "print(1)"
    "py" = "print(1)"; "js" = "console.log(1)"; "mjs" = "export const a = 1"; "cjs" = "module.exports = 1"
    "ts" = "export const a: number = 1;`nfunction f(x: string) { return x }"; "tsx" = "export const A = () => <div/>"
    "jsx" = "const a = <div/>"; "css" = "a { color: white }"; "scss" = "a { b { color: white } }"; "java" = "class A {}"
    "kt" = "fun main() {}"; "c" = "int main(void) { return 0; }"; "h" = "#pragma once"; "cpp" = "int main() {}"; "hpp" = "#pragma once"
    "cc" = "int main() {}"; "cs" = "class A {}"; "go" = "package main"; "rb" = "puts 1"; "php" = "<?php echo 1;"
    "pl" = "print 1;"; "lua" = "print(1)"; "r" = "print(1)"; "dart" = "void main() {}"; "zig" = "pub fn main() void {}"
    "sh" = "#!/bin/sh`necho 1"; "bash" = "echo 1"; "zsh" = "echo 1"; "ps1" = "Write-Output 1"; "bat" = "@echo off"
    "cmd" = "@echo off"; "sql" = "select 1;"; "diff" = "--- a`n+++ b"; "patch" = "--- a`n+++ b"; "lock" = "# lockfile"
    "srt" = "1`n00:00:00,000 --> 00:00:01,000`nhi"; "ass" = "[Script Info]"; "ssa" = "[Script Info]"; "vtt" = "WEBVTT"
    "html" = "<!doctype html><p>hi</p>"; "htm" = "<p>hi</p>"; "xhtml" = "<html xmlns=""http://www.w3.org/1999/xhtml""/>"
    "svg" = '<svg xmlns="http://www.w3.org/2000/svg"/>'
}
foreach ($ext in $text.Keys) {
    Set-Content (Join-Path $out "sample.$ext") $text[$ext] -Encoding utf8
}
# Documents (v0.5): tiny hand-made files, no Office needed. doc, xls and ppt
# need Office to write, so they have no sample here.
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
function New-ZipSample($path, [hashtable]$parts, [string[]]$order) {
    if (Test-Path $path) { Remove-Item $path }
    $z = [System.IO.Compression.ZipFile]::Open($path, "Create")
    foreach ($name in $order) {
        $e = $z.CreateEntry($name, [System.IO.Compression.CompressionLevel]::Optimal)
        $w = New-Object System.IO.StreamWriter($e.Open(), (New-Object System.Text.UTF8Encoding $false)); $w.Write($parts[$name]); $w.Dispose()
    }
    $z.Dispose()
}
$pdfObjs = @("<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>", "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 150] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>", "<< /Length 38 >>`nstream`nBT /F1 18 Tf 20 70 Td (sample pdf) Tj ET`nendstream", "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
$pdf = "%PDF-1.4`n"; $offs = @(); for ($i = 0; $i -lt $pdfObjs.Count; $i++) { $offs += $pdf.Length; $pdf += "$($i + 1) 0 obj`n$($pdfObjs[$i])`nendobj`n" }
$x = $pdf.Length; $pdf += "xref`n0 $($pdfObjs.Count + 1)`n0000000000 65535 f `n"; foreach ($o in $offs) { $pdf += ("{0:D10} 00000 n `n" -f $o) }; $pdf += "trailer`n<< /Size $($pdfObjs.Count + 1) /Root 1 0 R >>`nstartxref`n$x`n%%EOF`n"
[IO.File]::WriteAllText((Join-Path $out "sample.pdf"), $pdf)
[IO.File]::WriteAllText((Join-Path $out "sample.rtf"), '{\rtf1\ansi Sample \b rtf\b0.\par}')
New-ZipSample (Join-Path $out "sample.docx") @{ "word/document.xml" = '<w:document xmlns:w="w"><w:body><w:p><w:r><w:t>sample docx</w:t></w:r></w:p></w:body></w:document>' } @("word/document.xml")
$ct = '<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>'
New-ZipSample (Join-Path $out "sample.xlsx") @{ "[Content_Types].xml" = $ct; "_rels/.rels" = '<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>'; "xl/workbook.xml" = '<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>'; "xl/_rels/workbook.xml.rels" = '<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>'; "xl/worksheets/sheet1.xml" = '<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>sample xlsx</t></is></c></row></sheetData></worksheet>' } @("[Content_Types].xml", "_rels/.rels", "xl/workbook.xml", "xl/_rels/workbook.xml.rels", "xl/worksheets/sheet1.xml")
New-ZipSample (Join-Path $out "sample.pptx") @{ "ppt/presentation.xml" = '<p:presentation xmlns:p="p"/>'; "ppt/slides/slide1.xml" = '<p:sld xmlns:p="p" xmlns:a="a"><a:p><a:r><a:t>sample pptx</a:t></a:r></a:p></p:sld>' } @("ppt/presentation.xml", "ppt/slides/slide1.xml")
foreach ($kind in @(@("odt", "text", '<office:text><text:p>sample odt</text:p></office:text>'), @("odp", "presentation", '<office:presentation><draw:page><draw:frame><draw:text-box><text:p>sample odp</text:p></draw:text-box></draw:frame></draw:page></office:presentation>'))) {
    New-ZipSample (Join-Path $out "sample.$($kind[0])") @{ "mimetype" = "application/vnd.oasis.opendocument.$($kind[1])"; "content.xml" = "<office:document-content xmlns:office=`"o`" xmlns:text=`"t`" xmlns:draw=`"d`"><office:body>$($kind[2])</office:body></office:document-content>" } @("mimetype", "content.xml")
}
$odsContent = '<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2"><office:body><office:spreadsheet><table:table table:name="Sheet1"><table:table-row><table:table-cell office:value-type="string"><text:p>sample ods</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>'
New-ZipSample (Join-Path $out "sample.ods") @{ "mimetype" = "application/vnd.oasis.opendocument.spreadsheet"; "content.xml" = $odsContent; "META-INF/manifest.xml" = '<?xml version="1.0"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>' } @("mimetype", "content.xml", "META-INF/manifest.xml")
New-ZipSample (Join-Path $out "sample.epub") @{ "mimetype" = "application/epub+zip"; "META-INF/container.xml" = '<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>'; "OEBPS/content.opf" = '<package><metadata><dc:title xmlns:dc="dc">Sample</dc:title></metadata><manifest><item id="c1" href="ch1.xhtml"/></manifest><spine><itemref idref="c1"/></spine></package>'; "OEBPS/ch1.xhtml" = '<html><body><p>sample epub</p></body></html>' } @("mimetype", "META-INF/container.xml", "OEBPS/content.opf", "OEBPS/ch1.xhtml")

# 3D (v0.6): a tetrahedron in each text format pry reads, plus gltf and 3mf.
$tv = "0 0 0", "1 0 0", "0 1 0", "0 0 1"; $tf = @(@(0, 2, 1), @(0, 1, 3), @(0, 3, 2), @(1, 2, 3))
[IO.File]::WriteAllText((Join-Path $out "sample.obj"), (($tv | ForEach-Object { "v $_" }) + ($tf | ForEach-Object { "f $($_[0] + 1) $($_[1] + 1) $($_[2] + 1)" }) -join "`n"))
[IO.File]::WriteAllText((Join-Path $out "sample.off"), ("OFF`n4 4 0`n" + ($tv -join "`n") + "`n" + (($tf | ForEach-Object { "3 $($_ -join ' ')" }) -join "`n")))
[IO.File]::WriteAllText((Join-Path $out "sample.ply"), ("ply`nformat ascii 1.0`nelement vertex 4`nproperty float x`nproperty float y`nproperty float z`nelement face 4`nproperty list uchar int vertex_indices`nend_header`n" + ($tv -join "`n") + "`n" + (($tf | ForEach-Object { "3 $($_ -join ' ')" }) -join "`n")))
$stl = "solid t`n"; foreach ($f in $tf) { $stl += "facet normal 0 0 0`nouter loop`n" + (($f | ForEach-Object { "vertex $($tv[$_])" }) -join "`n") + "`nendloop`nendfacet`n" }; [IO.File]::WriteAllText((Join-Path $out "sample.stl"), $stl + "endsolid t`n")
$gb = New-Object System.Collections.Generic.List[byte]; foreach ($v in $tv) { foreach ($c in ($v -split ' ')) { $gb.AddRange([BitConverter]::GetBytes([single]$c)) } }; foreach ($f in $tf) { foreach ($i in $f) { $gb.AddRange([BitConverter]::GetBytes([uint16]$i)) } }
$b64 = [Convert]::ToBase64String($gb.ToArray())
[IO.File]::WriteAllText((Join-Path $out "sample.gltf"), "{`"asset`":{`"version`":`"2.0`"},`"scene`":0,`"scenes`":[{`"nodes`":[0]}],`"nodes`":[{`"mesh`":0}],`"meshes`":[{`"primitives`":[{`"attributes`":{`"POSITION`":0},`"indices`":1}]}],`"buffers`":[{`"byteLength`":$($gb.Count),`"uri`":`"data:application/octet-stream;base64,$b64`"}],`"bufferViews`":[{`"buffer`":0,`"byteOffset`":0,`"byteLength`":48},{`"buffer`":0,`"byteOffset`":48,`"byteLength`":24}],`"accessors`":[{`"bufferView`":0,`"componentType`":5126,`"count`":4,`"type`":`"VEC3`",`"min`":[0,0,0],`"max`":[1,1,1]},{`"bufferView`":1,`"componentType`":5123,`"count`":12,`"type`":`"SCALAR`"}]}")
$model = '<model><resources><object id="1"><mesh><vertices>' + (($tv | ForEach-Object { $p = $_ -split ' '; "<vertex x=""$($p[0])"" y=""$($p[1])"" z=""$($p[2])""/>" }) -join '') + '</vertices><triangles>' + (($tf | ForEach-Object { "<triangle v1=""$($_[0])"" v2=""$($_[1])"" v3=""$($_[2])""/>" }) -join '') + '</triangles></mesh></object></resources></model>'
New-ZipSample (Join-Path $out "sample.3mf") @{ "3D/3dmodel.model" = $model } @("3D/3dmodel.model")
# Lottie (v0.6): a dotLottie zip with one small animation, a sliding square.
New-ZipSample (Join-Path $out "sample.lottie") @{ "manifest.json" = '{"animations":[{"id":"slide"}]}'; "animations/slide.json" = '{"v":"5.7.4","fr":30,"ip":0,"op":60,"w":400,"h":200,"nm":"slide","ddd":0,"assets":[],"layers":[{"ddd":0,"ind":1,"ty":4,"nm":"box","sr":1,"ks":{"o":{"a":0,"k":100},"r":{"a":0,"k":0},"p":{"a":1,"k":[{"t":0,"s":[60,100,0],"e":[340,100,0],"i":{"x":[0.5],"y":[1]},"o":{"x":[0.5],"y":[0]}},{"t":60,"s":[340,100,0]}]},"a":{"a":0,"k":[0,0,0]},"s":{"a":0,"k":[100,100,100]}},"ao":0,"shapes":[{"ty":"rc","d":1,"s":{"a":0,"k":[80,80]},"p":{"a":0,"k":[0,0]},"r":{"a":0,"k":0},"nm":"r"},{"ty":"fl","c":{"a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"r":1,"nm":"f"}],"ip":0,"op":60,"st":0,"bm":0}]}' } @("manifest.json", "animations/slide.json")

# MHTML: a page and its stylesheet in one file, as browsers save them.
$mht = "MIME-Version: 1.0`r`nContent-Type: multipart/related; boundary=""b""`r`n`r`n--b`r`nContent-Type: text/html`r`nContent-Location: https://example.com/`r`n`r`n<link rel=stylesheet href=""https://example.com/s.css""><p>hi</p>`r`n--b`r`nContent-Type: text/css`r`nContent-Location: https://example.com/s.css`r`n`r`np{font-weight:700}`r`n--b--`r`n"
foreach ($ext in "mht", "mhtml") { [IO.File]::WriteAllText((Join-Path $out "sample.$ext"), $mht) }
foreach ($name in "Dockerfile", "Makefile", ".gitignore") {
    Set-Content (Join-Path $out $name) "# $name" -Encoding utf8
}
# An unknown binary.
$bytes = New-Object byte[] 65536; (New-Object Random 7).NextBytes($bytes)
[IO.File]::WriteAllBytes((Join-Path $out "sample.unknownbin"), $bytes)

Write-Host "$((Get-ChildItem $out -File).Count) samples in $out"
