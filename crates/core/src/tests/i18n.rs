use super::*;

#[test]
fn language_defaults_to_english_and_lists_all_variants() {
    assert_eq!(Language::default(), Language::English);
    assert_eq!(Language::ALL, [Language::English, Language::Russian]);
    assert_eq!(Language::English.code(), "en");
    assert_eq!(Language::Russian.code(), "ru");
    assert_eq!(Language::English.label(), "English");
    assert_eq!(Language::Russian.label(), "Русский");
    assert_eq!(Language::English.id(), "language-english");
    assert_eq!(Language::Russian.id(), "language-russian");
}

#[test]
fn language_parses_known_codes_and_ignores_unknown_values() {
    assert_eq!(Language::parse("en"), Some(Language::English));
    assert_eq!(Language::parse(" English "), Some(Language::English));
    assert_eq!(Language::parse("RU"), Some(Language::Russian));
    assert_eq!(Language::parse("russian"), Some(Language::Russian));
    assert_eq!(Language::parse("Русский"), Some(Language::Russian));
    assert_eq!(Language::parse("de"), None);
    assert_eq!(Language::parse(""), None);
}

#[test]
fn language_pick_selects_the_matching_message() {
    assert_eq!(Language::English.pick("Yes", "Да"), "Yes");
    assert_eq!(Language::Russian.pick("Yes", "Да"), "Да");
}

#[test]
fn plural_ru_handles_russian_plural_categories() {
    assert_eq!(plural_ru(1, "профиль", "профиля", "профилей"), "профиль");
    assert_eq!(plural_ru(2, "профиль", "профиля", "профилей"), "профиля");
    assert_eq!(plural_ru(4, "профиль", "профиля", "профилей"), "профиля");
    assert_eq!(plural_ru(5, "профиль", "профиля", "профилей"), "профилей");
    assert_eq!(plural_ru(11, "профиль", "профиля", "профилей"), "профилей");
    assert_eq!(plural_ru(12, "профиль", "профиля", "профилей"), "профилей");
    assert_eq!(plural_ru(14, "профиль", "профиля", "профилей"), "профилей");
    assert_eq!(plural_ru(21, "профиль", "профиля", "профилей"), "профиль");
    assert_eq!(plural_ru(22, "профиль", "профиля", "профилей"), "профиля");
    assert_eq!(plural_ru(0, "профиль", "профиля", "профилей"), "профилей");
}
