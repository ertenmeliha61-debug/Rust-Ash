//! What a file is, by its first bytes, and what it can be called.

use ash::types::file::File;
use std::io::{self, Read};

/// How many bytes [`content_type`] needs.
pub(crate) const HEAD: usize = 32;
const UNKNOWN: &str = "application/octet-stream";
/// The types that are recognized, with the endings of their names.
const KNOWN: [(&str, &[&str]); 6] = [
    ("image/png", &["png"]),
    ("image/jpeg", &["jpg", "jpeg", "jfif"]),
    ("image/gif", &["gif"]),
    ("image/webp", &["webp"]),
    ("application/pdf", &["pdf"]),
    ("application/zip", &["zip"]),
];
/// What is a `zip` inside.
const ZIPPED: [&str; 4] = [
    "application/vnd.openxmlformats-officedocument.",
    "application/vnd.oasis.opendocument.",
    "application/epub+zip",
    "application/hwp+zip",
];

fn recognize(head: &[u8]) -> Option<&'static str> {
    Some(match head {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => "image/png",
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => "image/gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
        [b'%', b'P', b'D', b'F', b'-', ..] => "application/pdf",
        [b'P', b'K', 3, 4, ..] | [b'P', b'K', 5, 6, ..] => "application/zip",
        _ => return None,
    })
}
/// The type of a file. What the client says only counts when the content does not say it: a text is a text because
/// somebody says so, but nothing is a picture for that reason.
pub(crate) fn content_type(head: &[u8], said: Option<&str>) -> String {
    let said = said.and_then(plain);
    let is_known = |type_: &str| KNOWN.iter().any(|(known, _)| *known == type_);
    match (recognize(head), said) {
        (Some("application/zip"), Some(said)) if ZIPPED.iter().any(|z| said.starts_with(z)) => said,
        (Some(type_), _) => type_.to_owned(),
        (None, Some(said)) if !is_known(&said) => said,
        _ => UNKNOWN.to_owned(),
    }
}
/// What a client says about a file that nobody has seen yet.
pub(crate) fn said(type_: &str) -> String {
    plain(type_).unwrap_or_else(|| UNKNOWN.to_owned())
}
/// The type without its parameters, if it can be one: `text/html; charset=utf-8` is `text/html`.
fn plain(said: &str) -> Option<String> {
    let said = said.split(';').next()?.trim().to_ascii_lowercase();
    let is_name = |name: &str| {
        let is_fine = |byte: u8| byte.is_ascii_alphanumeric() || b"-+._".contains(&byte);
        !name.is_empty() && name.bytes().all(is_fine)
    };
    let (group, name) = said.split_once('/')?;
    (said.len() <= 127 && is_name(group) && is_name(name)).then_some(said)
}
/// Whether browsers can show it next to pages of the application. All others can have scripts in them, like SVG and
/// HTML, or are of no use there.
pub(crate) fn is_shown(content_type: &str) -> bool {
    KNOWN.iter().any(|(known, _)| *known == content_type) && content_type != "application/zip"
}
pub(crate) fn ending(content_type: &str) -> Option<&'static str> {
    KNOWN.iter().find(|(known, _)| *known == content_type).map(|(_, endings)| endings[0])
}

pub(crate) fn head_of(file: &File) -> io::Result<Vec<u8>> {
    let mut head = vec![];
    file.open()?.take(HEAD as u64).read_to_end(&mut head)?;
    Ok(head)
}

/// A name without anything that leads somewhere else, hides what it is, or does not fit to the type.
pub(crate) fn safe_name(name: &str, content_type: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    // These can turn around how a name looks: `gpj.exe` would be `exe.jpg`.
    let is_hidden = |char| matches!(char, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let name: String =
        name.chars().filter(|char| !char.is_control() && !is_hidden(*char)).collect();
    let name = name.trim().trim_matches('.').trim_end();
    let (stem, ending) = name.rsplit_once('.').unwrap_or((name, ""));
    let stem: String = stem.chars().take(100).collect();
    let stem = if stem.is_empty() { "file".to_owned() } else { stem };
    let known = KNOWN.iter().find(|(known, _)| *known == content_type);
    match known {
        Some((_, endings)) if endings.contains(&&*ending.to_ascii_lowercase()) => {
            format!("{stem}.{ending}")
        }
        Some((_, endings)) if ending.is_empty() => format!("{stem}.{}", endings[0]),
        Some((_, endings)) => {
            let ending: String = ending.chars().take(20).collect();
            format!("{stem}.{ending}.{}", endings[0])
        }
        None if ending.is_empty() => stem,
        None => format!("{stem}.{}", ending.chars().take(20).collect::<String>()),
    }
}
/// The header `Content-Disposition`, which tells a browser to show a file or to save it, and its name.
pub(crate) fn disposition(name: &str, content_type: &str) -> String {
    let way = if is_shown(content_type) { "inline" } else { "attachment" };
    let name = safe_name(name, content_type);
    let is_plain = |char: char| char.is_ascii_graphic() && !['"', '\\', '%'].contains(&char);
    let plain: String =
        name.chars().map(|c| if is_plain(c) || c == ' ' { c } else { '_' }).collect();
    let encoded = ash_remote::encode(&name);
    format!("{way}; filename=\"{plain}\"; filename*=UTF-8''{encoded}")
}

/// `5 MB`
pub(crate) fn size_text(size: u64) -> String {
    let (unit, name) = match size {
        1_000_000_000.. => (1_000_000_000, "GB"),
        1_000_000.. => (1_000_000, "MB"),
        1_000.. => (1_000, "kB"),
        _ => return format!("{size} bytes"),
    };
    // Never more than it is, so that a file of the size that is shown is always accepted.
    let tenths = size / (unit / 10);
    match tenths % 10 {
        0 => format!("{} {name}", tenths / 10),
        rest => format!("{}.{rest} {name}", tenths / 10),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_come_from_the_content() {
        let png = b"\x89PNG\r\n\x1a\n....";
        assert_eq!(content_type(png, Some("text/html")), "image/png");
        assert_eq!(content_type(b"<html>", Some("image/png")), UNKNOWN);
        assert_eq!(content_type(b"<html>", Some("Text/HTML; charset=utf-8")), "text/html");
        assert_eq!(content_type(b"a", Some("a/b\r\nc: d")), UNKNOWN);
        let docx = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
        assert_eq!(content_type(b"PK\x03\x04", Some(docx)), docx);
        assert_eq!(content_type(b"PK\x03\x04", Some("text/html")), "application/zip");
    }
    #[test]
    fn names_are_harmless() {
        assert_eq!(safe_name("../../etc/passwd", "text/plain"), "passwd");
        assert_eq!(safe_name("C:\\a\\evil.html", "image/png"), "evil.html.png");
        assert_eq!(safe_name("a\r\nb\u{202e}.JPG", "image/jpeg"), "ab.JPG");
        assert_eq!(safe_name("...", "image/gif"), "file.gif");
        assert_eq!(
            disposition("사진 \"1\".png", "image/png"),
            "inline; filename=\"__ _1_.png\"; filename*=UTF-8''%EC%82%AC%EC%A7%84%20%221%22.png"
        );
        assert!(disposition("a.svg", "image/svg+xml").starts_with("attachment;"));
        assert_eq!((size_text(5_000_000), size_text(1_950)), ("5 MB".into(), "1.9 kB".into()));
    }
}
