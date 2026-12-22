# Downloads the PP-OCRv6 models (Apache-2.0, 31 MB) to %LOCALAPPDATA%\shutter\ocr.
# Without them the app reads text with the weaker OCR of Windows.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue' # the progress bar makes PowerShell 5.1 downloads very slow
$from = 'https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.9.2/onnx/PP-OCRv6'
$dir = Join-Path $env:LOCALAPPDATA 'shutter\ocr'
New-Item -ItemType Directory -Force $dir | Out-Null
$sha = @{
    det = '090f04abcd9d9a7498bc4ebf677e4cb9bdce1fe4197ddb7e529f1ef44e1ff94f'
    rec = '6f327246b50388f3c176ae304bd95767ea6dc0c9ae92153ef8cbe210b3c14884'
}
foreach ($n in 'det', 'rec') {
    $part = Join-Path $dir "$n.part"
    Invoke-WebRequest "$from/$n/PP-OCRv6_${n}_small.onnx" -OutFile $part
    if ((Get-FileHash $part -Algorithm SHA256).Hash -ne $sha[$n]) { Remove-Item $part; throw 'SHA-256 mismatch' }
    Move-Item -Force $part (Join-Path $dir "$n.onnx")
}
"OCR models ready: $dir"
