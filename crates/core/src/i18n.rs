//! Interface language selection and localization helpers.

/// Supported interface languages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    /// English.
    #[default]
    English,
    /// Russian.
    Russian,
}

impl Language {
    /// All languages, in the order they are offered in the UI.
    pub const ALL: [Self; 2] = [Self::English, Self::Russian];

    /// Stable identifier for element ids.
    pub const fn id(self) -> &'static str {
        match self {
            Self::English => "language-english",
            Self::Russian => "language-russian",
        }
    }

    /// Short code stored in the settings file.
    pub const fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Russian => "ru",
        }
    }

    /// Name of the language written in that language.
    pub const fn label(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Russian => "Русский",
        }
    }

    /// Parses a stored language code; unknown values are ignored.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_lowercase().as_str() {
            "en" | "english" => Some(Self::English),
            "ru" | "russian" | "русский" => Some(Self::Russian),
            _ => None,
        }
    }

    /// Returns the variant of a message for this language.
    pub const fn pick(self, english: &'static str, russian: &'static str) -> &'static str {
        match self {
            Self::English => english,
            Self::Russian => russian,
        }
    }
}

/// Picks the Russian plural form for `count`.
///
/// `one` is used for 1, `few` for 2–4 and `many` for 0 and 5+ (11–14 count as
/// many).
pub fn plural_ru(
    count: usize,
    one: &'static str,
    few: &'static str,
    many: &'static str,
) -> &'static str {
    let last_two = count % 100;
    let last = count % 10;
    if last == 1 && last_two != 11 {
        one
    } else if (2..=4).contains(&last) && !(12..=14).contains(&last_two) {
        few
    } else {
        many
    }
}
