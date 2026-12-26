<p align="center"><img src="assets/maxguard-icon.svg" width="128" alt="MaxGuard"></p>

# MaxGuard — کلاینت VPN ویندوز

اسم برنامه به افتخار «مکس» است. تا نسخهٔ ۱٫۱٫۱ اسمش «پل» (Pol) بود.

**دانلود:** فایل نصب آماده در بخش [Releases](../../releases/latest) است.

کلاینت VPN ویندوز با Tauri 2 (Rust و TypeScript) که هسته sing-box 1.14.9 را اجرا می‌کند و برای کانفیگ‌هایی که فقط Xray می‌فهمد (XHTTP، mKCP، VLESS Encryption، پین گواهی با `pcs`) هسته Xray-core 26.11.9 را پشت آن به کار می‌گیرد.

## امکانات

- پروتکل‌ها: VLESS (Reality، XHTTP، gRPC، WS و…)، VMess، Trojan، Shadowsocks، Hysteria2، TUIC و **SSH** (با رمز عبور یا کلید خصوصی)
- سابسکریپشن، افزودن از کلیپ‌بورد و QR، تست پینگ (میانهٔ سه نمونه) و اتصال به سریع‌ترین سرور
- **کیفیت زنده اتصال:** پینگ واقعی روی یک اتصال باز (هر ۲ ثانیه)، تأخیر درخواست تازه، و نوسان و درصد بستهٔ از دست رفته
- حالت پراکسی سیستم یا TUN، سایت‌های ایرانی مستقیم، TLS Fragment، DNS امن
- **اتصال دوبارهٔ خودکار** وقتی هسته ناگهان بسته شود؛ تا برگشتن آن، در حالت پراکسی (و اندروید) ترافیک مستقیم بیرون نمی‌رود
- **زبان فارسی و انگلیسی**: بار اول برنامه می‌پرسد (پیش‌فرض انگلیسی) و بعداً از تنظیمات عوض می‌شود
- **شش رنگ‌بندی:** گرافیت، شفق، غروب، اقیانوس، نئون و ابر (روشن)، به‌علاوهٔ «مثل ویندوز»
- **پرچم کشورها:** کنار سرورها، IP و در پنجرهٔ انتخاب کشور (پرچم‌های flag-icons، مجوز MIT)
- **اکستنشن کروم (و Edge و Brave):** وصل و قطع، تغییر سرور، پینگ واقعی روی آیکون، «فقط مرورگر از VPN رد شود» و انتخاب سایت‌هایی که بدون VPN باز شوند؛ از طریق خود برنامه کار می‌کند
- **به‌روزرسانی از داخل برنامه:** «تنظیمات › درباره»؛ فقط به‌روزرسانی‌های امضاشده با کلید MaxGuard نصب می‌شوند و برنامه بعد از نصب خودش باز می‌شود
- **ویرایش کانفیگ:** دکمهٔ «ویرایش» کنار هر سرور؛ برای SSH همان فرم اکانت، برای VLESS/VMess/Trojan/Shadowsocks/Hysteria2/TUIC فرم آدرس، رمز/UUID و پارامترها (SNI، Path، Reality و…) به‌همراه لینک کامل
- برای عوض کردن سرور حین اتصال، اول باید «قطع اتصال» زده شود

### اکانت SSH
در «سرورها» دکمه «اکانت SSH» را بزن و آدرس، پورت، نام کاربری و رمز (یا کلید خصوصی) را وارد کن. لینک `ssh://user:pass@host:22#name` هم پذیرفته می‌شود (کلید خصوصی با `?pk=<PEM کدشده>` و رمز کلید با `pkp`). فقط SSH ساده پشتیبانی می‌شود (نه SSH روی WebSocket/TLS یا Payload).

**UDP روی SSH (بازی و تماس صوتی/تصویری):** SSH خودش فقط TCP را رد می‌کند. اگر سرور [badvpn-udpgw](https://github.com/ambrop72/badvpn) دارد، پورتش را (معمولاً 7300، از فروشنده بپرس) در خانهٔ «پورت UDPGW» بنویس یا بعداً با دکمهٔ «ویرایش» کنار سرور عوض کن. در لینک: `?udpgw=7300`. برنامه UDP را در قالب پروتکل udpgw از داخل همان اتصال SSH به `127.0.0.1:<پورت>` روی سرور می‌فرستد (`app/src-tauri/src/udpgw.rs`).

**پینگ بازی موقع دانلود:** SSH همه‌چیز را از یک اتصال رد می‌کند و دانلود جلوی بسته‌های کوچک را می‌گیرد. در ویندوز و حالت TUN، برنامه یک اتصال SSH دوم برای UDP و DNS می‌سازد (`app/src-tauri/src/second.rs`). اگر اکانت فقط یک اتصال هم‌زمان قبول کند، همه‌چیز از همان یکی رد می‌شود.

## ساختار
- `app/src-tauri/src/links.rs`: تبدیل لینک‌های vless، vmess، trojan، ss، hy2، tuic و ssh به outbound
- `app/src-tauri/src/udpgw.rs`: پل UDP روی SSH با badvpn-udpgw
- `app/src-tauri/src/second.rs`: اتصال دوم SSH برای بازی، تماس و DNS
- `app/src-tauri/src/health.rs`: تشخیص اتصالی که بی‌صدا قطع شده
- `app/src-tauri/src/i18n.rs` و `app/src/i18n.ts`: پیام‌ها و متن‌های فارسی و انگلیسی
- `app/src-tauri/src/xray.rs`: تبدیل لینک‌ها به outbound و کانفیگ Xray (Xray با SOCKS محلی پشت sing-box اجرا می‌شود؛ TUN، مسیریابی و DNS همچنان با sing-box است)
- `app/src-tauri/src/config.rs`: ساخت کانفیگ sing-box (پراکسی سیستم یا TUN، ایران مستقیم، Fragment)
- `app/src-tauri/src/core.rs`: اجرای هسته داخل Job Object، Clash API برای آمار و پینگ
- `app/src-tauri/src/winsys.rs`: پراکسی سیستم، تشخیص دسترسی مدیر، اجرای مجدد با UAC
- `app/src-tauri/src/geo.rs`: تشخیص کشور سرور از اسم یا GeoIP
- `app/src-tauri/src/bridge.rs`: ارتباط با اکستنشن مرورگر (میزبان Native Messaging و کانال کنترل محلی با توکن)
- `extension/`: اکستنشن مرورگر (Manifest V3)
- `app/scripts/copy-flags.mjs`: کپی پرچم‌ها از `node_modules/flag-icons` به `app/public/flags` و `extension/flags` (قبل از `npm run dev` و `npm run build` خودکار اجرا می‌شود)
- `app/src/linkedit.ts`: تبدیل لینک به خانه‌های فرم ویرایش و برعکس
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

### انتشار نسخهٔ جدید (به‌روزرسانی خودکار)
1. شمارهٔ نسخه را در `app/src-tauri/tauri.conf.json`، `app/src-tauri/Cargo.toml` و `app/package.json` بالا ببر (هر انتشار شمارهٔ تازه می‌خواهد).
2. هنگام ساخت، کلید امضا را بده تا فایل `.sig` هم ساخته شود (کلید هرگز در گیت قرار نمی‌گیرد):
   ```powershell
   $env:TAURI_SIGNING_PRIVATE_KEY = Get-Content <مسیر کلید> -Raw
   $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ""
   npm run tauri build
   ```
3. فایل فید را بساز و همراه فایل نصبی در Release آپلود کن:
   ```powershell
   node scripts/latest-json.mjs <installer.exe> [notes.txt] > latest.json
   ```
4. همین کار را برای اندروید هم بکن (فایل APK با همان کلید امضا می‌شود) و `latest-android.json` را کنار APK آپلود کن:
   ```powershell
   npx tauri signer sign -f <مسیر کلید> -p "" <app.apk>
   node scripts/latest-json.mjs <app.apk> [notes.txt] > latest-android.json
   ```
برنامه فید را از `releases/latest/download/latest.json` (اندروید: `latest-android.json`) می‌خواند و امضا را با کلید عمومی داخل `tauri.conf.json` بررسی می‌کند. چون فقط آخرین Release خوانده می‌شود، هر انتشار باید هر دو فید را داشته باشد.

## اکستنشن مرورگر
اکستنشن خودش به سرور وصل نمی‌شود (مرورگر به اکستنشن اجازهٔ اتصال مستقیم TCP/UDP نمی‌دهد)؛ همه‌چیز از برنامه می‌گذرد:
- برنامه در هر اجرا خودش را برای Chrome، Edge، Brave و Chromium به‌عنوان میزبان `com.maxguard.app` ثبت می‌کند (فقط برای کاربر فعلی). فقط شناسهٔ اکستنشن MaxGuard اجازهٔ اجرای آن را دارد.
- مرورگر `MaxGuard.exe` را در حالت میزبان اجرا می‌کند و این پروسه پیام‌ها را با توکنی که فقط برنامه می‌نویسد به برنامهٔ در حال اجرا می‌رساند؛ سایت‌ها به آن دسترسی ندارند.
- اکستنشن آدرس و رمز سرورها را نمی‌بیند؛ فقط اسم، کشور و پینگ.
- «فقط مرورگر» و «سایت مستقیم» با تنظیم پراکسی خود مرورگر (PAC) انجام می‌شوند و فقط در حالت پراکسی (نه TUN) کار می‌کنند؛ بعد از قطع اتصال یا بسته شدن برنامه پاک می‌شوند.

پرچم‌های اکستنشن در گیت نیستند: قبل از «Load unpacked» از پوشهٔ گیت، یک بار `npm install` و `npm run build` را در `app` اجرا کن (فایل zip داخل Release آن‌ها را دارد).

نصب تا وقتی در Chrome Web Store نیست: فایل `MaxGuard-extension-*.zip` را از Release باز کن، در `chrome://extensions` «Developer mode» را روشن کن و «Load unpacked» را روی پوشه بزن. کلید `key` در `manifest.json` شناسه را ثابت نگه می‌دارد؛ نسخهٔ Web Store شناسهٔ دیگری می‌گیرد که باید به `EXTENSION_IDS` در `bridge.rs` اضافه شود.

## اندروید
همان برنامه و همان رابط کاربری، با ظاهر مخصوص گوشی. فعلاً فقط برای گوشی‌های ۶۴ بیتی (arm64)، اندروید ۷ به بالا.

ساختار:
- `MaxGuardVpnService` (Kotlin، در `gen/android/.../com/maxguard/vpn`) تونل VPN را باز می‌کند و آن را به hev-socks5-tunnel می‌دهد که همهٔ اتصال‌ها را به پورت SOCKS محلی sing-box می‌فرستد. ترافیک خود برنامه (و هسته‌ها) از VPN بیرون است.
- sing-box و Xray همان برنامه‌های رسمی اندروید هستند که با اسم `libsingbox.so` و `libxray.so` در پوشهٔ کتابخانه‌های برنامه قرار می‌گیرند (اندروید فقط از آن‌جا اجازهٔ اجرا می‌دهد).
- `app/src-tauri/src/android.rs`: ارتباط Rust با سرویس VPN. چیزهای مخصوص ویندوز (سینی، اکستنشن، پراکسی سیستم) در اندروید ساخته نمی‌شوند.
- `app/src-tauri/src/apkupdate.rs`: به‌روزرسانی اندروید. برنامه نسخهٔ جدید را خودش پیدا و دانلود می‌کند و امضایش را بررسی می‌کند؛ نصب را خود اندروید بعد از تأیید کاربر انجام می‌دهد. برای ساخت نسخهٔ آزمایشی با فید دیگر، هنگام ساخت `MAXGUARD_ANDROID_FEED` را بگذار (برای انتشار هرگز).

ساخت (نیاز به Android SDK و NDK r28، JDK 17+ و هدف Rust `aarch64-linux-android`):

```powershell
$env:NDK_HOME = "<مسیر NDK>"
./scripts/fetch-android-libs.ps1    # sing-box و Xray اندروید (با بررسی SHA256) و ساخت hev-socks5-tunnel
cd app
npm install
npx tauri android build --target aarch64 --apk
```

برای امضای نسخهٔ نهایی، `MAXGUARD_KEYSTORE` را مسیر یک فایل properties با `storeFile`، `keyAlias` و `password` بگذار. کلید هرگز در گیت قرار نمی‌گیرد و همهٔ نسخه‌ها باید با همان کلید امضا شوند، وگرنه روی نسخهٔ قبلی نصب نمی‌شوند. بدون آن، فقط نسخهٔ دیباگ (`--debug`) نصب‌شدنی است.

## تست‌ها
```powershell
cd app/src-tauri
cargo test --lib                                   # پارسر، sing-box check و xray run -test
cargo test --lib live_ -- --ignored --nocapture    # اتصال واقعی به سرور محلی
```

`live_xray` به یک سرور Xray محلی روی پورت‌های 23001 تا 23005 نیاز دارد که باید قبلش جدا اجرا شود (نمونه کانفیگ سرور: `scripts/xray-test-server.json`؛ آن را در `%TEMP%\pol-live-test` اجرا کنید، جایی که `live_all` گواهی تست را می‌نویسد).

## لوگو
فایل‌های لوگو در `assets/` با `node scripts/gen-logo.mjs` ساخته می‌شوند و آیکون‌های برنامه با `cd app && npx tauri icon ../assets/maxguard-icon.svg`.

آیکون اندروید دو لایه دارد (`assets/android-icon-bg.svg` و `assets/android-icon-fg.svg`). برای ساختش یک فایل manifest به `tauri icon` بده (`{"default": "<icon.png>", "android_bg": "<bg.svg>", "android_fg": "<fg.svg>", "android_fg_scale": 100}`) و پوشهٔ `android` خروجی را در `app/src-tauri/gen/android/app/src/main/res` کپی کن. فایل‌های `ic_launcher.png` و `ic_launcher_round.png` (برای اندروید ۷) را از خروجی همان `tauri icon ../assets/maxguard-icon.svg` بردار، چون از روی دو لایه بریده ساخته می‌شوند.

## به‌روزرسانی از «پل»
نصب MaxGuard برنامهٔ قدیمی «پل» را خودش حذف می‌کند. سرورها و تنظیمات سر جایشان می‌مانند، چون هر دو از یک پوشهٔ داده استفاده می‌کنند. اگر «اجرا با روشن شدن ویندوز» روشن بود، برای MaxGuard هم روشن می‌ماند.

## مجوزها
- کد این پروژه: GPL-3.0 (فایل `LICENSE`)
- sing-box: GPL-3.0
- Xray-core: MPL-2.0 (فایل `xray-LICENSE.txt` کنار برنامه)
- hev-socks5-tunnel (فقط اندروید): MIT
- DB-IP Lite: CC BY 4.0 (db-ip.com)
- Iran rules از Chocolate4U: GPL-3.0
- نقشه: Natural Earth (مالکیت عمومی)

## نصب و رفتار

- فایل نصب: `MaxGuard_<نسخه>_x64-setup.exe` از بخش Releases (بدون نیاز به دسترسی مدیر، برای کاربر فعلی نصب می‌شود). امضای دیجیتال ندارد، پس ویندوز ممکن است هشدار SmartScreen بدهد («More info» ← «Run anyway»).
- پورت پیش‌فرض پراکسی: `10820`. اگر برنامه دیگری آن را گرفته باشد، برای همان اتصال یک پورت آزاد انتخاب می‌شود.
- هنگام اتصال، تنظیمات پراکسی قبلی ویندوز ذخیره و بعد از قطع اتصال برگردانده می‌شود؛ اگر برنامه ناگهان بسته شود، در ورود بعدی به ویندوز یا اجرای بعدی برنامه برگردانده می‌شود.
