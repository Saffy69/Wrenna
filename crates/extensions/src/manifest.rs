//! Strict wire format. The catalog contains the entire menu of actions but no
//! bodies. A downloaded package has to reproduce that menu in the same order.
use crate::{Error, Result, Version};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, sync::LazyLock};

pub(crate) const MAX_CATALOG: usize = 512 * 1024;
pub(crate) const MAX_PACKAGE: usize = 64 * 1024;
pub(crate) const MAX_ENTRIES: usize = 256;
const MAX_ACTIONS: usize = 48;
const SCHEMA: u32 = 1;
static HOST: LazyLock<Version> =
    LazyLock::new(|| Version::parse(env!("CARGO_PKG_VERSION")).expect("workspace version"));

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Catalog {
    pub schema: u32,
    pub revision: u64,
    pub extensions: Vec<Listing>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    pub metadata: Metadata,
    pub bytes: usize,
    pub sha256: String,
    pub snippets: Vec<SnippetInfo>,
    pub templates: Vec<TemplateInfo>,
    pub prompts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metadata {
    pub id: String,
    pub version: Version,
    pub min_forge: Version,
    pub name: String,
    pub description: String,
    pub author: String,
    pub license: String,
    pub category: String,
    pub readme: String,
    pub changelog: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnippetInfo {
    pub title: String,
    pub language: String,
    pub prefix: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateInfo {
    pub title: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    schema: u32,
    metadata: Metadata,
    contributions: Contributions,
}

/// Plain text for user-initiated insertion, creation of unsaved documents
/// and drafting prompts. No variable expansion or executable directives.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contributions {
    pub snippets: Vec<Snippet>,
    pub templates: Vec<Template>,
    pub prompts: Vec<Prompt>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snippet {
    pub title: String,
    pub language: String,
    pub prefix: String,
    pub body: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub title: String,
    /// A suggested base name with an extension, never a path to open.
    pub name: String,
    pub body: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prompt {
    pub title: String,
    pub body: String,
}

fn portable(segment: &str) -> bool {
    let word = segment.to_ascii_uppercase();
    !matches!(word.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !matches!(
            word.as_bytes(),
            [b'C', b'O', b'M', b'0'..=b'9'] | [b'L', b'P', b'T', b'0'..=b'9']
        )
}

pub(crate) fn sha256(data: &[u8]) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(data) {
        write!(hex, "{byte:02x}").expect("format into string");
    }
    hex
}

pub(crate) fn identifier(id: &str) -> bool {
    let Some((publisher, name)) = id.split_once('.') else {
        return false;
    };
    id.len() <= 64
        && [publisher, name].into_iter().all(|part| {
            part.starts_with(|c: char| c.is_ascii_lowercase())
                && !part.ends_with('-')
                && !part.contains("--")
                && part
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
                && portable(part)
        })
}

fn filename(name: &str) -> bool {
    name.len() <= 80
        && name.contains('.')
        && name.split('.').all(|part| {
            part.starts_with(|c: char| c.is_ascii_alphanumeric())
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                && portable(part)
        })
}

fn stable(version: &Version) -> bool {
    version.pre.is_empty() && version.build.is_empty() && version.to_string().len() <= 32
}

fn text(value: &str, limit: usize, multiline: bool) -> bool {
    value.len() <= limit
        && !value.trim().is_empty()
        && value.chars().all(|c| {
            (multiline && matches!(c, '\n' | '\t'))
                || (!c.is_control()
                    && !matches!(
                        c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                            | '\u{2060}'..='\u{206f}' | '\u{feff}'
                    ))
        })
}

fn label(value: &str, limit: usize) -> bool {
    text(value, limit, false) && value == value.trim() && !value.contains(['<', '>'])
}

impl Catalog {
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_CATALOG {
            return Err(Error::TooLarge);
        }
        let catalog: Self = serde_json::from_slice(bytes)
            .map_err(|_| Error::Invalid("unrecognized catalog format"))?;
        if catalog.schema != SCHEMA || catalog.revision == 0 {
            return Err(Error::Invalid("unsupported catalog schema or revision"));
        }
        if catalog.extensions.is_empty() || catalog.extensions.len() > MAX_ENTRIES {
            return Err(Error::Invalid("invalid catalog size"));
        }
        let mut ids = HashSet::new();
        for listing in &catalog.extensions {
            listing.validate()?;
            if !ids.insert(&listing.metadata.id) {
                return Err(Error::Invalid("duplicate extension ID"));
            }
        }
        Ok(catalog)
    }

    pub fn find(&self, id: &str) -> Option<&Listing> {
        self.extensions.iter().find(|l| l.metadata.id == id)
    }

    /// Removals are allowed. Published versions and catalog revisions are immutable.
    pub fn check_successor(&self, next: &Self) -> Result<()> {
        if next.revision < self.revision || (next.revision == self.revision && next != self) {
            return Err(Error::Conflict);
        }
        for current in &self.extensions {
            if let Some(candidate) = next.find(&current.metadata.id) {
                current.check_successor(candidate)?;
            }
        }
        Ok(())
    }
}

impl Listing {
    pub fn compatible(&self) -> bool {
        self.metadata.min_forge <= *HOST
    }

    pub(crate) fn check_successor(&self, next: &Self) -> Result<()> {
        if next.metadata.version < self.metadata.version
            || (next.metadata.version == self.metadata.version && next != self)
        {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    pub(crate) fn validate(&self) -> Result<()> {
        let meta = &self.metadata;
        if !identifier(&meta.id) || !stable(&meta.version) || !stable(&meta.min_forge) {
            return Err(Error::Invalid("invalid extension ID or version"));
        }
        if !label(&meta.name, 64)
            || !label(&meta.description, 240)
            || !label(&meta.author, 64)
            || !label(&meta.category, 32)
            || !matches!(
                meta.license.as_str(),
                "Apache-2.0" | "MIT" | "BSD-2-Clause" | "BSD-3-Clause" | "MPL-2.0"
            )
            || !text(&meta.readme, 2048, true)
            || meta.readme.contains(['<', '>'])
            || !text(&meta.changelog, 768, true)
            || meta.changelog.contains(['<', '>'])
        {
            return Err(Error::Invalid("invalid extension description or license"));
        }
        if !(1..=MAX_PACKAGE).contains(&self.bytes)
            || self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
        {
            return Err(Error::Invalid("invalid package size or SHA-256"));
        }
        let count = self.snippets.len() + self.templates.len() + self.prompts.len();
        if !(1..=MAX_ACTIONS).contains(&count) {
            return Err(Error::Invalid("invalid number of contributions"));
        }
        let mut titles = HashSet::new();
        let mut prefixes = HashSet::new();
        let mut names = HashSet::new();
        for snippet in &self.snippets {
            if !label(&snippet.title, 80)
                || !titles.insert(snippet.title.to_lowercase())
                || !matches!(
                    snippet.language.as_str(),
                    "Rust"
                        | "TOML"
                        | "Markdown"
                        | "JavaScript"
                        | "TypeScript"
                        | "TSX"
                        | "CSS"
                        | "JSON"
                        | "Go"
                        | "C"
                        | "CPP"
                        | "Python"
                        | "Plain Text"
                )
                || snippet.prefix.len() > 32
                || !snippet
                    .prefix
                    .starts_with(|c: char| c.is_ascii_alphabetic())
                || !snippet
                    .prefix
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_')
                || !prefixes.insert((&snippet.language, snippet.prefix.to_ascii_lowercase()))
            {
                return Err(Error::Invalid("invalid or duplicate snippet"));
            }
        }
        for template in &self.templates {
            if !label(&template.title, 80)
                || !titles.insert(template.title.to_lowercase())
                || !filename(&template.name)
                || !names.insert(template.name.to_ascii_lowercase())
            {
                return Err(Error::Invalid("invalid or duplicate file template"));
            }
        }
        for title in &self.prompts {
            if !label(title, 80) || !titles.insert(title.to_lowercase()) {
                return Err(Error::Invalid("invalid or duplicate prompt"));
            }
        }
        Ok(())
    }

    /// Only a validated listing from the active catalog or an installed pin
    /// can reach this method. Compare the digest before decoding any JSON.
    pub(crate) fn verify(&self, bytes: &[u8]) -> Result<Contributions> {
        if bytes.len() != self.bytes || sha256(bytes) != self.sha256 {
            return Err(Error::Integrity);
        }
        let package: Package = serde_json::from_slice(bytes)
            .map_err(|_| Error::Invalid("unrecognized package format"))?;
        if package.schema != SCHEMA {
            return Err(Error::Invalid("unsupported package schema"));
        }
        let data = package.contributions;
        if package.metadata != self.metadata
            || data.snippets.len() != self.snippets.len()
            || data.templates.len() != self.templates.len()
            || data.prompts.len() != self.prompts.len()
        {
            return Err(Error::Integrity);
        }
        for (snippet, info) in data.snippets.iter().zip(&self.snippets) {
            if snippet.title != info.title
                || snippet.language != info.language
                || snippet.prefix != info.prefix
            {
                return Err(Error::Integrity);
            }
            if !text(&snippet.body, 4096, true) {
                return Err(Error::Invalid("invalid snippet text"));
            }
        }
        for (template, info) in data.templates.iter().zip(&self.templates) {
            if template.title != info.title || template.name != info.name {
                return Err(Error::Integrity);
            }
            if !text(&template.body, 16 * 1024, true) {
                return Err(Error::Invalid("invalid template text"));
            }
        }
        for (prompt, title) in data.prompts.iter().zip(&self.prompts) {
            if prompt.title != *title {
                return Err(Error::Integrity);
            }
            if !text(&prompt.body, 4096, true) {
                return Err(Error::Invalid("invalid prompt text"));
            }
        }
        Ok(data)
    }
}
