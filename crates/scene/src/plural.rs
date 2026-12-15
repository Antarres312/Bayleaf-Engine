//! Plural forms of game text: which form a language uses for a count.
//!
//! Languages say "1 apple, 2 apples" in different ways: English has one form for one and another
//! for the rest, Polish one for 1, one for 2 to 4 (22 to 24 and so on) and one for the rest,
//! Japanese a single form. A text table gives a counted text one key per form it needs, the key
//! with the form's name after a dot (`apples.one`, `apples.few`, `apples.other`), and a lookup by
//! count ([`crate::text::GameTexts::text_count`]) picks the form the language uses for the count.
//!
//! The forms are named zero, one, two, few, many and other. Each language's rule is written here
//! from its grammar, for whole numbers; a language without its own rule follows English.

/// The names of the plural forms, as keys end in them.
pub const FORMS: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

/// The plural form `language` (a code such as `pl` or `pt-BR`) uses for `count`.
pub fn form(language: &str, count: i64) -> &'static str {
    let n = count.unsigned_abs();
    let (ten, hundred) = (n % 10, n % 100);
    let teen = (11..=19).contains(&hundred);
    let lower = language.to_ascii_lowercase();
    let primary = lower.split('-').next().unwrap_or_default();
    match primary {
        // One form for every count.
        "ja" | "zh" | "ko" | "vi" | "th" | "id" | "ms" | "lo" | "my" | "km" => "other",
        // One for 0 and 1 (European Portuguese counts like English).
        "fr" | "hy" | "kab" => one_if(n <= 1),
        "pt" if lower != "pt-pt" => one_if(n <= 1),
        // One for 1, few for 2 to 4 except 12 to 14, many for the rest.
        "pl" => {
            if n == 1 {
                "one"
            } else if (2..=4).contains(&ten) && !(12..=14).contains(&hundred) {
                "few"
            } else {
                "many"
            }
        }
        // One for 1, 21, 31…; few for 2 to 4, 22 to 24…; many for the rest.
        "ru" | "uk" | "be" => {
            if ten == 1 && hundred != 11 {
                "one"
            } else if (2..=4).contains(&ten) && !(12..=14).contains(&hundred) {
                "few"
            } else {
                "many"
            }
        }
        // The same, with the rest as other.
        "hr" | "sr" | "bs" => {
            if ten == 1 && hundred != 11 {
                "one"
            } else if (2..=4).contains(&ten) && !(12..=14).contains(&hundred) {
                "few"
            } else {
                "other"
            }
        }
        "cs" | "sk" => match n {
            1 => "one",
            2..=4 => "few",
            _ => "other",
        },
        "lt" => {
            if ten == 1 && !teen {
                "one"
            } else if ten >= 2 && !teen {
                "few"
            } else {
                "other"
            }
        }
        "lv" => {
            if ten == 0 || teen {
                "zero"
            } else if ten == 1 && hundred != 11 {
                "one"
            } else {
                "other"
            }
        }
        "ro" => {
            if n == 1 {
                "one"
            } else if n == 0 || (1..=19).contains(&hundred) {
                "few"
            } else {
                "other"
            }
        }
        "sl" => match hundred {
            1 => "one",
            2 => "two",
            3 | 4 => "few",
            _ => "other",
        },
        "he" => match n {
            1 => "one",
            2 => "two",
            _ => "other",
        },
        "ar" => match (n, hundred) {
            (0, _) => "zero",
            (1, _) => "one",
            (2, _) => "two",
            (_, 3..=10) => "few",
            (_, 11..=99) => "many",
            _ => "other",
        },
        "ga" => match n {
            1 => "one",
            2 => "two",
            3..=6 => "few",
            7..=10 => "many",
            _ => "other",
        },
        "cy" => match n {
            0 => "zero",
            1 => "one",
            2 => "two",
            3 => "few",
            6 => "many",
            _ => "other",
        },
        _ => one_if(n == 1),
    }
}

fn one_if(one: bool) -> &'static str {
    if one { "one" } else { "other" }
}

/// The forms `language` uses for some count, in the order of [`FORMS`].
pub fn forms_of(language: &str) -> Vec<&'static str> {
    // Every rule above decides by the count below 200 (its last two digits and whether it is
    // small), so these counts reach every form a language has.
    let mut used: Vec<&'static str> = (0..200).map(|n| form(language, n)).collect();
    used.sort_by_key(|f| FORMS.iter().position(|x| x == f));
    used.dedup();
    used
}

/// The key and form of a counted text's key (`apples` and `few` of `apples.few`).
pub fn split(key: &str) -> Option<(&str, &str)> {
    let (base, form) = key.rsplit_once('.')?;
    (!base.is_empty() && FORMS.contains(&form)).then_some((base, form))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_language_picks_its_own_forms() {
        let forms = |language: &str, counts: &[i64]| counts.iter().map(|n| form(language, *n)).collect::<Vec<_>>();
        assert_eq!(forms("en", &[0, 1, 2, 21]), ["other", "one", "other", "other"]);
        assert_eq!(forms("pl", &[1, 2, 5, 12, 22, 25, 101]), ["one", "few", "many", "many", "few", "many", "many"]);
        assert_eq!(forms("ru-RU", &[1, 2, 5, 11, 21, 111]), ["one", "few", "many", "many", "one", "many"]);
        assert_eq!(forms("fr", &[0, 1, 2]), ["one", "one", "other"]);
        assert_eq!(forms("pt-PT", &[0, 1]), ["other", "one"], "European Portuguese counts like English");
        assert_eq!(forms("ja", &[1, 2]), ["other", "other"]);
        assert_eq!(forms("ar", &[0, 1, 2, 3, 11, 100]), ["zero", "one", "two", "few", "many", "other"]);
        assert_eq!(form("pl", -2), "few", "a negative count by its size");
    }

    #[test]
    fn a_language_lists_the_forms_it_uses() {
        assert_eq!(forms_of("en"), ["one", "other"]);
        assert_eq!(forms_of("pl"), ["one", "few", "many"]);
        assert_eq!(forms_of("zh-Hant"), ["other"]);
        assert_eq!(split("shop.apples.few"), Some(("shop.apples", "few")));
        assert_eq!(split("menu.start"), None);
    }
}
