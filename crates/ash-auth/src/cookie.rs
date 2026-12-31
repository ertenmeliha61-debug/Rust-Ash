//! Cookies of browsers.

use crate::settings::Settings;
use axum::http::header::{COOKIE, HeaderMap, HeaderValue};
use std::time::Duration;

/// The first cookie with this name.
pub(crate) fn find<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let texts = headers.get_all(COOKIE).iter().filter_map(|value| value.to_str().ok());
    let mut pairs = texts.flat_map(|text| text.split(';')).filter_map(|pair| pair.split_once('='));
    pairs.find(|(other, _)| other.trim() == name).map(|(_, value)| value.trim())
}
/// Scripts can not read it, and pages of other sites only send it when somebody follows a link. The value has to be
/// one that needs no quotes. No time at all deletes the cookie.
pub(crate) fn set(settings: &Settings, name: &str, value: &str, time: Duration) -> HeaderValue {
    let secure = if settings.development { "" } else { "; Secure" };
    let (name, time) = (settings.cookie_name(name), time.as_secs());
    let text = format!("{name}={value}; Path=/; Max-Age={time}; HttpOnly; SameSite=Lax{secure}");
    let mut value = HeaderValue::from_str(&text).unwrap_or(HeaderValue::from_static(""));
    value.set_sensitive(true);
    value
}
