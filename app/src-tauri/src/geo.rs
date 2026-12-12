//! Working out which country a server is in, for the map.

use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Country {
    pub code: &'static str,
    pub lat: f32,
    pub lon: f32,
    pub fa: &'static str,
    #[serde(skip)]
    pub keys: &'static [&'static str],
}

macro_rules! c {
    ($code:literal, $lat:literal, $lon:literal, $fa:literal, [$($k:literal),*]) => {
        Country { code: $code, lat: $lat, lon: $lon, fa: $fa, keys: &[$($k),*] }
    };
}

pub static COUNTRIES: &[Country] = &[
    c!("US", 39.0, -98.0, "آمریکا", ["united states", "usa", "america", "new york", "los angeles", "chicago", "dallas", "miami", "seattle", "san jose", "ashburn", "virginia", "امریکا"]),
    c!("CA", 50.0, -100.0, "کانادا", ["canada", "toronto", "montreal", "vancouver"]),
    c!("GB", 52.5, -1.5, "انگلیس", ["united kingdom", "england", "london", "britain", "manchester", "انگلستان", "بریتانیا"]),
    c!("DE", 51.0, 10.0, "آلمان", ["germany", "deutschland", "frankfurt", "berlin", "munich", "nuremberg", "falkenstein", "فرانکفورت"]),
    c!("NL", 52.2, 5.3, "هلند", ["netherlands", "holland", "amsterdam", "آمستردام"]),
    c!("FR", 46.6, 2.3, "فرانسه", ["france", "paris", "marseille", "gravelines", "roubaix", "پاریس"]),
    c!("FI", 61.9, 25.7, "فنلاند", ["finland", "helsinki"]),
    c!("SE", 60.0, 15.0, "سوئد", ["sweden", "stockholm"]),
    c!("NO", 61.0, 9.0, "نروژ", ["norway", "oslo"]),
    c!("DK", 56.0, 10.0, "دانمارک", ["denmark", "copenhagen"]),
    c!("CH", 46.8, 8.2, "سوئیس", ["switzerland", "zurich", "geneva"]),
    c!("AT", 47.5, 14.5, "اتریش", ["austria", "vienna"]),
    c!("IT", 42.8, 12.6, "ایتالیا", ["italy", "milan", "rome"]),
    c!("ES", 40.0, -3.7, "اسپانیا", ["spain", "madrid"]),
    c!("PT", 39.5, -8.0, "پرتغال", ["portugal", "lisbon"]),
    c!("PL", 52.0, 19.0, "لهستان", ["poland", "warsaw"]),
    c!("CZ", 49.8, 15.5, "چک", ["czech", "prague"]),
    c!("RO", 45.9, 24.9, "رومانی", ["romania", "bucharest"]),
    c!("BG", 42.7, 25.5, "بلغارستان", ["bulgaria", "sofia"]),
    c!("HU", 47.2, 19.5, "مجارستان", ["hungary", "budapest"]),
    c!("GR", 39.0, 22.0, "یونان", ["greece", "athens"]),
    c!("TR", 39.0, 35.0, "ترکیه", ["turkey", "türkiye", "turkiye", "istanbul", "ankara", "استانبول"]),
    c!("RU", 55.7, 37.6, "روسیه", ["russia", "moscow", "مسکو"]),
    c!("UA", 49.0, 32.0, "اوکراین", ["ukraine", "kyiv", "kiev"]),
    c!("LT", 55.2, 23.9, "لیتوانی", ["lithuania", "vilnius"]),
    c!("LV", 56.9, 24.6, "لتونی", ["latvia", "riga"]),
    c!("EE", 58.6, 25.0, "استونی", ["estonia", "tallinn"]),
    c!("IE", 53.4, -8.0, "ایرلند", ["ireland", "dublin"]),
    c!("BE", 50.5, 4.5, "بلژیک", ["belgium", "brussels"]),
    c!("LU", 49.8, 6.1, "لوکزامبورگ", ["luxembourg"]),
    c!("MD", 47.0, 28.4, "مولداوی", ["moldova", "chisinau"]),
    c!("RS", 44.0, 21.0, "صربستان", ["serbia", "belgrade"]),
    c!("AM", 40.1, 45.0, "ارمنستان", ["armenia", "yerevan"]),
    c!("GE", 42.3, 43.4, "گرجستان", ["tbilisi"]),
    c!("AZ", 40.1, 47.6, "آذربایجان", ["azerbaijan", "baku"]),
    c!("AE", 24.0, 54.0, "امارات", ["emirates", "dubai", "abu dhabi", "دبی"]),
    c!("SA", 24.0, 45.0, "عربستان", ["saudi", "riyadh"]),
    c!("QA", 25.3, 51.2, "قطر", ["qatar", "doha"]),
    c!("BH", 26.0, 50.5, "بحرین", ["bahrain"]),
    c!("OM", 21.0, 57.0, "عمان", ["oman", "muscat"]),
    c!("IQ", 33.0, 44.0, "عراق", ["iraq", "baghdad"]),
    c!("IR", 35.7, 51.4, "ایران", ["iran", "tehran", "تهران"]),
    c!("IL", 31.0, 35.0, "اسرائیل", ["israel"]),
    c!("KZ", 48.0, 67.0, "قزاقستان", ["kazakhstan", "almaty"]),
    c!("IN", 21.0, 78.0, "هند", ["india", "mumbai", "bangalore", "delhi"]),
    c!("SG", 1.35, 103.8, "سنگاپور", ["singapore"]),
    c!("HK", 22.3, 114.2, "هنگ‌کنگ", ["hong kong", "hongkong", "هنگ کنگ"]),
    c!("JP", 36.0, 138.0, "ژاپن", ["japan", "tokyo", "osaka"]),
    c!("KR", 36.0, 128.0, "کره جنوبی", ["korea", "seoul"]),
    c!("TW", 23.7, 121.0, "تایوان", ["taiwan", "taipei"]),
    c!("CN", 35.0, 105.0, "چین", ["china"]),
    c!("VN", 16.0, 107.0, "ویتنام", ["vietnam"]),
    c!("TH", 15.0, 101.0, "تایلند", ["thailand", "bangkok"]),
    c!("MY", 4.2, 102.0, "مالزی", ["malaysia", "kuala lumpur"]),
    c!("ID", -2.0, 118.0, "اندونزی", ["indonesia", "jakarta"]),
    c!("AU", -25.0, 134.0, "استرالیا", ["australia", "sydney", "melbourne"]),
    c!("BR", -10.0, -55.0, "برزیل", ["brazil", "sao paulo"]),
    c!("MX", 23.0, -102.0, "مکزیک", ["mexico"]),
    c!("AR", -38.0, -63.0, "آرژانتین", ["argentina"]),
    c!("ZA", -30.0, 25.0, "آفریقای جنوبی", ["south africa", "johannesburg"]),
    c!("EG", 26.8, 30.8, "مصر", ["egypt", "cairo"]),
    c!("CY", 35.0, 33.0, "قبرس", ["cyprus"]),
    c!("IS", 65.0, -19.0, "ایسلند", ["iceland"]),
    c!("AF", 33.9, 67.7, "افغانستان", ["afghanistan"]),
    c!("PK", 30.0, 69.0, "پاکستان", ["pakistan"]),
];

pub fn by_code(code: &str) -> Option<&'static Country> {
    let up = code.to_uppercase();
    COUNTRIES.iter().find(|c| c.code == up)
}

/// Country from a profile's name: flag emoji, then country/city words,
/// then a standalone two-letter code.
pub fn from_name(name: &str) -> Option<&'static str> {
    // Flag emoji = two regional indicator symbols.
    let ri: Vec<char> = name.chars().collect();
    for w in ri.windows(2) {
        let a = w[0] as u32;
        let b = w[1] as u32;
        if (0x1F1E6..=0x1F1FF).contains(&a) && (0x1F1E6..=0x1F1FF).contains(&b) {
            let code: String = [a, b].iter().map(|x| char::from_u32(x - 0x1F1E6 + 'A' as u32).unwrap()).collect();
            if let Some(c) = by_code(&code) {
                return Some(c.code);
            }
        }
    }
    let lower = name.to_lowercase();
    let mut best: Option<(&'static str, usize)> = None;
    for c in COUNTRIES {
        for k in c.keys.iter().chain(std::iter::once(&c.fa)) {
            if lower.contains(&k.to_lowercase()) && best.map_or(true, |(_, len)| k.len() > len) {
                best = Some((c.code, k.len()));
            }
        }
    }
    if let Some((code, _)) = best {
        return Some(code);
    }
    for token in name.split(|ch: char| !ch.is_ascii_alphanumeric()) {
        if token.len() == 2 && token.chars().all(|ch| ch.is_ascii_uppercase()) {
            if let Some(c) = by_code(token) {
                return Some(c.code);
            }
        }
    }
    None
}

pub struct GeoDb(Option<maxminddb::Reader<Vec<u8>>>);

impl GeoDb {
    pub fn open(path: &std::path::Path) -> GeoDb {
        GeoDb(maxminddb::Reader::open_readfile(path).ok())
    }

    pub fn country_of_ip(&self, ip: std::net::IpAddr) -> Option<String> {
        let r = self.0.as_ref()?;
        let res = r.lookup(ip).ok()?;
        let rec: maxminddb::geoip2::Country = res.decode().ok()??;
        rec.country.iso_code.map(|s| s.to_string())
    }

    /// Resolves the server host (if needed) and looks it up.
    pub fn country_of_host(&self, host: &str) -> Option<String> {
        use std::net::ToSocketAddrs;
        let ip = match host.parse::<std::net::IpAddr>() {
            Ok(ip) => ip,
            Err(_) => (host, 443).to_socket_addrs().ok()?.next()?.ip(),
        };
        self.country_of_ip(ip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(from_name("🇩🇪 Germany-01"), Some("DE"));
        assert_eq!(from_name("سرور هلند ۲"), Some("NL"));
        assert_eq!(from_name("Frankfurt | vless"), Some("DE"));
        assert_eq!(from_name("node-FI-03"), Some("FI"));
        assert_eq!(from_name("my server"), None);
        assert_eq!(from_name("hong kong 1"), Some("HK"));
    }
}
