//! Language of messages the backend shows (errors, logs, tray menu).
//! The UI translates its own text; this follows the same setting.
use std::sync::atomic::{AtomicBool, Ordering};

static EN: AtomicBool = AtomicBool::new(false);

pub fn set_lang(lang: &str) {
    EN.store(lang == "en", Ordering::Relaxed);
}

pub fn is_en() -> bool {
    EN.load(Ordering::Relaxed)
}

/// `tr!("پیام {x}", "Message {x}")`: a `String` in the current language.
/// Both literals may use `format!` syntax, including inline `{name}` captures.
#[macro_export]
macro_rules! tr {
    ($fa:literal, $en:literal $(,)?) => {
        if $crate::i18n::is_en() { format!($en) } else { format!($fa) }
    };
    ($fa:literal, $en:literal, $($arg:tt)+) => {
        if $crate::i18n::is_en() { format!($en, $($arg)+) } else { format!($fa, $($arg)+) }
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn switches_language() {
        let x = 3;
        super::set_lang("en");
        assert_eq!(tr!("{x} سرور", "{x} servers"), "3 servers");
        assert_eq!(tr!("{} سرور", "{} servers", 4), "4 servers");
        super::set_lang("fa");
        assert_eq!(tr!("{x} سرور", "{x} servers"), "3 سرور");
    }
}
