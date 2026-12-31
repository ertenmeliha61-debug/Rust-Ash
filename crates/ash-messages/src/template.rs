use ash::{AshError, Result};
use serde_json::Value as Json;
use std::fs;
use std::path::Path;

/// Texts of a mail in several languages, with places that are filled in.
///
/// ```
/// use ash_messages::{Mail, Template};
/// use serde_json::json;
///
/// # fn main() -> ash::Result<()> {
/// // Usually the texts come from files, with `include_str!`.
/// let welcome = Template::new("en")
///     .language("en", "Welcome, {{name}}\n\nGood to have you here.", None)?
///     .language("ko", "{{name}}님, 환영합니다\n\n함께하게 되어 반갑습니다.", None)?;
/// let mail = Mail::to("ada@example.com").template(&welcome, "ko-KR", &json!({"name": "에이다"}))?;
/// assert_eq!(mail.subject, "에이다님, 환영합니다");
/// assert_eq!(mail.text.as_deref(), Some("함께하게 되어 반갑습니다."));
/// # Ok(())
/// # }
/// ```
///
/// The first line of a text is the subject. These can be used in all of them:
///
/// * `{{name}}` and `{{order.number}}` are texts, numbers and booleans. In HTML they are always [escaped](escape). A name
///   without a value is an error, and `null` is empty.
/// * `{{#if paid}} .. {{else}} .. {{/if}}`: nothing, `false`, `null`, `0`, and empty texts and lists count as no.
/// * `{{#each items}} {{name}} {{price}} {{/each}}`: names are looked up in the item first, and `{{this}}` is the item.
#[derive(Clone, Debug)]
pub struct Template {
    fallback: String,
    languages: Vec<(String, Texts)>,
}
#[derive(Clone, Debug)]
struct Texts {
    subject: Vec<Part>,
    text: Vec<Part>,
    html: Option<Vec<Part>>,
}
/// What a [`Template`] says with everything filled in.
#[derive(Clone, Debug, PartialEq)]
pub struct Filled {
    pub subject: String,
    pub text: String,
    pub html: Option<String>,
}
impl Template {
    /// `fallback` is the language for everybody whose language is not there.
    pub fn new(fallback: &str) -> Template {
        Template { fallback: normal(fallback), languages: vec![] }
    }
    /// Adds a language, such as `ko` or `zh-TW`. Mistakes in the texts are errors.
    pub fn language(mut self, language: &str, text: &str, html: Option<&str>) -> Result<Template> {
        let wrong =
            |problem| AshError::framework(format!("the template in `{language}`: {problem}"));
        let text = text.trim_start_matches('\u{feff}').trim_start();
        let (subject, text) = text.split_once('\n').unwrap_or((text, ""));
        let texts = Texts {
            subject: parse(subject.trim()).map_err(wrong)?,
            text: parse(text.trim_start_matches(['\r', '\n'])).map_err(wrong)?,
            html: html.map(parse).transpose().map_err(wrong)?,
        };
        self.languages.push((normal(language), texts));
        Ok(self)
    }
    /// Reads `<name>.<language>.txt` and `<name>.<language>.html` of a folder, such as `welcome.zh-TW.txt`. Each language
    /// needs the first one.
    pub fn folder(path: impl AsRef<Path>, name: &str, fallback: &str) -> Result<Template> {
        let path = path.as_ref();
        let mut template = Template::new(fallback);
        let mut files: Vec<_> = fs::read_dir(path)
            .and_then(|files| files.map(|file| Ok(file?.file_name())).collect())
            .map_err(|error| {
                AshError::framework(format!("the folder {}: {error}", path.display()))
            })?;
        files.sort();
        for file in files {
            let language =
                file.to_str().and_then(|file| file.strip_prefix(name)?.strip_prefix('.'));
            let Some(language) = language.and_then(|language| language.strip_suffix(".txt")) else {
                continue;
            };
            let read =
                |ending| fs::read_to_string(path.join(format!("{name}.{language}.{ending}")));
            let text = read("txt").map_err(AshError::from_std)?;
            template = template.language(language, &text, read("html").ok().as_deref())?;
        }
        template.texts(fallback)?;
        Ok(template)
    }

    /// Fills in the texts of a language. `ko-KR` finds `ko`, and `zh-HK` finds `zh-TW`. What is not there is said
    /// in the fallback language.
    pub fn fill(&self, language: &str, values: &Json) -> Result<Filled> {
        let texts = self.texts(language)?;
        let write = |parts: &[Part], is_html| {
            let mut text = String::new();
            write(parts, &[values], is_html, &mut text).map(|()| text)
        };
        Ok(Filled {
            subject: write(&texts.subject, false)?,
            text: write(&texts.text, false)?,
            html: texts.html.as_ref().map(|html| write(html, true)).transpose()?,
        })
    }
    fn texts(&self, language: &str) -> Result<&Texts> {
        let language = normal(language);
        let short = language.split('-').next().unwrap_or_default();
        let wanted = [language.as_str(), short, self.fallback.as_str()];
        let find = |name: &str| self.languages.iter().find(|(language, _)| language == name);
        let found = wanted.into_iter().find_map(find).map(|(_, texts)| texts);
        found.ok_or_else(|| {
            let message = format!("the template has no texts in its fallback `{}`", self.fallback);
            AshError::framework(message)
        })
    }
}
/// `zh_Hant_TW` and `zh-tw` are the same.
fn normal(language: &str) -> String {
    let language = language.trim().replace('_', "-").to_ascii_lowercase();
    match language.as_str() {
        "zh-hk" | "zh-mo" => "zh-tw".to_owned(),
        "zh" | "zh-sg" => "zh-cn".to_owned(),
        _ if language.starts_with("zh-hant") => "zh-tw".to_owned(),
        _ if language.starts_with("zh-hans") => "zh-cn".to_owned(),
        _ => language,
    }
}

/// Makes a text safe for HTML and its attributes in quotes.
pub fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

#[derive(Clone, Debug)]
enum Part {
    Text(String),
    Value(String),
    If(String, Vec<Part>, Vec<Part>),
    Each(String, Vec<Part>),
}
/// A block that is not closed yet.
struct Block {
    kind: &'static str,
    name: String,
    before_else: Option<Vec<Part>>,
    parts: Vec<Part>,
}
fn parse(text: &str) -> Result<Vec<Part>, String> {
    let mut blocks: Vec<Block> = vec![];
    let mut parts = vec![];
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("{{") {
        parts.push(Part::Text(before.to_owned()));
        let (tag, after) = after.split_once("}}").ok_or("a `{{` has no `}}`")?;
        rest = after;
        let tag = tag.trim();
        let open = tag.strip_prefix("#if ").map(|name| ("if", name));
        let open = open.or(tag.strip_prefix("#each ").map(|name| ("each", name)));
        if let Some((kind, name)) = open {
            let name = name_of(name)?;
            blocks.push(Block { kind, name, before_else: None, parts: std::mem::take(&mut parts) });
        } else if tag == "else" {
            match blocks.last_mut() {
                Some(block) if block.kind == "if" && block.before_else.is_none() => {
                    block.before_else = Some(std::mem::take(&mut parts));
                }
                _ => return Err("`{{else}}` is not in an `{{#if ..}}`".to_owned()),
            }
        } else if let Some(kind) = tag.strip_prefix('/') {
            let block = blocks.pop().filter(|block| block.kind == kind.trim());
            let block = block.ok_or_else(|| format!("`{{{{{tag}}}}}` closes nothing"))?;
            let inner = std::mem::replace(&mut parts, block.parts);
            parts.push(match (block.kind, block.before_else) {
                ("each", _) => Part::Each(block.name, inner),
                (_, Some(yes)) => Part::If(block.name, yes, inner),
                (_, None) => Part::If(block.name, inner, vec![]),
            });
        } else {
            parts.push(Part::Value(name_of(tag)?));
        }
    }
    if let Some(block) = blocks.last() {
        return Err(format!("`{{{{#{} {}}}}}` is not closed", block.kind, block.name));
    }
    parts.push(Part::Text(rest.to_owned()));
    Ok(parts)
}
fn name_of(name: &str) -> Result<String, String> {
    let name = name.trim();
    let is_name = !name.is_empty()
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | '?'));
    match is_name {
        true => Ok(name.to_owned()),
        false => Err(format!("`{name}` is not a name")),
    }
}

/// `scopes` are the values around a part, the outermost one first.
fn write(parts: &[Part], scopes: &[&Json], is_html: bool, out: &mut String) -> Result<()> {
    for part in parts {
        match part {
            Part::Text(text) => out.push_str(text),
            Part::Value(name) => {
                let text = match find(name, scopes) {
                    Some(Json::String(text)) => text.clone(),
                    Some(Json::Null) => continue,
                    Some(value @ (Json::Number(_) | Json::Bool(_))) => value.to_string(),
                    Some(_) => return Err(problem(name, "is a list or an object, and not a text")),
                    None => return Err(problem(name, "has no value")),
                };
                out.push_str(&if is_html { escape(&text) } else { text });
            }
            Part::If(name, yes, no) => {
                let parts = if find(name, scopes).is_some_and(is_true) { yes } else { no };
                write(parts, scopes, is_html, out)?;
            }
            Part::Each(name, inner) => {
                let items = match find(name, scopes) {
                    Some(Json::Array(items)) => items,
                    Some(Json::Null) => continue,
                    _ => return Err(problem(name, "is not a list")),
                };
                for item in items {
                    write(inner, &[scopes, &[item]].concat(), is_html, out)?;
                }
            }
        }
    }
    Ok(())
}
fn problem(name: &str, problem: &str) -> AshError {
    AshError::framework(format!("`{{{{{name}}}}}` of the template {problem}"))
}
fn find<'a>(name: &str, scopes: &[&'a Json]) -> Option<&'a Json> {
    let (first, rest) = name.split_once('.').unwrap_or((name, ""));
    let start = match first {
        "this" => scopes.last().copied()?,
        _ => scopes.iter().rev().find_map(|scope| scope.get(first))?,
    };
    rest.split('.').filter(|name| !name.is_empty()).try_fold(start, |value, name| value.get(name))
}
fn is_true(value: &Json) -> bool {
    match value {
        Json::Null => false,
        Json::Bool(yes) => *yes,
        Json::Number(number) => number.as_f64() != Some(0.0),
        Json::String(text) => !text.is_empty(),
        Json::Array(items) => !items.is_empty(),
        Json::Object(_) => true,
    }
}
