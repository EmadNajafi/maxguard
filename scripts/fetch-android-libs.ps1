# Puts the Android native files into the app's jniLibs folder (arm64):
#   libsingbox.so            the official sing-box Android build (a program, run by the app)
#   libxray.so               the official Xray-core Android build (a program, run by the app)
#   libhev-socks5-tunnel.so  hev-socks5-tunnel, built here with the NDK (the VPN tunnel)
# Downloads are checked against their SHA-256. Needs NDK_HOME (Android NDK r28+) and git.
$ErrorActionPreference = "Stop"
$singbox = "1.14.9"; $singboxSha = "b938e6e136bcf461d0c805a7f97499ee2cb19182df27d8f3af678a4601709b00"
$xray = "26.11.9"; $xraySha = "edcefc25b9b3195b11e18624c8269a969d6aabc39c6298a9a5ab29de15d46f3b"
$hevCommit = "74a76b9eca60f34b72f333f8664d353a0c9adf20"   # hev-socks5-tunnel 2.21.0 (MIT)

$out = Join-Path $PSScriptRoot "..\app\src-tauri\gen\android\app\src\main\jniLibs\arm64-v8a"
$tmp = Join-Path $env:TEMP "maxguard-android-libs"
New-Item -ItemType Directory -Force $out, $tmp | Out-Null

# Runs an external program; its progress output on stderr isn't an error here.
function Invoke-Tool([scriptblock]$cmd, $what) {
  $ErrorActionPreference = "Continue"
  & $cmd 2>&1 | ForEach-Object { "$_" } | Select-Object -Last 3 | Out-Null
  if ($LASTEXITCODE) { throw "$what failed" }
}

function Get-Checked($url, $file, $sha) {
  if (-not (Test-Path $file) -or (Get-FileHash $file -Algorithm SHA256).Hash.ToLower() -ne $sha) {
    & curl.exe -fsSL --retry 5 -o $file $url
    if ($LASTEXITCODE) { throw "download failed: $url" }
  }
  $h = (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
  if ($h -ne $sha) { throw "checksum mismatch for $(Split-Path $file -Leaf): $h" }
}

# sing-box
$name = "sing-box-$singbox-android-arm64"
Get-Checked "https://github.com/SagerNet/sing-box/releases/download/v$singbox/$name.tar.gz" "$tmp\$name.tar.gz" $singboxSha
& "$env:WINDIR\System32\tar.exe" -xzf "$tmp\$name.tar.gz" -C $tmp
Copy-Item "$tmp\$name\sing-box" "$out\libsingbox.so" -Force

# Xray
Get-Checked "https://github.com/XTLS/Xray-core/releases/download/v$xray/Xray-android-arm64-v8a.zip" "$tmp\xray.zip" $xraySha
New-Item -ItemType Directory -Force "$tmp\xray" | Out-Null
& "$env:WINDIR\System32\tar.exe" -xf "$tmp\xray.zip" -C "$tmp\xray"
Copy-Item "$tmp\xray\xray" "$out\libxray.so" -Force

# hev-socks5-tunnel, with its JNI methods registered on com.maxguard.vpn.TProxyService
if (-not $env:NDK_HOME) { throw "Set NDK_HOME to the Android NDK folder" }
$hev = "$tmp\hev-socks5-tunnel"
if (-not (Test-Path "$hev\.git")) { Invoke-Tool { git clone --recursive https://github.com/heiher/hev-socks5-tunnel $hev } "git clone" }
Invoke-Tool { git -C $hev fetch --quiet origin } "git fetch"
Invoke-Tool { git -C $hev checkout --quiet $hevCommit } "git checkout"
Invoke-Tool { git -C $hev submodule update --init --recursive --quiet } "git submodule"
Push-Location $hev
try {
  Invoke-Tool { & "$env:NDK_HOME\ndk-build.cmd" NDK_PROJECT_PATH=. APP_BUILD_SCRIPT=Android.mk NDK_APPLICATION_MK=Application.mk `
    APP_PLATFORM=android-24 APP_ABI=arm64-v8a "APP_CFLAGS=-O3 -DPKGNAME=com/maxguard/vpn -DCLSNAME=TProxyService" `
    "NDK_OUT=$tmp\hev-obj" "NDK_LIBS_OUT=$tmp\hev-libs" -j8 } "ndk-build"
} finally { Pop-Location }
Copy-Item "$tmp\hev-libs\arm64-v8a\libhev-socks5-tunnel.so" $out -Force

Get-ChildItem $out | ForEach-Object { "{0,-26} {1,12:N0}" -f $_.Name, $_.Length }
