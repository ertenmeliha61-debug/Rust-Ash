use ash::{AshError, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value as Json;
use std::fmt;
use std::io::{self, Read};
use std::time::Duration;
use ureq::http::{HeaderMap, HeaderName, HeaderValue};

/// What another system has answered.
///
/// `Debug` does not show the content, because it can have secrets in it.
#[derive(Clone)]
pub struct Answer {
    pub(crate) status: u16,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Vec<u8>,
}
impl Answer {
    pub fn status(&self) -> u16 {
        self.status
    }
    /// Whether the status is one of 200 to 299.
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
    /// The first header with a name, if it is a text.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }
    pub fn headers(&self) -> impl Iterator<Item = (&str, &str)> {
        let texts = self.headers.iter();
        texts.filter_map(|(name, value)| Some((name.as_str(), value.to_str().ok()?)))
    }
    pub fn bytes(&self) -> &[u8] {
        &self.body
    }
    pub fn into_bytes(self) -> Vec<u8> {
        self.body
    }
    /// The content as UTF-8.
    pub fn text(&self) -> Result<&str> {
        std::str::from_utf8(&self.body)
            .map_err(|_| AshError::unavailable("the answer of another system is not UTF-8"))
    }
    pub fn json(&self) -> Result<Json> {
        self.json_as()
    }
    /// The JSON as a type of your own.
    pub fn json_as<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_slice(&self.body).map_err(|error| {
            let (line, column) = (error.line(), error.column());
            let problem = match error.is_data() {
                true => "is not the JSON that was expected",
                false => "is not JSON",
            };
            let place = format!("line {line}, column {column}");
            AshError::unavailable(format!("the answer of another system {problem} ({place})"))
        })
    }

    /// The answer that an error of a [`Call`](crate::Call) is about, when there was one:
    ///
    /// ```
    /// # use ash_remote::{Answer, Remote};
    /// # let bank = Remote::new("bank", "https://bank.example");
    /// # let _fake = Remote::fake("bank", |_| Answer::new(402));
    /// let error = bank.post("/charges").send().unwrap_err();
    /// assert_eq!(Answer::of(&error).map(Answer::status), Some(402));
    /// ```
    pub fn of(error: &AshError) -> Option<&Answer> {
        error.find_source()
    }

    /// An empty answer, for [`Remote::fake`](crate::Remote::fake).
    pub fn new(status: u16) -> Answer {
        Answer { status, headers: HeaderMap::new(), body: vec![] }
    }
    /// # Panics
    ///
    /// When it is not a valid header.
    pub fn with_header(mut self, name: &str, value: &str) -> Answer {
        let name = HeaderName::from_bytes(name.as_bytes()).expect("a valid name of a header");
        let value = HeaderValue::from_str(value).expect("a valid value of a header");
        self.headers.append(name, value);
        self
    }
    /// # Panics
    ///
    /// When the value can not be written as JSON.
    pub fn with_json(mut self, value: &(impl Serialize + ?Sized)) -> Answer {
        self.body = serde_json::to_vec(value).expect("a value for JSON");
        self.with_header("content-type", "application/json")
    }
    pub fn with_bytes(mut self, bytes: impl Into<Vec<u8>>) -> Answer {
        self.body = bytes.into();
        self
    }

    /// How long the other system asks to wait.
    pub(crate) fn retry_after(&self) -> Option<Duration> {
        let text = self.header("retry-after")?.trim();
        if let Ok(seconds) = text.parse() {
            return Some(Duration::from_secs(seconds));
        }
        let time = jiff::fmt::rfc2822::parse(text).ok()?.timestamp();
        Some(time.duration_since(jiff::Timestamp::now()).try_into().unwrap_or_default())
    }
}
impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Answer({}, {} bytes)", self.status, self.body.len())
    }
}

/// An answer whose content is read bit by bit, see [`Call::open`](crate::Call::open).
#[derive(Debug)]
pub struct Download {
    pub(crate) answer: Answer,
    pub(crate) reader: Reader,
}
impl Download {
    /// The status and the headers. It has no content.
    pub fn answer(&self) -> &Answer {
        &self.answer
    }
    /// How many bytes there are, when the other system says so.
    pub fn length(&self) -> Option<u64> {
        self.answer.header("content-length")?.parse().ok()
    }
}
impl Read for Download {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.reader.0.read(buffer)
    }
}
pub(crate) struct Reader(pub Box<dyn Read + Send>);
impl fmt::Debug for Reader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("..")
    }
}
