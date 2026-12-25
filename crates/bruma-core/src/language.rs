//! In which language Bruma speaks, and how that language writes a number. The texts are in `locales/`, in the crate that
//! says each one.

use rust_i18n::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Spanish,
    English,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::Spanish, Self::English];

    /// As the files with the texts and macOS call it.
    pub fn code(self) -> &'static str {
        match self {
            Self::Spanish => "es",
            Self::English => "en",
        }
    }

    pub fn named(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|language| language.code() == code)
    }

    /// In the language itself, so that whoever does not understand the other one finds it.
    pub fn title(self) -> &'static str {
        match self {
            Self::Spanish => "Español",
            Self::English => "English",
        }
    }

    /// The first that Bruma speaks of the ones that a person prefers, which look like `es-CL`.
    pub fn first_of(preferred: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        let known = |code: &str| Self::named(code.split(['-', '_']).next()?);
        let mut known = preferred
            .into_iter()
            .filter_map(|code| known(code.as_ref()));
        known.next().unwrap_or(Self::English)
    }

    /// The one of the texts from here on.
    pub fn now() -> Self {
        Self::named(&rust_i18n::locale()).unwrap_or(Self::English)
    }

    pub fn speak(self) {
        rust_i18n::set_locale(self.code());
    }

    /// `12,3`, or `12` without a decimal that says nothing.
    pub fn decimal(self, number: f64) -> String {
        let text = self.tenths(number);
        let whole = text
            .strip_suffix('0')
            .and_then(|text| text.strip_suffix(self.point()));
        whole.unwrap_or(&text).into()
    }

    /// `12,3` and `12,0`, for a figure that changes and must not move.
    pub fn tenths(self, number: f64) -> String {
        format!("{number:.1}").replace('.', self.point())
    }

    fn point(self) -> &'static str {
        match self {
            Self::Spanish => ",",
            Self::English => ".",
        }
    }

    /// `12.345`
    pub fn grouped(self, number: u64) -> String {
        let mark = match self {
            Self::Spanish => '.',
            Self::English => ',',
        };
        let digits = number.to_string();
        let mut text = String::new();
        for (index, digit) in digits.chars().enumerate() {
            if index > 0 && (digits.len() - index).is_multiple_of(3) {
                text.push(mark);
            }
            text.push(digit);
        }
        text
    }
}

/// `45 %`
pub fn percent(number: impl std::fmt::Display) -> String {
    t!("numbers.percent", number = number).into()
}

/// The text of `key` for a count. It has two in the file, `one` and `other`, and both can say the `%{count}`.
///
/// ```ignore
/// many!("bookmarks.imported", pages, folder = name)
/// ```
#[macro_export]
macro_rules! many {
    ($key:literal, $count:expr $(, $name:ident = $value:expr)* $(,)?) => {{
        let count = $count;
        let key = if count == 1 {
            concat!($key, ".one")
        } else {
            concat!($key, ".other")
        };
        ::rust_i18n::t!(key, count = count $(, $name = $value)*).into_owned()
    }};
}

/// The unit tests of a crate look for Spanish names, whatever this Mac has. They share one language and run at the same
/// time, so it is chosen before the first one and none of them changes it.
#[macro_export]
macro_rules! test_in_spanish {
    () => {
        #[cfg(test)]
        #[used]
        #[unsafe(link_section = "__DATA,__mod_init_func")]
        static SPEAK_SPANISH: extern "C" fn() = {
            extern "C" fn speak() {
                ::rust_i18n::set_locale("es");
            }
            speak
        };
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_first_language_that_it_speaks() {
        for (preferred, wanted) in [
            (&["en-CL", "es-CL"][..], Language::English),
            (&["fr-FR", "es-419", "en"], Language::Spanish),
            (&["es"], Language::Spanish),
            (&["fr", "de-DE"], Language::English),
            // Another language that begins the same.
            (&["est", "enm"], Language::English),
            (&[], Language::English),
        ] {
            assert_eq!(Language::first_of(preferred), wanted, "{preferred:?}");
        }
    }

    #[test]
    fn each_language_writes_its_numbers() {
        let both = |write: fn(Language) -> String| Language::ALL.map(write);
        assert_eq!(both(|one| one.decimal(12.34)), ["12,3", "12.3"]);
        assert_eq!(both(|one| one.decimal(3.0)), ["3", "3"]);
        assert_eq!(both(|one| one.tenths(3.0)), ["3,0", "3.0"]);
        assert_eq!(
            both(|one| one.grouped(1_234_567)),
            ["1.234.567", "1,234,567"]
        );
        assert_eq!(both(|one| one.grouped(999)), ["999", "999"]);
    }
}
