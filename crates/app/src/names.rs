//! How a language is named where the user picks it: in its own script, with the big letter of its card. The
//! menu and the pill use the English names from the core crate.

use dhvani_core::Lang;

/// The base code, the name in its own script, and one letter of that script.
const OWN: &[(&str, &str, &str)] = &[
    ("af", "Afrikaans", "A"),
    ("am", "አማርኛ", "አ"),
    ("ar", "العربية", "ع"),
    ("as", "অসমীয়া", "অ"),
    ("az", "Azərbaycan", "Ə"),
    ("ba", "Башҡортса", "Ҡ"),
    ("be", "Беларуская", "Б"),
    ("bg", "Български", "Б"),
    ("bn", "বাংলা", "অ"),
    ("bs", "Bosanski", "B"),
    ("cs", "Čeština", "Č"),
    ("da", "Dansk", "D"),
    ("de", "Deutsch", "D"),
    ("el", "Ελληνικά", "Α"),
    ("en", "English", "A"),
    ("es", "Español", "Ñ"),
    ("et", "Eesti", "E"),
    ("fa", "فارسی", "ف"),
    ("fi", "Suomi", "S"),
    ("fr", "Français", "F"),
    ("gu", "ગુજરાતી", "અ"),
    ("he", "עברית", "א"),
    ("hi", "हिन्दी", "अ"),
    ("hr", "Hrvatski", "H"),
    ("hu", "Magyar", "M"),
    ("hy", "Հայերեն", "Ա"),
    ("id", "Indonesia", "I"),
    ("is", "Íslenska", "Í"),
    ("it", "Italiano", "I"),
    ("ja", "日本語", "あ"),
    ("ka", "ქართული", "ა"),
    ("kk", "Қазақша", "Қ"),
    ("km", "ខ្មែរ", "ក"),
    ("kn", "ಕನ್ನಡ", "ಅ"),
    ("ko", "한국어", "가"),
    ("ku", "Kurdî", "K"),
    ("ky", "Кыргызча", "Ы"),
    ("lo", "ລາວ", "ກ"),
    ("lt", "Lietuvių", "L"),
    ("lv", "Latviešu", "L"),
    ("mk", "Македонски", "М"),
    ("ml", "മലയാളം", "അ"),
    ("mn", "Монгол", "М"),
    ("mr", "मराठी", "म"),
    ("ms", "Melayu", "M"),
    ("my", "မြန်မာ", "က"),
    ("nl", "Nederlands", "N"),
    ("no", "Norsk", "Ø"),
    ("or", "ଓଡ଼ିଆ", "ଅ"),
    ("pa", "ਪੰਜਾਬੀ", "ਅ"),
    ("pl", "Polski", "Ł"),
    ("pt", "Português", "P"),
    ("ro", "Română", "R"),
    ("ru", "Русский", "Р"),
    ("si", "සිංහල", "අ"),
    ("sk", "Slovenčina", "S"),
    ("sl", "Slovenščina", "S"),
    ("sq", "Shqip", "Ë"),
    ("sr", "Српски", "С"),
    ("sv", "Svenska", "Å"),
    ("ta", "தமிழ்", "அ"),
    ("te", "తెలుగు", "అ"),
    ("tg", "Тоҷикӣ", "Ҷ"),
    ("th", "ไทย", "ก"),
    ("tk", "Türkmen", "Ň"),
    ("tr", "Türkçe", "Ğ"),
    ("tt", "Татарча", "Ә"),
    ("uk", "Українська", "Ї"),
    ("ur", "اردو", "ا"),
    ("uz", "Oʻzbekcha", "O"),
    ("vi", "Tiếng Việt", "Ơ"),
    ("yue", "粵語", "粵"),
    ("zh", "中文", "中"),
];

/// `uz-Latn` is `uz`.
pub fn base(lang: Lang) -> &'static str {
    let code = lang.code().split(['-', '_']).next().unwrap_or_default();
    OWN.iter()
        .map(|(known, _, _)| *known)
        .find(|known| *known == code)
        .unwrap_or_default()
}

/// The name and the letter. A language without them keeps its English name.
pub fn own(lang: Lang) -> (String, String) {
    let code = base(lang);
    OWN.iter().find(|(known, _, _)| *known == code).map_or_else(
        || {
            let name = lang.english_name().to_owned();
            let letter = name.chars().take(1).collect::<String>().to_uppercase();
            (name, letter)
        },
        |(_, name, letter)| ((*name).to_owned(), (*letter).to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_three_are_in_their_own_scripts() {
        assert_eq!(own(Lang::ENGLISH), ("English".into(), "A".into()));
        assert_eq!(own(Lang::TELUGU), ("తెలుగు".into(), "అ".into()));
        assert_eq!(own(Lang::HINDI), ("हिन्दी".into(), "अ".into()));
    }

    #[test]
    fn a_variant_has_the_name_of_its_language() {
        let uz = Lang::new("uz-Latn").expect("a code");
        assert_eq!(own(uz).0, "Oʻzbekcha");
        let odd = Lang::new("xx").expect("a code");
        assert_eq!(own(odd), ("xx".into(), "X".into()));
    }
}
