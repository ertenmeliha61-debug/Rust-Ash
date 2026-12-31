//! Names for people, in several languages: `--labels "ko=문의,en=Ticket"`.

use crate::name::snake_case;
use crate::{Error, Result};

/// Languages with their texts, which are never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Labels(Vec<(String, String)>);

impl Labels {
    /// The given ones, or else only the English name of a definition.
    pub fn or_name(given: Option<&str>, name: &str) -> Result<Labels> {
        match given {
            Some(text) => Labels::parse(text),
            None => Ok(Labels(vec![("en".into(), words(name))])),
        }
    }
    /// Parses `ko=..,en=..`. The texts can contain commas.
    pub fn parse(text: &str) -> Result<Labels> {
        let mut labels: Vec<(String, String)> = vec![];
        for part in text.split(',') {
            let label =
                part.split_once('=').map(|(key, text)| (key.trim().replace('-', "_"), text));
            match (label, labels.last_mut()) {
                (Some((language, text)), _) if is_language(&language) => {
                    if labels.iter().any(|(known, _)| *known == language) {
                        return Err(Error::new(format!("`--labels` has `{language}` twice.")));
                    }
                    labels.push((language, text.to_owned()));
                }
                (_, Some((_, text))) => *text += &format!(",{part}"),
                (_, None) => {
                    return Err(Error::new(format!(
                        "Invalid labels: {text}. Please use the format \
                         `ko=..,ja=..,en=..,zh_TW=..,zh_CN=..`, with any of these languages."
                    )));
                }
            }
        }
        for (language, text) in &mut labels {
            *text = text.trim().to_owned();
            if text.is_empty() {
                return Err(Error::new(format!(
                    "The label for `{language}` is empty. Leave it out until there is a text."
                )));
            }
        }
        Ok(Labels(labels))
    }
    /// `labels [ko: "문의", en: "Ticket"]`
    pub fn code(&self) -> String {
        let labels: Vec<String> =
            self.0.iter().map(|(language, text)| format!("{language}: {text:?}")).collect();
        format!("labels [{}]", labels.join(", "))
    }
}
/// `ko` or `zh_TW`
fn is_language(text: &str) -> bool {
    let (language, region) = text.split_once('_').unwrap_or((text, "XX"));
    language.len() == 2
        && language.chars().all(|c| c.is_ascii_lowercase())
        && region.len() == 2
        && region.chars().all(|c| c.is_ascii_uppercase())
}
/// `close_old` becomes `Close old`, and `LineItem` becomes `Line item`.
pub(crate) fn words(name: &str) -> String {
    let words = snake_case(name.trim_end_matches(['!', '?'])).replace('_', " ");
    let mut chars = words.chars();
    chars.next().into_iter().flat_map(char::to_uppercase).chain(chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_checked() {
        let code = |text: &str| Labels::parse(text).map(|labels| labels.code());
        let expected = "labels [ko: \"문의, 요청\", zh_TW: \"客服單\"]";
        assert_eq!(code("ko=문의, 요청, zh-TW=客服單").unwrap(), expected);
        for (text, expected) in [
            ("Ticket", "Invalid labels: Ticket."),
            ("ko=문의,en=", "The label for `en` is empty."),
            ("en=a,en=b", "`--labels` has `en` twice."),
        ] {
            let error = code(text).unwrap_err().to_string();
            assert!(error.starts_with(expected), "{error}");
        }
        assert_eq!(Labels::or_name(None, "LineItem").unwrap().code(), "labels [en: \"Line item\"]");
    }
}
