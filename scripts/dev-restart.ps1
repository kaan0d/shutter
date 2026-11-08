# Stops the running dev app (and the WebView2 processes that keep its profile locked), builds, starts a new one.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Stop-Process -Name shutter -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 800
Get-CimInstance Win32_Process |
  Where-Object { $_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine -match 'kaan\.shutter|Local\\shutter' } |
  ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
Push-Location (Join-Path $root 'src-tauri')
cargo build
if ($LASTEXITCODE -ne 0) { Pop-Location; throw 'build failed' }
$p = Start-Process .\target\debug\shutter.exe -PassThru
Pop-Location
Start-Sleep 4
if ($p.HasExited) { throw "shutter exited with code $($p.ExitCode)" }
"shutter running, pid $($p.Id)"
