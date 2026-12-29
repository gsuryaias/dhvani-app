//! The pinned model files, from `assets/models.toml`, which is built into the program.

use std::collections::HashMap;

use dhvani_core::Lang;
use serde::Deserialize;
use thiserror::Error;

const BUILT_IN: &str = include_str!("../../../assets/models.toml");

#[derive(Deserialize)]
struct Raw {
    revision: String,
    url: String,
    default_languages: Vec<Lang>,
    #[serde(default)]
    preferred_pack: HashMap<Lang, String>,
    #[serde(default)]
    helper: Vec<RawFile>,
    #[serde(default)]
    pack: Vec<RawFile>,
}

#[derive(Deserialize)]
struct RawFile {
    #[serde(default)]
    kind: Option<String>,
    file: String,
    #[serde(default)]
    languages: Vec<Lang>,
    bytes: u64,
    sha256: String,
    #[serde(default)]
    unpacked_sha256: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Finds speech in audio. Every language needs it.
    Vad,
    /// Names the language spoken.
    LanguageId,
    /// Line breaks in long text. Not used in v0.1.
    Paragraphs,
    Pack,
}

/// One file of the model store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The name it is downloaded under, gzip included.
    pub download: String,
    /// The name of the unpacked file in the model folder.
    pub name: String,
    pub kind: Kind,
    /// The languages a pack answers to. Empty for the helpers.
    pub languages: Vec<Lang>,
    /// Size and SHA-256 of the download.
    pub bytes: u64,
    pub sha256: String,
    /// SHA-256 of the unpacked file, where `models.toml` gives it. It tells what a record from before the download
    /// was named in it was unpacked from.
    pub unpacked: Option<String>,
}

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("models.toml cannot be read: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("models.toml: {0}")]
    Invalid(String),
}

#[derive(Debug)]
pub struct Catalog {
    revision: String,
    url: String,
    /// On from the start, in the order they are listed.
    pub default_languages: Vec<Lang>,
    preferred: HashMap<Lang, String>,
    entries: Vec<Entry>,
}

impl Catalog {
    pub fn built_in() -> Result<Catalog, CatalogError> {
        Catalog::parse(BUILT_IN)
    }

    pub fn parse(text: &str) -> Result<Catalog, CatalogError> {
        let raw: Raw = toml::from_str(text)?;
        let helpers = raw.helper.into_iter().map(|file| (true, file));
        let packs = raw.pack.into_iter().map(|file| (false, file));
        let mut entries = Vec::new();
        for (helper, file) in helpers.chain(packs) {
            let kind = match (helper, file.kind.as_deref()) {
                (false, _) => Kind::Pack,
                (true, Some("vad")) => Kind::Vad,
                (true, Some("language-id")) => Kind::LanguageId,
                (true, Some("paragraphs")) => Kind::Paragraphs,
                (true, other) => {
                    let reason = format!("helper {} has kind {other:?}", file.file);
                    return Err(CatalogError::Invalid(reason));
                }
            };
            let name = file
                .file
                .strip_suffix(".gz")
                .ok_or_else(|| CatalogError::Invalid(format!("{} is not a .gz file", file.file)))?;
            // The name becomes a path in the model folder.
            if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
                return Err(CatalogError::Invalid(format!("bad file name {name:?}")));
            }
            entries.push(Entry {
                name: name.to_owned(),
                download: file.file,
                kind,
                languages: file.languages,
                bytes: file.bytes,
                sha256: file.sha256.to_ascii_lowercase(),
                unpacked: file.unpacked_sha256.map(|hash| hash.to_ascii_lowercase()),
            });
        }
        Ok(Catalog {
            revision: raw.revision,
            url: raw.url,
            default_languages: raw.default_languages,
            preferred: raw.preferred_pack,
            entries,
        })
    }

    pub fn url(&self, entry: &Entry) -> String {
        self.url
            .replace("{revision}", &self.revision)
            .replace("{file}", &entry.download)
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    #[cfg(test)]
    pub(crate) fn set_unpacked(&mut self, name: &str, hash: &str) {
        for entry in self.entries.iter_mut().filter(|entry| entry.name == name) {
            entry.unpacked = Some(hash.to_owned());
        }
    }

    fn helper(&self, kind: Kind) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.kind == kind)
    }

    pub fn vad(&self) -> Option<&Entry> {
        self.helper(Kind::Vad)
    }

    pub fn language_id(&self) -> Option<&Entry> {
        self.helper(Kind::LanguageId)
    }

    /// The pack that serves `lang`: the preferred one where several do, else the first that lists it, else the
    /// first that lists a variant of it (`uz` finds `uz-Latn`).
    pub fn pack_for(&self, lang: Lang) -> Option<&Entry> {
        let mut packs = self.entries.iter().filter(|e| e.kind == Kind::Pack);
        if let Some(wanted) = self.preferred.get(&lang)
            && let Some(pack) = packs.clone().find(|e| &e.download == wanted)
        {
            return Some(pack);
        }
        let variant = |code: &Lang| code.code().split(['-', '_']).next() == Some(lang.code());
        packs
            .clone()
            .find(|e| e.languages.contains(&lang))
            .or_else(|| packs.find(|e| e.languages.iter().any(variant)))
    }

    /// The files `languages` need: the two helpers, then each pack once. Fails on a language no pack serves.
    pub fn files_for(&self, languages: &[Lang]) -> Result<Vec<&Entry>, Lang> {
        let mut files: Vec<&Entry> = self.vad().into_iter().chain(self.language_id()).collect();
        for &lang in languages {
            let pack = self.pack_for(lang).ok_or(lang)?;
            if !files.contains(&pack) {
                files.push(pack);
            }
        }
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        Catalog::built_in().expect("the built-in file is valid")
    }

    fn lang(code: &str) -> Lang {
        Lang::new(code).expect("a code")
    }

    #[test]
    fn the_default_languages_use_the_planned_packs() {
        let catalog = catalog();
        assert_eq!(catalog.default_languages, Lang::DEFAULTS);
        let names: Vec<&str> = catalog
            .files_for(&catalog.default_languages)
            .expect("all served")
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "silero_vad.onnx",
                "tinylid.bin",
                "en-ru-uk.tzf",
                "ta-te-kn-ml.tzf",
                "hi-mr-ur.tzf"
            ]
        );
    }

    #[test]
    fn the_default_download_is_the_published_size() {
        let catalog = catalog();
        let files = catalog.files_for(&Lang::DEFAULTS).expect("all served");
        assert_eq!(files.iter().map(|e| e.bytes).sum::<u64>(), 109_810_768);
    }

    #[test]
    fn packs_are_chosen_by_preference_then_exact_code_then_variant() {
        let catalog = catalog();
        let pack = |code: &str| catalog.pack_for(lang(code)).map(|e| e.name.clone());
        // English is in five packs, Persian in two, Bengali in two.
        assert_eq!(pack("en").as_deref(), Some("en-ru-uk.tzf"));
        assert_eq!(pack("fa").as_deref(), Some("fa.tzf"));
        assert_eq!(pack("bn").as_deref(), Some("bn.tzf"));
        assert_eq!(pack("hi-Deva").as_deref(), Some("hi-mr-ur.tzf"));
        assert_eq!(pack("zh").as_deref(), Some("zh.tzf"));
        assert_eq!(pack("xx"), None);
        assert_eq!(catalog.files_for(&[lang("xx")]), Err(lang("xx")));
    }

    #[test]
    fn a_pack_for_two_languages_is_listed_once() {
        let catalog = catalog();
        let files = catalog
            .files_for(&[lang("te"), lang("ta")])
            .expect("served");
        assert_eq!(files.len(), 3);
    }

    #[test]
    fn urls_carry_the_pinned_revision() {
        let catalog = catalog();
        let entry = catalog.pack_for(Lang::HINDI).expect("served");
        assert_eq!(
            catalog.url(entry),
            "https://huggingface.co/TelegramMessenger/TinyASR/resolve/\
             7a22af6ecb5b28aab96afb92be6b528b079a4d7d/models/hi-mr-ur.tzf.gz"
        );
    }

    #[test]
    fn a_name_that_leaves_the_folder_is_refused() {
        let text = r#"
            revision = "r"
            url = "u/{file}"
            default_languages = ["en"]
            [[pack]]
            file = "../evil.tzf.gz"
            languages = ["en"]
            bytes = 1
            sha256 = "00"
        "#;
        assert!(matches!(
            Catalog::parse(text),
            Err(CatalogError::Invalid(_))
        ));
    }
}
