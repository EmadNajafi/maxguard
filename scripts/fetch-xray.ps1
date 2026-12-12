# Downloads the official Xray-core Windows build into app/src-tauri/resources/
# and checks it against the SHA2-256 published next to the release.
$ErrorActionPreference = "Stop"
$version = "26.11.9"
$expected = "1262522266337b824f07beb8e1375786b437683b3890105469088f8e17e0a69d"
$url = "https://github.com/XTLS/Xray-core/releases/download/v$version/Xray-windows-64.zip"
$res = Join-Path $PSScriptRoot "..\app\src-tauri\resources"
$tmp = Join-Path $env:TEMP "pol-xray-dl"
New-Item -ItemType Directory -Force $tmp | Out-Null
Invoke-WebRequest $url -OutFile "$tmp\xray.zip"
$hash = (Get-FileHash "$tmp\xray.zip" -Algorithm SHA256).Hash.ToLower()
if ($hash -ne $expected) { throw "Xray zip checksum mismatch: $hash" }
Expand-Archive "$tmp\xray.zip" -DestinationPath "$tmp\x" -Force
Copy-Item "$tmp\x\xray.exe" $res -Force
Copy-Item "$tmp\x\LICENSE" (Join-Path $res "xray-LICENSE.txt") -Force
Write-Host "Xray $version -> $res"
