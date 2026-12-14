// UI text in Persian and English. `t("key", { n: 3 })` fills {n}.
export type Lang = "fa" | "en";

const D = {
  "nav.home": ["خانه", "Home"],
  "nav.servers": ["سرورها", "Servers"],
  "nav.settings": ["تنظیمات", "Settings"],
  "nav.logs": ["گزارش", "Logs"],
  "map.aria": ["نقشه سرورها", "Server map"],
  "map.servers": ["{n} سرور", "{n} servers"],
  "map.you": ["شما", "You"],

  "btn.connect": ["اتصال", "Connect"],
  "btn.disconnect": ["قطع اتصال", "Disconnect"],
  "btn.cancel": ["لغو", "Cancel"],
  "btn.close": ["بستن", "Close"],
  "btn.save": ["ذخیره", "Save"],
  "btn.dismiss": ["انصراف", "Cancel"],
  "btn.delete": ["حذف", "Delete"],

  "status.off": ["محافظت نشده", "Not protected"],
  "status.connected": ["متصل", "Connected"],
  "status.connectedTo": ["متصل به {c}", "Connected to {c}"],
  "status.connecting": ["در حال اتصال…", "Connecting…"],
  "status.reaching": ["برقراری ارتباط با {n}", "Reaching {n}"],
  "status.failed": ["اتصال برقرار نشد", "Couldn't connect"],
  "status.selected": ["سرور انتخابی: {n}", "Selected server: {n}"],
  "status.pick": ["یک سرور انتخاب کن", "Pick a server"],
  "status.addFirst": ["از بخش «سرورها» کانفیگ یا لینک سابسکریپشن اضافه کن", "Add a config or subscription link in Servers"],
  "mode.tun": ["حالت TUN", "TUN mode"],
  "mode.proxy": ["پراکسی سیستم", "System proxy"],
  "ip.exit": ["IP خروجی", "Exit IP"],
  "ip.yours": ["IP شما", "Your IP"],
  "ip.checking": ["در حال بررسی IP خروجی…", "Checking exit IP…"],
  "chips.testing": ["در حال تست…", "Testing…"],
  "switch.locked": ["برای تغییر سرور اول «قطع اتصال» را بزن", "Disconnect first to switch servers"],
  "chips.best": ["اتصال به سریع‌ترین", "Connect to fastest"],
  "delay.invalid": ["نامعتبر", "Invalid"],
  "q.good": ["اتصال پایدار", "Stable connection"],
  "q.fair": ["اتصال کمی ناپایدار", "Slightly unstable"],
  "q.bad": ["اتصال ناپایدار", "Unstable connection"],
  "q.measuring": ["در حال سنجش کیفیت…", "Measuring quality…"],
  "q.detail": ["نوسان {j} · از دست رفته {l}٪", "jitter {j} · loss {l}%"],
  "stat.ping": ["پینگ واقعی: زمان رفت‌وبرگشت روی یک اتصال باز (همان چیزی که در بازی و تماس حس می‌شود)", "Real ping: round trip over an open connection (what games and calls feel)"],
  "stat.pingOff": ["پینگ تست آخر این سرور (با ساخت اتصال جدید)", "This server's last test result (new connection)"],
  "stat.delay": ["تأخیر یک درخواست تازه، با زمان ساختن اتصال (هر ۱۰ ثانیه)", "Delay of a new request, connection setup included (every 10 s)"],
  "q.tip": ["پینگ واقعی هر ۲ ثانیه روی همین اتصال اندازه گرفته می‌شود (یک دقیقهٔ اخیر)", "Real ping measured every 2 seconds over this connection (last minute)"],
  "delay.down": ["قطع", "Down"],
  "country.unknown": ["نامشخص", "Unknown"],

  "admin.title": ["حالت TUN دسترسی مدیر لازم دارد", "TUN mode needs administrator rights"],
  "admin.text": [
    "برای اینکه همه برنامه‌های ویندوز از VPN رد شوند، برنامه باید با دسترسی Administrator اجرا شود. یا می‌توانی حالت «پراکسی سیستم» را انتخاب کنی که این دسترسی را لازم ندارد.",
    "To send every Windows app through the VPN, MaxGuard has to run as administrator. Or pick System proxy mode, which doesn't need it.",
  ],
  "admin.restart": ["اجرای مجدد با دسترسی مدیر", "Restart as administrator"],
  "admin.useProxy": ["استفاده از پراکسی سیستم", "Use system proxy"],

  "srv.add": ["افزودن کانفیگ یا ساب", "Add config or subscription"],
  "srv.paste": ["از کلیپ‌بورد", "From clipboard"],
  "srv.ssh": ["اکانت SSH", "SSH account"],
  "ssh.title": ["افزودن اکانت SSH", "Add SSH account"],
  "ssh.host": ["آدرس سرور", "Server address"],
  "ssh.port": ["پورت", "Port"],
  "ssh.user": ["نام کاربری", "Username"],
  "ssh.pass": ["رمز عبور", "Password"],
  "ssh.name": ["نام (اختیاری)", "Name (optional)"],
  "ssh.useKey": ["ورود با کلید خصوصی", "Sign in with a private key"],
  "ssh.key": ["متن کلید خصوصی (OpenSSH یا PEM)", "Private key text (OpenSSH or PEM)"],
  "ssh.keyFile": ["انتخاب فایل کلید", "Choose key file"],
  "ssh.keyPass": ["رمز کلید (اگر دارد)", "Key passphrase (if any)"],
  "ssh.need": ["آدرس، نام کاربری و رمز عبور یا کلید لازم است", "Address, username and a password or key are required"],
  "row.edit": ["ویرایش", "Edit"],
  "edit.title": ["ویرایش کانفیگ", "Edit config"],
  "edit.name": ["نام", "Name"],
  "edit.id": ["UUID", "UUID"],
  "edit.password": ["رمز", "Password"],
  "edit.method": ["روش رمزنگاری", "Cipher"],
  "edit.params": ["تنظیمات اتصال", "Connection settings"],
  "edit.addParam": ["+ پارامتر", "+ Parameter"],
  "edit.paramKey": ["نام پارامتر", "Parameter name"],
  "edit.link": ["لینک کامل (پیشرفته)", "Full link (advanced)"],
  "edit.linkHint": ["با تغییر خانه‌های بالا ساخته می‌شود؛ اگر خودت اینجا را عوض کنی، همین لینک ذخیره می‌شود.", "Built from the fields above; if you change it here yourself, this link is saved instead."],
  "edit.legacy": ["این کانفیگ قبل از نسخه ۱٫۲ اضافه شده و لینکش ذخیره نشده؛ فقط نام، آدرس و پورت قابل ویرایش است. برای ویرایش کامل، یک بار دوباره اضافه‌اش کن (یا سابسکریپشن را به‌روزرسانی کن).", "This config was added before 1.2 and its link wasn't kept, so only the name, address and port can be edited. To edit everything, add it again once (or update its subscription)."],
  "edit.need": ["آدرس و پورت لازم است", "Address and port are required"],
  "edit.saved": ["ذخیره شد", "Saved"],
  "edit.savedNext": ["ذخیره شد؛ از اتصال بعدی اعمال می‌شود", "Saved; it applies from the next connection"],
  "edit.subNote": ["این کانفیگ از سابسکریپشن است؛ با به‌روزرسانی سابسکریپشن، تغییرات به حالت سرور برمی‌گردد.", "This config comes from a subscription; updating the subscription brings back the provider's version."],
  "ssh.udpgw": ["پورت UDPGW (برای بازی و تماس صوتی/تصویری)", "UDPGW port (for games and voice/video calls)"],
  "ssh.udpNote": ["SSH خودش فقط TCP را رد می‌کند. اگر سرور badvpn-udpgw دارد، پورتش را از فروشنده بپرس و اینجا بنویس (مثلاً 7300) تا بازی‌ها و تماس‌ها هم کار کنند. اگر ندارد، خالی بگذار.", "SSH itself only carries TCP. If the server runs badvpn-udpgw, enter its port from your provider (e.g. 7300) so games and calls work too. If not, leave it empty."],
  "srv.qr": ["QR از تصویر", "QR from image"],
  "srv.testAll": ["تست پینگ همه", "Test all"],
  "srv.updateSubs": ["به‌روزرسانی ساب‌ها", "Update subscriptions"],
  "add.go": ["افزودن", "Add"],
  "add.hint": ["چند لینک را می‌توانی هر کدام در یک خط بگذاری.", "You can paste several links, one per line."],
  "add.placeholder": ["vless://...   یا   https://sub.example.com/...", "vless://...   or   https://sub.example.com/..."],
  "empty.title": ["هنوز سروری اضافه نکرده‌ای", "No servers yet"],
  "empty.text": [
    "لینک کانفیگ (vless، vmess، trojan، ss، hy2، tuic، ssh) یا لینک سابسکریپشن را با دکمه «افزودن» یا «از کلیپ‌بورد» وارد کن، یا با «اکانت SSH» اطلاعات SSH را بنویس.",
    "Add a config link (vless, vmess, trojan, ss, hy2, tuic, ssh) or a subscription link with “Add” or “From clipboard”, or enter SSH details with “SSH account”.",
  ],
  "row.test": ["تست", "Test"],
  "row.country": ["کشور", "Country"],
  "row.rename": ["تغییر نام", "Rename"],
  "sub.count": ["{n} سرور", "{n} servers"],
  "sub.updated": [" · به‌روزرسانی {d}", " · updated {d}"],
  "sub.usage": ["{u} از {t}", "{u} of {t}"],
  "sub.daysLeft": ["{n} روز مانده", "{n} days left"],
  "sub.expired": ["منقضی شده", "Expired"],
  "sub.update": ["به‌روزرسانی", "Update"],
  "singles": ["کانفیگ‌های تکی", "Single configs"],
  "del.server.title": ["حذف سرور", "Delete server"],
  "del.server.text": ["«{n}» حذف شود؟", "Delete “{n}”?"],
  "del.sub.title": ["حذف سابسکریپشن", "Delete subscription"],
  "del.sub.text": ["«{n}» و همه سرورهایش حذف شود؟", "Delete “{n}” and all its servers?"],
  "rename.title": ["نام جدید", "New name"],
  "rename.sub": ["نام سابسکریپشن", "Subscription name"],
  "country.prompt": ["کد دو حرفی کشور (مثلاً DE، NL، US) — خالی برای تشخیص خودکار", "Two-letter country code (e.g. DE, NL, US); leave empty to detect it"],
  "sub.got": ["{n} سرور دریافت شد", "Got {n} servers"],
  "subs.none": ["سابسکریپشنی اضافه نشده", "No subscriptions added"],
  "subs.updating": ["در حال به‌روزرسانی…", "Updating…"],
  "import.empty": ["متنی برای افزودن پیدا نشد", "Nothing to add"],
  "import.adding": ["در حال افزودن…", "Adding…"],
  "import.added": ["{n} سرور اضافه شد", "Added {n} servers"],
  "import.errors": [" · {n} مورد خطا: {e}", " · {n} errors: {e}"],
  "import.nothing": ["چیزی اضافه نشد", "Nothing was added"],
  "clip.empty": ["کلیپ‌بورد خالی است یا متن ندارد", "The clipboard is empty or has no text"],
  "qr.none": ["QR کدی در این تصویر پیدا نشد", "No QR code found in this image"],

  "set.connection": ["حالت اتصال", "Connection"],
  "set.mode": ["نوع اتصال", "Mode"],
  "set.modeHint": [
    "پراکسی سیستم برای مرورگر و بیشتر برنامه‌ها کافی است. TUN همه ترافیک ویندوز (حتی بازی‌ها) را رد می‌کند.",
    "System proxy covers browsers and most apps. TUN sends all Windows traffic, games included.",
  ],
  "set.core": ["هسته", "Core"],
  "set.coreHint": [
    "خودکار: sing-box، و Xray فقط برای کانفیگ‌هایی که sing-box نمی‌شناسد (XHTTP، mKCP). Xray: همه کانفیگ‌های VLESS، VMess، Trojan و Shadowsocks با Xray.",
    "Auto: sing-box, and Xray only for configs sing-box can't run (XHTTP, mKCP). Xray: every VLESS, VMess, Trojan and Shadowsocks config runs on Xray.",
  ],
  "set.auto": ["خودکار", "Auto"],
  "set.tunNote": ["حالت TUN دسترسی مدیر لازم دارد.", "TUN mode needs administrator rights."],
  "set.routing": ["مسیریابی و ضدفیلتر", "Routing and anti-censorship"],
  "set.bypass": ["سایت‌های ایرانی مستقیم", "Iranian sites direct"],
  "set.bypassHint": ["سایت‌ها و IPهای ایران بدون VPN باز می‌شوند (سریع‌تر، و بانک‌ها مشکل نمی‌دهند).", "Iranian sites and IPs skip the VPN (faster, and banks keep working)."],
  "set.frag": ["تکه‌تکه کردن TLS (Fragment)", "TLS fragment"],
  "set.fragHint": ["اگر وصل نمی‌شوی امتحان کن؛ ممکن است کمی سرعت را کم کند.", "Try it if you can't connect; it may slow things down a little."],
  "set.dns": ["DNS امن", "Secure DNS"],
  "set.dnsHint": ["DNS از داخل تونل پرسیده می‌شود.", "DNS queries go through the tunnel."],
  "set.app": ["برنامه", "App"],
  "set.lang": ["زبان", "Language"],
  "set.langHint": ["زبان برنامه و پیام‌ها.", "Language of the app and its messages."],
  "set.theme": ["ظاهر", "Appearance"],
  "set.themeHint": ["«سیستم» از تنظیم تیره یا روشن ویندوز پیروی می‌کند.", "“System” follows the Windows dark or light setting."],
  "theme.graphite": ["گرافیت", "Graphite"],
  "theme.aurora": ["شفق", "Aurora"],
  "theme.sunset": ["غروب", "Sunset"],
  "theme.ocean": ["اقیانوس", "Ocean"],
  "theme.neon": ["نئون", "Neon"],
  "theme.cloud": ["ابر (روشن)", "Cloud (light)"],
  "theme.system": ["مثل ویندوز", "Match Windows"],
  "set.autostart": ["اجرا با روشن شدن ویندوز", "Start with Windows"],
  "set.autostartHint": ["برنامه کنار ساعت ویندوز باز می‌شود.", "MaxGuard opens in the notification area."],
  "set.autoConnect": ["اتصال خودکار هنگام باز شدن", "Connect on launch"],
  "set.autoConnectHint": ["به آخرین سرور انتخابی وصل می‌شود.", "Connects to the last selected server."],
  "set.port": ["پورت پراکسی محلی", "Local proxy port"],
  "set.portHint": ["HTTP و SOCKS روی 127.0.0.1", "HTTP and SOCKS on 127.0.0.1"],
  "set.portRange": ["پورت باید بین 1024 و 65535 باشد", "The port must be between 1024 and 65535"],
  "set.lan": ["اشتراک‌گذاری در شبکه محلی", "Share on local network"],
  "set.lanHint": ["دستگاه‌های دیگر همین شبکه بتوانند از این پراکسی استفاده کنند.", "Let other devices on this network use the proxy."],
  "set.about": ["درباره", "About"],
  "upd.version": ["نسخهٔ برنامه", "Version"],
  "upd.check": ["بررسی به‌روزرسانی", "Check for updates"],
  "upd.checking": ["در حال بررسی…", "Checking…"],
  "upd.latest": ["آخرین نسخه را داری", "You have the latest version"],
  "upd.available": ["نسخهٔ جدید {v} آماده است", "Version {v} is available"],
  "upd.install": ["دانلود و نصب", "Download and install"],
  "upd.downloading": ["در حال دانلود… {p}", "Downloading… {p}"],
  "upd.installing": ["در حال نصب؛ برنامه خودش دوباره باز می‌شود", "Installing; MaxGuard will reopen by itself"],
  "upd.note": ["هنگام نصب، اتصال قطع می‌شود و برنامه بسته و دوباره باز می‌شود. سرورها و تنظیمات سر جایشان می‌مانند.", "Installing closes the connection, then MaxGuard closes and reopens. Your servers and settings stay."],
  "upd.signed": ["فقط به‌روزرسانی‌هایی نصب می‌شوند که با امضای MaxGuard امضا شده باشند.", "Only updates signed with MaxGuard's key are installed."],
  "set.aboutText": [
    "هسته‌های sing-box 1.14.9 (GPL-3.0) و Xray-core 26.11.9 (MPL-2.0) · پایگاه داده کشورها DB-IP Lite (CC BY 4.0، db-ip.com) · قوانین ایران از Chocolate4U/Iran-sing-box-rules (GPL-3.0) · نقشه از Natural Earth",
    "sing-box 1.14.9 (GPL-3.0) and Xray-core 26.11.9 (MPL-2.0) cores · Country data DB-IP Lite (CC BY 4.0, db-ip.com) · Iran rules from Chocolate4U/Iran-sing-box-rules (GPL-3.0) · Map from Natural Earth",
  ],

  "logs.title": ["آخرین پیام‌های هسته‌ها", "Latest core messages"],
  "logs.copy": ["کپی", "Copy"],
  "logs.clear": ["پاک کردن نما", "Clear view"],
  "logs.none": ["هنوز پیامی نیست.", "No messages yet."],
  "copied": ["کپی شد", "Copied"],
} as const;

export type Key = keyof typeof D;
let lang: Lang = "fa";

export function setLang(l: Lang) {
  lang = l;
}
export function getLang(): Lang {
  return lang;
}
export function t(k: Key, vars?: Record<string, string | number>): string {
  let s: string = D[k][lang === "en" ? 1 : 0];
  if (vars) for (const [name, v] of Object.entries(vars)) s = s.split(`{${name}}`).join(String(v));
  // English singular: "1 server", "1 day left", "Added 1 server".
  if (lang === "en" && vars?.n === 1) s = s.replace(/\b(servers|days|errors)\b/, (w) => w.slice(0, -1));
  return s;
}

const regionNames = new Intl.DisplayNames(["en"], { type: "region" });
/** English country name for a two-letter code. */
export function countryNameEn(code: string): string {
  try {
    return regionNames.of(code.toUpperCase()) ?? code.toUpperCase();
  } catch {
    return code.toUpperCase();
  }
}
