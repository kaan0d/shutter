# Downloads the pinned LGPL ffmpeg build (has libopenh264) to %LOCALAPPDATA%\shutter\ffmpeg\ffmpeg.exe.
# Pin only month-end builds: BtbN deletes the other daily ones after about two weeks.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue' # the progress bar makes PowerShell 5.1 downloads very slow
$url = 'https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-10-31-12-59/ffmpeg-n8.1.3-27-g8dca1586f4-win64-lgpl-8.1.zip'
$sha = 'd4c2a42673917b4a97104a3e9f082729a9730796b98664e37c0b7eba6c6c613d'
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
