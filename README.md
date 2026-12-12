# پل (Pol) — کلاینت VPN ویندوز

**دانلود:** فایل نصب آماده در بخش [Releases](../../releases/latest) است.

کلاینت VPN ویندوز با Tauri 2 (Rust و TypeScript) که هسته sing-box 1.14.9 را اجرا می‌کند و برای کانفیگ‌هایی که فقط Xray می‌فهمد (XHTTP، mKCP، VLESS Encryption، پین گواهی با `pcs`) هسته Xray-core 26.11.9 را پشت آن به کار می‌گیرد.

## ساختار
- `app/src-tauri/src/links.rs`: تبدیل لینک‌های vless، vmess، trojan، ss، hy2 و tuic به outbound
- `app/src-tauri/src/xray.rs`: تبدیل لینک‌ها به outbound و کانفیگ Xray (Xray با SOCKS محلی پشت sing-box اجرا می‌شود؛ TUN، مسیریابی و DNS همچنان با sing-box است)
- `app/src-tauri/src/config.rs`: ساخت کانفیگ sing-box (پراکسی سیستم یا TUN، ایران مستقیم، Fragment)
- `app/src-tauri/src/core.rs`: اجرای هسته داخل Job Object، Clash API برای آمار و پینگ
- `app/src-tauri/src/winsys.rs`: پراکسی سیستم، تشخیص دسترسی مدیر، اجرای مجدد با UAC
- `app/src-tauri/src/geo.rs`: تشخیص کشور سرور از اسم یا GeoIP
- `app/src/main.ts`: رابط کاربری (نقشه، سرورها، تنظیمات، گزارش)
- `app/scripts/gen-land.mjs`: ساخت نقاط نقشه از Natural Earth

## ساخت
مسیر پوشه پروژه طولانی است و لینکر MSVC با مسیر طولانی خطا می‌دهد، پس خروجی کامپایل باید در یک مسیر کوتاه ساخته شود:

```powershell
./scripts/fetch-sing-box.ps1        # دانلود هسته رسمی sing-box (به‌خاطر حجم ۸۰ مگابایتی در گیت نیست)
./scripts/fetch-xray.ps1            # دانلود هسته رسمی Xray-core و بررسی SHA256 آن
$env:CARGO_TARGET_DIR = "$env:TEMP\pol-target"
cd app
npm install
npm run tauri build
```

فایل نصبی در `%TEMP%\pol-target\release\bundle\nsis\` ساخته می‌شود.

## تست‌ها
```powershell
cd app/src-tauri
cargo test --lib                                   # پارسر، sing-box check و xray run -test
cargo test --lib live_ -- --ignored --nocapture    # اتصال واقعی به سرور محلی
```

`live_xray` به یک سرور Xray محلی روی پورت‌های 23001 تا 23005 نیاز دارد که باید قبلش جدا اجرا شود (نمونه کانفیگ سرور: `scripts/xray-test-server.json`؛ آن را در `%TEMP%\pol-live-test` اجرا کنید، جایی که `live_all` گواهی تست را می‌نویسد).

## مجوزها
- کد این پروژه: GPL-3.0 (فایل `LICENSE`)
- sing-box: GPL-3.0
- Xray-core: MPL-2.0 (فایل `xray-LICENSE.txt` کنار برنامه)
- DB-IP Lite: CC BY 4.0 (db-ip.com)
- Iran rules از Chocolate4U: GPL-3.0
- نقشه: Natural Earth (مالکیت عمومی)

## نصب و رفتار

- فایل نصب: `Pol_<نسخه>_x64-setup.exe` از بخش Releases (بدون نیاز به دسترسی مدیر، برای کاربر فعلی نصب می‌شود). امضای دیجیتال ندارد، پس ویندوز ممکن است هشدار SmartScreen بدهد («More info» ← «Run anyway»).
- پورت پیش‌فرض پراکسی: `10820`. اگر برنامه دیگری آن را گرفته باشد، برای همان اتصال یک پورت آزاد انتخاب می‌شود.
- هنگام اتصال، تنظیمات پراکسی قبلی ویندوز ذخیره و بعد از قطع اتصال برگردانده می‌شود؛ اگر برنامه ناگهان بسته شود، در ورود بعدی به ویندوز یا اجرای بعدی برنامه برگردانده می‌شود.
