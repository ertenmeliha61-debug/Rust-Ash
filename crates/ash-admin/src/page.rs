//! The page and its files, which `npm run build` in `web` makes.

use axum::extract::{OriginalUri, Path};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};

const INDEX: &str = include_str!("../assets/index.html");
/// The names, types and contents of the files. A name changes with the content.
const FILES: &[(&str, &str, &[u8])] = include!("../assets/files.rs");

pub(crate) async fn index(OriginalUri(address): OriginalUri) -> Response {
    // Nobody can put the page into a frame of another site and make people click there.
    let headers = [
        (header::CACHE_CONTROL, "no-cache"),
        (header::CONTENT_SECURITY_POLICY, "frame-ancestors 'none'; object-src 'none'"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "same-origin"),
    ];
    let page = match base(address.path()) {
        Some(base) => INDEX.replacen("<head>", &format!("<head><base href=\"{base}/\">"), 1),
        None => INDEX.to_owned(),
    };
    (headers, Html(page)).into_response()
}
/// The files are next to the page. So at `/admin`, they are in `admin/`, and at `/admin/`, they are where it is. The page
/// finds out by itself when a proxy has changed the address.
fn base(path: &str) -> Option<&str> {
    let last = path.rsplit('/').next()?;
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.~%".contains(&byte);
    (!last.is_empty() && last.bytes().all(is_plain)).then_some(last)
}
pub(crate) async fn file(Path(name): Path<String>) -> Response {
    let Some((_, type_, content)) = FILES.iter().find(|(known, ..)| *known == name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let headers = [
        (header::CONTENT_TYPE, *type_),
        (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    (headers, *content).into_response()
}
