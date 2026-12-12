# Downloads the official sing-box Windows core into app/src-tauri/resources/
$ErrorActionPreference = "Stop"
$version = "1.14.9"
$name = "sing-box-$version-windows-amd64"
$url = "https://github.com/SagerNet/sing-box/releases/download/v$version/$name.zip"
$res = Join-Path $PSScriptRoot "..\app\src-tauri\resources"
$tmp = Join-Path $env:TEMP "pol-sing-box-dl"
New-Item -ItemType Directory -Force $tmp | Out-Null
Invoke-WebRequest $url -OutFile "$tmp\sb.zip"
Expand-Archive "$tmp\sb.zip" -DestinationPath $tmp -Force
Copy-Item "$tmp\$name\sing-box.exe" $res -Force
Copy-Item "$tmp\$name\LICENSE" (Join-Path $res "sing-box-LICENSE.txt") -Force
Write-Host "sing-box $version -> $res"
