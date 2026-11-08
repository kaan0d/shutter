# Downloads the pinned LGPL ffmpeg build (has libopenh264) to %LOCALAPPDATA%\shutter\ffmpeg\ffmpeg.exe.
$ErrorActionPreference = 'Stop'
$url = 'https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-10-20-13-08/ffmpeg-n8.1.3-18-g46d899d7a0-win64-lgpl-8.1.zip'
$sha = '26634a5e06429c4f51ed08ba518923f928c5e4a49ed0ee62f701e035227b91a7'
$dir = Join-Path $env:LOCALAPPDATA 'shutter\ffmpeg'
New-Item -ItemType Directory -Force $dir | Out-Null
$zip = Join-Path $env:TEMP 'shutter-ffmpeg.zip'
Invoke-WebRequest $url -OutFile $zip
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $sha.ToUpper()) { Remove-Item $zip; throw 'SHA-256 mismatch' }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$z = [IO.Compression.ZipFile]::OpenRead($zip)
$e = $z.Entries | Where-Object { $_.FullName -like '*/bin/ffmpeg.exe' } | Select-Object -First 1
[IO.Compression.ZipFileExtensions]::ExtractToFile($e, (Join-Path $dir 'ffmpeg.exe'), $true)
$z.Dispose(); Remove-Item $zip
"ffmpeg ready: $dir\ffmpeg.exe"
