# Builds the app and packs it into one setup file: setup\target\release\shutter-setup.exe
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
foreach ($part in 'src-tauri', 'setup') {
    Push-Location (Join-Path $root $part)
    try { cargo build --release; if ($LASTEXITCODE) { throw "$part did not build" } } finally { Pop-Location }
}
$f = Get-Item (Join-Path $root 'setup\target\release\shutter-setup.exe')
'{0}  {1:n1} MB' -f $f.FullName, ($f.Length / 1MB)
